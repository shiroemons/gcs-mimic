//! A bounded streaming multipart parser and the media-type readers for its boundaries.
//!
//! The parser frames parts and yields their header blocks and decoded bytes without collecting a
//! body; what a part means (JSON metadata, a form field, a media payload) is the caller's concern.

use crate::bounded_body::{ReadCause, report_unreadable};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use http_body_util::BodyExt;
use hyper::{
    HeaderMap,
    body::Body,
    header::{HeaderName, HeaderValue},
};
use memchr::{memchr, memmem};
use std::collections::VecDeque;
use transfer::PartEncoding;

mod transfer;

const HEADER_CAP: usize = 8192;
const DISCARD_CAP: usize = 4096;
const MAX_BOUNDARY: usize = 70;
const MAX_DELIMITER: usize = b"\r\n--".len() + MAX_BOUNDARY;

const INVALID_FRAMING: &str = "Invalid multipart/related framing";

#[derive(Debug, thiserror::Error)]
pub(crate) enum MultipartError {
    #[error("{INVALID_FRAMING}")]
    Framing,
    #[error("{INVALID_FRAMING}")]
    BadContentType,
    #[error("Missing end boundary in multipart body.")]
    MissingEnd,
    #[error("{}", crate::input::unsupported_object_setting(.0))]
    UnsupportedParameter(String),
    /// The transport failed while the body was read. The reply names invalid framing, as a body
    /// that ends early does, and the cause stays as the source.
    #[error("{INVALID_FRAMING}")]
    Unreadable(#[source] ReadCause),
}

pub(crate) fn invalid() -> MultipartError {
    MultipartError::Framing
}

/// A part's trimmed `Content-Type`, if it has one.
pub(crate) fn part_content_type(headers: &HeaderMap) -> Result<Option<String>, MultipartError> {
    headers
        .get("content-type")
        .map(|v| {
            v.to_str()
                .map(str::trim)
                .map(str::to_owned)
                .map_err(|_| invalid())
        })
        .transpose()
}

/// Whether the body is a JSON multipart/related upload or an XML POST Object form.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flavor {
    Related,
    Form,
}

fn token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// Which quotes may delimit a Content-Type parameter value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParamQuotes {
    /// RFC 2045 quoted strings only.
    Double,
    /// Also a value in single quotes that is not itself a valid token. gcloud storage (apitools,
    /// Python's email package) sends `boundary='===============N=='`, and Cloud Storage accepts
    /// it on that production path; no live recording was made. A single-quoted value that is a
    /// valid RFC token keeps its literal meaning, quotes included.
    DoubleOrSingle,
}

/// A parsed `Content-Type`: the lowercased essence and its parameters in order.
pub(crate) struct MediaType {
    pub(crate) essence: String,
    pub(crate) parameters: Vec<Parameter>,
}

/// A `Content-Type` parameter; the parser lowercases the name and rejects a repeated one.
pub(crate) struct Parameter {
    pub(crate) name: String,
    pub(crate) value: String,
}

impl MediaType {
    // Quoted parameter values may contain semicolons and escaped quotes.
    pub(crate) fn parse(value: &str, quotes: ParamQuotes) -> Result<Self, MultipartError> {
        let (mime, rest) = value.split_once(';').unwrap_or((value, ""));
        let mime = mime.trim();
        if !mime
            .split_once('/')
            .is_some_and(|(a, b)| token(a) && token(b))
        {
            return Err(invalid());
        }
        let mut rest = rest.trim();
        let mut parameters = Vec::new();
        while !rest.is_empty() {
            let (parameter, tail) = Parameter::parse(rest, quotes)?;
            if parameters
                .iter()
                .any(|Parameter { name, .. }| *name == parameter.name)
            {
                return Err(invalid());
            }
            parameters.push(parameter);
            rest = tail.trim_start();
            if !rest.is_empty() {
                rest = rest.strip_prefix(';').ok_or_else(invalid)?.trim_start();
            }
            if rest.is_empty() && tail.trim_end().ends_with(';') {
                return Err(invalid());
            }
        }
        Ok(Self {
            essence: mime.to_ascii_lowercase(),
            parameters,
        })
    }

    /// The `boundary` parameter, checked against the RFC 2046 grammar.
    fn boundary(&self) -> Result<Boundary, MultipartError> {
        self.parameters
            .iter()
            .find(|Parameter { name, .. }| name == "boundary")
            .ok_or_else(invalid)?
            .value
            .parse()
    }
}

#[derive(Debug)]
pub(crate) struct Boundary(String);

impl std::str::FromStr for Boundary {
    type Err = MultipartError;

    fn from_str(boundary: &str) -> Result<Self, Self::Err> {
        if boundary.is_empty()
            || boundary.len() > MAX_BOUNDARY
            || boundary.ends_with(' ')
            || !boundary
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&b))
        {
            return Err(invalid());
        }
        Ok(Self(boundary.to_owned()))
    }
}

impl Parameter {
    /// The parameter at the start of `rest` and the text after its value.
    fn parse(rest: &str, quotes: ParamQuotes) -> Result<(Self, &str), MultipartError> {
        let (key, tail) = rest.split_once('=').ok_or_else(invalid)?;
        let key = key.trim().to_ascii_lowercase();
        if !token(&key) {
            return Err(invalid());
        }
        let tail = tail.trim_start();
        let (value, tail) = if let Some(tail) = tail.strip_prefix('"') {
            let mut escaped = false;
            let mut end = None;
            let mut value = String::new();
            for (i, c) in tail.char_indices() {
                if escaped {
                    value.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    end = Some(i);
                    break;
                } else {
                    value.push(c);
                }
            }
            let end = end.ok_or_else(invalid)?;
            (value, tail.get(end + 1..).ok_or_else(invalid)?)
        } else if quotes == ParamQuotes::DoubleOrSingle
            && let Some(inner) = tail.strip_prefix('\'')
            && let Some(end) = inner.find('\'')
            && !token(tail.get(..end + 2).ok_or_else(invalid)?)
        {
            (
                inner.get(..end).ok_or_else(invalid)?.to_owned(),
                inner.get(end + 1..).ok_or_else(invalid)?,
            )
        } else {
            let index = tail.find(';').unwrap_or(tail.len());
            let (value, tail) = tail.split_at(index);
            let value = value.trim();
            if !token(value) {
                return Err(invalid());
            }
            (value.to_owned(), tail)
        };
        if value.bytes().any(|b| b < 32 || b == 127) {
            return Err(invalid());
        }
        Ok((Self { name: key, value }, tail))
    }
}

pub(crate) fn multipart_boundary(headers: &HeaderMap) -> Result<Boundary, MultipartError> {
    let value = headers
        .get("content-type")
        .ok_or_else(invalid)?
        .to_str()
        .map_err(|_| invalid())?;
    let media = MediaType::parse(value, ParamQuotes::DoubleOrSingle)?;
    if media.essence != "multipart/related" {
        return Err(invalid());
    }
    // A multipart type without a boundary got the front end's bare text page.
    let boundary = match media.boundary() {
        Ok(boundary) => boundary,
        Err(MultipartError::Framing) => return Err(MultipartError::BadContentType),
        Err(error) => return Err(error),
    };
    // RFC 2387 permits type and start; reordered roots are outside this ordered subset.
    for Parameter { name, value } in &media.parameters {
        if name != "boundary" && !(name == "type" && value.eq_ignore_ascii_case("application/json"))
        {
            return Err(MultipartError::UnsupportedParameter(name.clone()));
        }
    }
    Ok(boundary)
}

/// Whether the request declares a `multipart/*` body at all.
pub(crate) fn is_multipart_content_type(headers: &HeaderMap) -> bool {
    headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("multipart/")
        })
}

pub(crate) fn batch_boundary(headers: &HeaderMap) -> Result<String, MultipartError> {
    use crate::http_header::sole;
    let value = sole(headers, "content-type")
        .text()
        .map_err(|_| invalid())?
        .ok_or_else(invalid)?;
    let media = MediaType::parse(value, ParamQuotes::Double)?;
    if media.essence != "multipart/mixed"
        || media
            .parameters
            .iter()
            .any(|Parameter { name, .. }| name != "boundary")
    {
        return Err(invalid());
    }
    media.boundary().map(|boundary| boundary.0)
}

/// XML POST Object forms use the same RFC 2046 boundary grammar as multipart/related.
pub(crate) fn form_data_boundary(headers: &HeaderMap) -> Result<Boundary, MultipartError> {
    let value = headers
        .get("content-type")
        .ok_or_else(invalid)?
        .to_str()
        .map_err(|_| invalid())?;
    let media = MediaType::parse(value, ParamQuotes::Double)?;
    if media.essence != "multipart/form-data" {
        return Err(invalid());
    }
    let boundary = media.boundary()?;
    // Forms must be UTF-8 encoded; another declared charset would change field values.
    for Parameter { name, value } in &media.parameters {
        if name != "boundary" && !(name == "charset" && value.eq_ignore_ascii_case("utf-8")) {
            return Err(MultipartError::UnsupportedParameter(name.clone()));
        }
    }
    Ok(boundary)
}
/// How a header line may end: a delimiter line may also end the body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LineEnd {
    Crlf,
    CrlfOrEof,
}

/// Which line breaks frame delimiters and part headers. One body never mixes them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Framing {
    /// RFC 2046 CRLF only.
    Crlf,
    /// Bare LF only.
    Lf,
    /// Not settled yet: the first boundary line chooses `Lf` when it ends in a bare LF and
    /// `Crlf` otherwise, as Go's mime/multipart decides. gcloud storage (apitools) frames
    /// multipart/related uploads with bare LFs throughout on its production path; no live
    /// recording was made. A CRLF body keeps strict CRLF delimiters, so media containing an
    /// LF followed by boundary text stays media.
    Detect,
}

/// A MIME delimiter and its precomputed substring searcher.
pub(crate) struct Delimiter {
    finder: memmem::Finder<'static>,
}

impl Delimiter {
    pub(crate) fn new(bytes: &[u8]) -> Self {
        Self {
            finder: memmem::Finder::new(bytes).into_owned(),
        }
    }

    fn len(&self) -> usize {
        self.as_bytes().len()
    }

    fn as_bytes(&self) -> &[u8] {
        self.finder.needle()
    }

    fn find(&self, bytes: &[u8]) -> Option<usize> {
        self.finder.find(bytes)
    }

    /// Splits the bytes around their first delimiter, excluding the delimiter itself.
    pub(crate) fn split<'a>(&self, bytes: &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        let (before, rest) = bytes.split_at_checked(self.find(bytes)?)?;
        Some((before, rest.strip_prefix(self.as_bytes())?))
    }
}

struct BodyPrefix {
    boundary: Option<usize>,
    scanned: usize,
}

pub(crate) struct Multipart<B> {
    body: B,
    pending: Bytes,
    /// Only line parsing copies input. Body carry keeps slices of the original frames.
    buffer: BytesMut,
    carry: VecDeque<Bytes>,
    /// `CRLF--boundary`, or `LF--boundary` once the framing is `Lf`.
    delimiter: Delimiter,
    framing: Framing,
    flavor: Flavor,
    /// How the part being read encodes its bytes.
    encoding: PartEncoding,
    eof: bool,
    closed: bool,
}

impl<B: Body<Data = Bytes, Error: Into<ReadCause>> + Unpin> Multipart<B> {
    /// A strictly CRLF-framed body, such as an XML POST Object form.
    pub(crate) fn new(body: B, boundary: &Boundary) -> Self {
        Self::with_framing(body, boundary, Framing::Crlf)
    }

    /// A JSON multipart/related upload, framed by CRLF or, throughout, by bare LF.
    pub(crate) fn related(body: B, boundary: &Boundary) -> Self {
        Self::with_framing(body, boundary, Framing::Detect)
    }

    fn with_framing(body: B, Boundary(boundary): &Boundary, framing: Framing) -> Self {
        let flavor = if framing == Framing::Detect {
            Flavor::Related
        } else {
            Flavor::Form
        };
        let newline = if framing == Framing::Lf { "\n" } else { "\r\n" };
        Self {
            body,
            pending: Bytes::new(),
            // A synthetic CRLF lets the first boundary use the same search as later boundaries.
            buffer: BytesMut::from(&b"\r\n"[..]),
            carry: VecDeque::new(),
            delimiter: Delimiter::new(format!("{newline}--{boundary}").as_bytes()),
            framing,
            flavor,
            encoding: PartEncoding::Identity,
            eof: false,
            closed: false,
        }
    }

    /// Settles a `Detect` framing from the first line that starts with `--boundary`: a bare LF
    /// after the boundary and any linear white space selects `Lf`, anything else `Crlf`.
    /// Returns how many leading buffer bytes may be discarded while more input is needed, or
    /// `None` once the framing is settled. Nothing is consumed, so the delimiter search of
    /// the settled framing runs over the same bytes.
    fn detect(&mut self) -> Option<usize> {
        let (_, pattern) = self.delimiter.as_bytes().split_first()?;
        let Some(index) = memmem::find(&self.buffer, pattern) else {
            if self.eof {
                self.framing = Framing::Crlf;
                return None;
            }
            // Keep a partial `LF--boundary` and the CR that may precede it.
            return Some(self.buffer.len().saturating_sub(self.delimiter.len()));
        };
        let rest = self.buffer.get(index + pattern.len()..)?;
        match rest.iter().find(|b| !matches!(b, b' ' | b'\t')) {
            Some(b'\n') => {
                self.framing = Framing::Lf;
                self.delimiter = Delimiter::new(pattern);
            }
            // The line ending is not known yet; overlong white space fails as a CRLF line.
            None if !self.eof && rest.len() <= HEADER_CAP => {
                return Some(index.saturating_sub(1));
            }
            _ => self.framing = Framing::Crlf,
        }
        None
    }

    /// Bytes kept back while no delimiter is complete, as they may start one.
    fn held_back(&self) -> usize {
        self.delimiter.len() - 1
    }

    /// The length of a line break under the settled framing.
    fn newline_len(&self) -> usize {
        if self.framing == Framing::Lf { 1 } else { 2 }
    }

    async fn read_frame(&mut self) -> Result<(), MultipartError> {
        while self.pending.is_empty() && !self.eof {
            match self.body.frame().await {
                Some(Ok(frame)) => self.pending = frame.into_data().map_err(|_| invalid())?,
                Some(Err(error)) => {
                    let cause = error.into();
                    report_unreadable(&*cause);
                    return Err(MultipartError::Unreadable(cause));
                }
                None => self.eof = true,
            }
        }
        Ok(())
    }

    async fn fill_line(&mut self) -> Result<(), MultipartError> {
        self.read_frame().await?;
        let (prefix, _) = self.pending.split_at(self.pending.len().min(HEADER_CAP));
        let length = memchr(b'\n', prefix).map_or(prefix.len(), |end| end + 1);
        self.buffer
            .extend_from_slice(&self.pending.split_to(length));
        Ok(())
    }

    async fn line(&mut self, cap: usize, end: LineEnd) -> Result<Vec<u8>, MultipartError> {
        let mut scanned = 0;
        loop {
            if let Some((end, terminator)) = self.line_end(scanned) {
                if end > cap {
                    return Err(invalid());
                }
                let line = self.buffer.split_to(end).to_vec();
                self.buffer.advance(terminator);
                return Ok(line);
            }
            // Under CRLF framing a trailing CR may become the line terminator in the next frame.
            if self.buffer.len() > cap
                && (self.framing == Framing::Lf
                    || self.eof
                    || self.buffer.len() != cap + 1
                    || !self.buffer.ends_with(b"\r"))
            {
                return Err(invalid());
            }
            if self.eof {
                return if end == LineEnd::CrlfOrEof {
                    Ok(self.buffer.split().to_vec())
                } else {
                    Err(invalid())
                };
            }
            scanned = self.buffer.len().saturating_sub(1);
            self.fill_line().await?;
        }
    }

    /// The end of the first line at or after `from` and its terminator length. Under LF
    /// framing a CR before the LF stays in the line, so a CRLF line fails as a header.
    fn line_end(&self, from: usize) -> Option<(usize, usize)> {
        let unread = self.buffer.get(from..)?;
        if self.framing == Framing::Lf {
            memchr(b'\n', unread).map(|end| (from + end, 1))
        } else {
            memmem::find(unread, b"\r\n").map(|end| (from + end, 2))
        }
    }

    /// Consumes the padding or closing marker after a delimiter.
    async fn delimiter_tail(&mut self) -> Result<(), MultipartError> {
        let line = self.line(HEADER_CAP, LineEnd::CrlfOrEof).await?;
        let tail = if let Some(tail) = line.strip_prefix(b"--") {
            self.closed = true;
            tail
        } else {
            &line
        };
        if tail.iter().any(|b| !matches!(b, b' ' | b'\t'))
            || (!self.closed && self.eof && self.buffer.is_empty())
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) async fn start(&mut self) -> Result<(), MultipartError> {
        let mut discarded = 0;
        loop {
            if self.framing == Framing::Detect
                && let Some(discard) = self.detect()
            {
                discarded += discard;
                if discarded > DISCARD_CAP + 2 {
                    return Err(invalid());
                }
                self.buffer.advance(discard);
                self.fill_line().await?;
                continue;
            }
            if let Some(index) = self.delimiter.find(&self.buffer) {
                discarded += index;
                if discarded > DISCARD_CAP + 2 {
                    return Err(invalid());
                }
                self.buffer.advance(index + self.delimiter.len());
                self.delimiter_tail().await?;
                return if self.closed { Err(invalid()) } else { Ok(()) };
            }
            let discard = self.buffer.len().saturating_sub(self.held_back());
            discarded += discard;
            if discarded > DISCARD_CAP + 2 || self.eof {
                return Err(invalid());
            }
            self.buffer.advance(discard);
            self.fill_line().await?;
        }
    }

    /// Whether the closing delimiter has been read, so no further part follows.
    pub(crate) fn closed(&self) -> bool {
        self.closed
    }

    /// Read one bounded part header block; form-data callers need Content-Disposition.
    pub(crate) async fn part_headers(&mut self) -> Result<HeaderMap, MultipartError> {
        let headers = self.header_block().await?;
        PartEncoding::try_from(&headers)?.require_identity()?;
        Ok(headers)
    }

    /// Read the header block of a part whose bytes follow, applying its transfer encoding to
    /// [`Self::next_chunk`]. Returns the part's `Content-Type`, which must be a valid media type
    /// if present.
    pub(crate) async fn media_part_headers(&mut self) -> Result<Option<String>, MultipartError> {
        let headers = self.header_block().await?;
        let value = part_content_type(&headers)?;
        self.encoding = PartEncoding::try_from(&headers)?;
        if let Some(value) = &value {
            MediaType::parse(value, ParamQuotes::Double)?;
        }
        Ok(value)
    }

    async fn header_block(&mut self) -> Result<HeaderMap, MultipartError> {
        if self.closed {
            return Err(invalid());
        }
        let mut headers = HeaderMap::new();
        let mut size = 0;
        loop {
            let line = self
                .line(HEADER_CAP.saturating_sub(size), LineEnd::Crlf)
                .await?;
            size += line.len() + self.newline_len();
            if size > HEADER_CAP {
                return Err(invalid());
            }
            if line.is_empty() {
                break;
            }
            let mut parts = line.splitn(2, |b| *b == b':');
            let key =
                HeaderName::from_bytes(parts.next().ok_or_else(invalid)?).map_err(|_| invalid())?;
            let value = HeaderValue::from_bytes(parts.next().ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            if headers.insert(key, value).is_some() {
                return Err(invalid());
            }
        }
        Ok(headers)
    }

    /// The next decoded bytes of the current part, or `None` once its delimiter is read.
    pub(crate) async fn next_chunk(&mut self) -> Result<Option<Bytes>, MultipartError> {
        loop {
            let Some(raw) = self.raw_chunk().await? else {
                std::mem::take(&mut self.encoding).finish()?;
                return Ok(None);
            };
            let chunk = self.encoding.decode(raw)?;
            if !chunk.is_empty() {
                return Ok(Some(chunk));
            }
        }
    }

    /// Search at most two partial delimiters at a seam. A match wholly inside the next
    /// frame is left for its own search, once the preceding slices have been returned.
    fn body_prefix(&self) -> BodyPrefix {
        if self.carry.is_empty() {
            return BodyPrefix {
                boundary: self.delimiter.find(&self.pending),
                scanned: self.pending.len(),
            };
        }
        let mut scratch = [0; 2 * (MAX_DELIMITER - 1)];
        let mut out = scratch.as_mut_slice();
        for fragment in &self.carry {
            out.put_slice(fragment);
        }
        let (prefix, _) = self
            .pending
            .split_at(self.pending.len().min(self.held_back()));
        out.put_slice(prefix);
        let unused = out.len();
        let (seam, _) = scratch.split_at(scratch.len() - unused);
        BodyPrefix {
            boundary: self.delimiter.find(seam),
            scanned: seam.len(),
        }
    }

    async fn raw_chunk(&mut self) -> Result<Option<Bytes>, MultipartError> {
        loop {
            self.read_frame().await?;
            let BodyPrefix { boundary, scanned } = self.body_prefix();
            if boundary == Some(0) {
                let carried: usize = self.carry.drain(..).map(|bytes| bytes.len()).sum();
                self.pending.advance(self.delimiter.len() - carried);
                self.delimiter_tail().await?;
                return Ok(None);
            }
            let ready = boundary.unwrap_or_else(|| scanned.saturating_sub(self.held_back()));
            if ready > 0 {
                let Some(first) = self.carry.front_mut() else {
                    return Ok(Some(self.pending.split_to(ready)));
                };
                let chunk = first.split_to(ready.min(first.len()));
                self.carry.pop_front_if(|first| first.is_empty());
                return Ok(Some(chunk));
            }
            if self.eof {
                return Err(match self.flavor {
                    Flavor::Related => MultipartError::MissingEnd,
                    Flavor::Form => invalid(),
                });
            }
            self.carry.push_back(std::mem::take(&mut self.pending));
        }
    }

    pub(crate) async fn finish(&mut self) -> Result<(), MultipartError> {
        if !self.closed {
            return Err(invalid());
        }
        let mut size = 0;
        while !self.eof {
            self.read_frame().await?;
            size += self.pending.len();
            self.pending = Bytes::new();
            if size > DISCARD_CAP {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::chunk_body;
    use http_body_util::Full;

    fn wire(metadata: &[u8], media: &[u8]) -> Vec<u8> {
        let mut body =
            b"--boundary\r\nContent-Type: application/json; charset=\"UTF-8\"\r\n\r\n".to_vec();
        body.extend_from_slice(metadata);
        body.extend_from_slice(b"\r\n--boundary\r\nContent-Type: application/octet-stream\r\n\r\n");
        body.extend_from_slice(media);
        body.extend_from_slice(b"\r\n--boundary--\r\n");
        body
    }

    const FRAMINGS: [Framing; 2] = [Framing::Crlf, Framing::Detect];

    /// Parses a CRLF-framed body strictly and with detected framing; both must agree on it.
    async fn parse(body: impl Into<Bytes>) -> Result<(Vec<u8>, Vec<u8>), MultipartError> {
        let body = body.into();
        let strict = parse_with(Full::new(body.clone()), Framing::Crlf).await;
        let detected = parse_with(Full::new(body), Framing::Detect).await;
        assert_eq!(strict.as_ref().ok(), detected.as_ref().ok());
        strict
    }

    async fn parse_with<B: Body<Data = Bytes, Error: Into<ReadCause>> + Unpin>(
        body: B,
        framing: Framing,
    ) -> Result<(Vec<u8>, Vec<u8>), MultipartError> {
        parse_bounded(body, "boundary", framing).await
    }

    async fn parse_bounded<B: Body<Data = Bytes, Error: Into<ReadCause>> + Unpin>(
        body: B,
        boundary: &str,
        framing: Framing,
    ) -> Result<(Vec<u8>, Vec<u8>), MultipartError> {
        let mut parser = Multipart::with_framing(body, &boundary.parse()?, framing);
        parser.start().await?;
        parser.part_headers().await?;
        let first = read_part(&mut parser).await?;
        // A body with a single part is not a two-part upload.
        if parser.closed() {
            return Err(invalid());
        }
        parser.media_part_headers().await?;
        let second = read_part(&mut parser).await?;
        parser.finish().await?;
        Ok((first, second))
    }

    async fn read_part<B: Body<Data = Bytes, Error: Into<ReadCause>> + Unpin>(
        parser: &mut Multipart<B>,
    ) -> Result<Vec<u8>, MultipartError> {
        let mut part = Vec::new();
        while let Some(chunk) = parser.next_chunk().await? {
            part.extend_from_slice(&chunk);
        }
        Ok(part)
    }

    #[tokio::test]
    async fn multipart_parser_preserves_boundary_prefixes_at_every_chunk_split() {
        let payload = b"\x00\xff\r\n--boundar\r\n--\r\n--bound\r\nend\r\n";
        let body = wire(b"{}", payload);
        for framing in FRAMINGS {
            let (metadata, media) = parse_in_chunks(&body, "boundary", framing).await;
            assert_eq!(metadata, b"{}");
            assert_eq!(media, payload);
        }
    }

    #[tokio::test]
    async fn a_failed_body_read_keeps_the_transport_cause_and_the_framing_reply() {
        let wire = Bytes::from(wire(b"{}", b"media"));
        for framing in FRAMINGS {
            let frames = [
                Ok(hyper::body::Frame::data(wire.slice(..20))),
                Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "client closed the body",
                )),
            ];
            let body = http_body_util::StreamBody::new(tonic::codegen::tokio_stream::iter(frames));
            let error = parse_with(body, framing).await.unwrap_err();
            assert!(matches!(error, MultipartError::Unreadable(_)));
            assert_eq!(error.to_string(), INVALID_FRAMING);
            assert_eq!(
                std::error::Error::source(&error)
                    .map(ToString::to_string)
                    .as_deref(),
                Some("client closed the body")
            );
        }
    }

    #[tokio::test]
    async fn a_maximum_length_boundary_matches_across_a_full_seam() {
        let boundary = "b".repeat(MAX_BOUNDARY);
        let delimiter = format!("\r\n--{boundary}");
        let prefix = &delimiter[..MAX_DELIMITER - 1];
        let first = format!("--{boundary}\r\n\r\n{{}}{delimiter}\r\n\r\nmedia{prefix}");
        let next = format!("b--\r\n{}", " ".repeat(MAX_DELIMITER));
        let frames = [first, next].map(|bytes| {
            Ok::<_, std::convert::Infallible>(hyper::body::Frame::data(Bytes::from(bytes)))
        });
        let body = http_body_util::StreamBody::new(tonic::codegen::tokio_stream::iter(frames));
        let (metadata, media) = parse_bounded(body, &boundary, Framing::Crlf).await.unwrap();
        assert_eq!(metadata, b"{}");
        assert_eq!(media, b"media");
    }

    proptest::proptest! {
        #[test]
        fn randomly_split_delimiter_prefixes_match_the_whole_body(
            prefixes in proptest::collection::vec(
                (1usize..12, proptest::option::of(proptest::num::u8::ANY)),
                1..64,
            ),
            widths in proptest::collection::vec(1usize..32, 1..32),
            boundary_len in 1usize..=MAX_BOUNDARY,
            lf in proptest::bool::ANY,
        ) {
            tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
                let boundary = "b".repeat(boundary_len);
                let nl = if lf { "\n" } else { "\r\n" };
                let delimiter = format!("{nl}--{boundary}");
                let mut media = Vec::new();
                for (missing, byte) in prefixes {
                    let kept = delimiter.len().saturating_sub(missing);
                    media.extend_from_slice(&delimiter.as_bytes()[..kept]);
                    if let Some(byte) = byte {
                        media.extend_from_slice(&[0xff, byte]);
                    }
                }
                media.extend_from_slice(&delimiter.as_bytes()[..delimiter.len() - 1]);
                let mut body = format!("--{boundary}{nl}{nl}{{}}{delimiter}{nl}{nl}").into_bytes();
                body.extend_from_slice(&media);
                body.extend_from_slice(format!("{delimiter}--{nl}").as_bytes());
                let body = Bytes::from(body);
                let whole = parse_bounded(Full::new(body.clone()), &boundary, Framing::Detect)
                    .await
                    .unwrap();
                assert_eq!(whole.1, media);
                let (sender, receiver) = chunk_body::channel();
                let producer = tokio::spawn(async move {
                    let mut body = body;
                    for width in widths.into_iter().cycle() {
                        if body.is_empty() {
                            break;
                        }
                        sender.send(Ok(body.split_to(width.min(body.len())))).await.unwrap();
                    }
                });
                let chunked = parse_bounded(receiver, &boundary, Framing::Detect).await.unwrap();
                assert_eq!(chunked, whole);
                producer.await.unwrap();
            });
        }
    }

    /// Parses `body` once per frame width, from one byte to the whole body, and returns the
    /// result every width agreed on.
    async fn parse_in_chunks(body: &[u8], boundary: &str, framing: Framing) -> (Vec<u8>, Vec<u8>) {
        let whole = parse_bounded(Full::new(Bytes::copy_from_slice(body)), boundary, framing)
            .await
            .unwrap();
        for width in 1..=body.len() {
            let (sender, receiver) = chunk_body::channel();
            let chunks: Vec<_> = body.chunks(width).map(Bytes::copy_from_slice).collect();
            let producer = tokio::spawn(async move {
                for chunk in chunks {
                    sender.send(Ok(chunk)).await.unwrap();
                }
            });
            assert_eq!(
                parse_bounded(receiver, boundary, framing).await.unwrap(),
                whole,
                "{width}"
            );
            producer.await.unwrap();
        }
        whole
    }

    /// The exact request shape gcloud storage 591.0.0 (apitools) sends for a small upload.
    const GCLOUD_BOUNDARY: &str = "===============5708193607524502531==";
    const GCLOUD_BODY: &[u8] = b"--===============5708193607524502531==\nContent-Type: application/json\nMIME-Version: 1.0\n\n{\"bucket\": \"example\", \"contentType\": \"text/plain\", \"name\": \"hello.txt\"}\n--===============5708193607524502531==\nContent-Type: text/plain\nMIME-Version: 1.0\nContent-Transfer-Encoding: binary\n\nHello from gcloud!\n\n--===============5708193607524502531==--\n";

    #[tokio::test]
    async fn related_uploads_accept_the_gcloud_lf_framing_and_quoted_boundary() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "content-type",
            format!("multipart/related; boundary='{GCLOUD_BOUNDARY}'")
                .parse()
                .unwrap(),
        );
        let boundary = multipart_boundary(&headers).unwrap();
        assert_eq!(boundary.0, GCLOUD_BOUNDARY);
        let (metadata, media) =
            parse_in_chunks(GCLOUD_BODY, GCLOUD_BOUNDARY, Framing::Detect).await;
        assert!(metadata.starts_with(b"{\"bucket\"") && metadata.ends_with(b"}"));
        // The LF before the delimiter belongs to the delimiter; the one before it is data.
        assert_eq!(media, b"Hello from gcloud!\n");
        // The strict framing of XML POST Object forms still rejects bare LFs.
        let mut strict = Multipart::new(Full::new(Bytes::from_static(GCLOUD_BODY)), &boundary);
        assert!(strict.start().await.is_err());
    }

    fn lf_wire(first_line: &[u8], media: &[u8]) -> Vec<u8> {
        let mut body = first_line.to_vec();
        body.extend_from_slice(b"Content-Type: application/json\n\n{}");
        body.extend_from_slice(b"\n--boundary\nContent-Type: application/octet-stream\n\n");
        body.extend_from_slice(media);
        body.extend_from_slice(b"\n--boundary--\n");
        body
    }

    #[tokio::test]
    async fn related_uploads_read_lf_framing_at_every_chunk_split() {
        let payload = b"\x00\xff\n--boundar\r\n--\n--bound\rx\nend\n";
        // White space after the first boundary and a preamble still select LF framing.
        for first_line in [
            b"--boundary\n".as_slice(),
            b"--boundary \t\n",
            b"preamble\n--boundary\n",
        ] {
            let (metadata, media) =
                parse_in_chunks(&lf_wire(first_line, payload), "boundary", Framing::Detect).await;
            assert_eq!(metadata, b"{}");
            assert_eq!(media, payload);
        }
        // Under LF framing a CR before a delimiter is media, as Go's mime/multipart reads it.
        let (_, media) = parse_in_chunks(
            &lf_wire(b"--boundary\n", b"media\r"),
            "boundary",
            Framing::Detect,
        )
        .await;
        assert_eq!(media, b"media\r");
        for body in [
            // A body never mixes CRLF and LF: the first boundary line fixes the framing.
            b"--boundary\nContent-Type: application/json\r\n\r\n{}\n--boundary\n\nmedia\n--boundary--\n".as_slice(),
            b"--boundary\nContent-Type: application/json\n\n{}\r\n--boundary\r\n\r\nmedia\r\n--boundary--\r\n",
            b"--boundary\r\nContent-Type: application/json\n\n{}\n--boundary\n\nmedia\n--boundary--\n",
            b"--boundary\r\nContent-Type: application/json\r\n\r\n{}\n--boundary\n\nmedia\n--boundary--\n",
            // A lone CR does not end a header line.
            b"--boundary\nContent-Type: application/json\r\r\n\n{}\n--boundary--\n",
            // Missing close delimiter, an unterminated header block and a third part stay invalid.
            b"--boundary\nContent-Type: application/json\n\n{}\n--boundary\n\nmedia\n",
            b"--boundary\nContent-Type: application/json\n",
            b"--boundary\nContent-Type: application/json\n\n{}\n--boundary\n\nmedia\n--boundary\n\nthird\n--boundary--\n",
            b"--boundary\nContent-Type: application/json\n\n{}\n--boundary\n\nmedia\n--boundary-x\n",
            b"--boundary\nContent-Type: application/json\n\n{}\n--boundary\n\nmedia\n--boundary--\r\n",
        ] {
            assert!(
                parse_with(Full::new(Bytes::copy_from_slice(body)), Framing::Detect)
                    .await
                    .is_err(),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
    }

    #[tokio::test]
    async fn related_uploads_keep_lf_boundary_text_in_crlf_media_at_every_chunk_split() {
        // A CRLF body uses CRLF delimiters throughout, so LF plus boundary text is media.
        for payload in [
            b"AAA\n--boundary--\nBBB".as_slice(),
            b"AAA\n--boundaryX",
            b"\n--boundary\n",
            b"AAA\n--boundary\nContent-Type: text/plain\n\nBBB\n--boundary--\n",
        ] {
            let body = wire(b"{}", payload);
            for framing in FRAMINGS {
                let (metadata, media) = parse_in_chunks(&body, "boundary", framing).await;
                assert_eq!(metadata, b"{}");
                assert_eq!(media, payload, "{}", String::from_utf8_lossy(payload));
            }
        }
    }

    #[tokio::test]
    async fn multipart_parser_reads_long_headers_and_padding_in_one_byte_frames() {
        let padding = " ".repeat(HEADER_CAP - 2);
        let header = "Content-Type: application/json\r\nX-Long: ";
        let value = "x".repeat(HEADER_CAP - header.len() - 4);
        let body = format!(
            "--boundary{padding}\r\n{header}{value}\r\n\r\n{{}}\r\n--boundary{padding}\r\n\r\nmedia\r\n--boundary--{padding}\r\n"
        );
        for framing in FRAMINGS {
            let (sender, receiver) = chunk_body::channel();
            let bytes = body.clone().into_bytes();
            let producer = tokio::spawn(async move {
                for byte in bytes {
                    sender.send(Ok(Bytes::from(vec![byte]))).await.unwrap();
                }
            });
            let (metadata, media) = parse_with(receiver, framing).await.unwrap();
            assert_eq!(metadata, b"{}");
            assert_eq!(media, b"media");
            producer.await.unwrap();
        }
        for tail in [b"x\r\n".as_slice(), b"x", b"\r"] {
            let mut body = wire(b"{}", b"media");
            body.truncate(body.len() - 2);
            body.extend_from_slice(padding.as_bytes());
            body.extend_from_slice(tail);
            assert!(parse(Bytes::from(body)).await.is_err());
        }
    }

    #[tokio::test]
    async fn multipart_parser_streams_large_media_with_bounded_carry() {
        for framing in FRAMINGS {
            stream_large_media(framing).await;
        }
    }

    async fn stream_large_media(framing: Framing) {
        let (sender, receiver) = chunk_body::channel();
        let frame = Bytes::from(vec![b'x'; 64 * 1024]);
        let media = frame.clone();
        let producer = tokio::spawn(async move {
            sender
                .send(Ok(Bytes::from_static(
                    b"--boundary\r\nContent-Type: application/json\r\n\r\n{}\r\n--boundary\r\n\r\n",
                )))
                .await
                .unwrap();
            for _ in 0..256 {
                sender.send(Ok(media.clone())).await.unwrap();
            }
            sender
                .send(Ok(Bytes::from_static(b"\r\n--boundary--")))
                .await
                .unwrap();
        });
        let mut parser = Multipart::with_framing(receiver, &"boundary".parse().unwrap(), framing);
        parser.start().await.unwrap();
        parser.part_headers().await.unwrap();
        assert_eq!(read_part(&mut parser).await.unwrap(), b"{}");
        parser.media_part_headers().await.unwrap();
        let mut size = 0;
        let mut largest = 0;
        while let Some(chunk) = parser.next_chunk().await.unwrap() {
            assert!(chunk.len() <= frame.len());
            assert!(frame.as_ptr_range().contains(&chunk.as_ptr()));
            assert!(parser.carry.iter().map(Bytes::len).sum::<usize>() < parser.delimiter.len());
            largest = largest.max(chunk.len());
            assert!(chunk.iter().all(|byte| *byte == b'x'));
            size += chunk.len();
        }
        assert_eq!(size, 16 * 1024 * 1024);
        assert!(largest >= frame.len() - parser.held_back());
        parser.finish().await.unwrap();
        producer.await.unwrap();
    }

    #[test]
    fn multipart_boundary_accepts_quoted_rfc_values_and_rejects_invalid_parameters() {
        for value in [
            "multipart/related; boundary=boundary",
            "Multipart/Related; boundary=\"a b:c?\"; type=\"application/json\"",
            "multipart/related; boundary=\"a\\?b\"",
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("content-type", value.parse().unwrap());
            multipart_boundary(&headers).unwrap();
        }
        // gcloud's single-quoted boundary drops its quotes; a single-quoted value that is a
        // valid RFC token keeps them, as the RFC reads it.
        for (value, expected) in [
            (
                "multipart/related; boundary='===============N=='",
                "===============N==",
            ),
            (
                "multipart/related; boundary='a b'; type=\"application/json\"",
                "a b",
            ),
            ("multipart/related; boundary='abc'", "'abc'"),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("content-type", value.parse().unwrap());
            assert_eq!(multipart_boundary(&headers).unwrap().0, expected, "{value}");
        }
        for value in [
            "multipart/related; boundary='===unterminated",
            "multipart/related; boundary='==='x",
            "multipart/related; boundary='x '",
            "multipart/related; boundary='a\"b='",
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("content-type", value.parse().unwrap());
            assert!(multipart_boundary(&headers).is_err(), "{value}");
        }
        // Only multipart/related uploads accept the single quotes.
        let mut headers = HeaderMap::new();
        headers.insert(
            "content-type",
            "multipart/form-data; boundary='==='".parse().unwrap(),
        );
        assert!(form_data_boundary(&headers).is_err());
        for value in [
            "text/plain; boundary=x",
            "multipart/related",
            "multipart/related; boundary=",
            "multipart/related; boundary=\"\"",
            "multipart/related; boundary=\"x \"",
            "multipart/related; boundary=a:b",
            "multipart/related; boundary=\"x;z\"",
            "multipart/related; boundary=x; boundary=y",
            "multipart/related; boundary=\"unterminated",
            "multipart/related; boundary=x;",
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("content-type", value.parse().unwrap());
            assert!(multipart_boundary(&headers).is_err(), "{value}");
        }
        for length in [70, 71] {
            let mut headers = HeaderMap::new();
            headers.insert(
                "content-type",
                format!("multipart/related; boundary={}", "x".repeat(length))
                    .parse()
                    .unwrap(),
            );
            assert_eq!(multipart_boundary(&headers).is_ok(), length == 70);
        }
    }

    #[test]
    fn form_data_boundary_accepts_utf8_forms_and_rejects_other_types_and_parameters() {
        for value in [
            "multipart/form-data; boundary=----WebKitFormBoundary7MA4YWxkTrZu0gW",
            "Multipart/Form-Data; boundary=\"a b\"; charset=UTF-8",
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("content-type", value.parse().unwrap());
            form_data_boundary(&headers).unwrap();
        }
        for value in [
            "multipart/related; boundary=x",
            "multipart/form-data",
            "multipart/form-data; boundary=x; charset=latin1",
            "multipart/form-data; boundary=x; type=application/json",
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("content-type", value.parse().unwrap());
            assert!(form_data_boundary(&headers).is_err(), "{value}");
        }
        assert!(form_data_boundary(&HeaderMap::new()).is_err());
    }

    #[tokio::test]
    async fn multipart_parser_bounds_preamble_epilogue_and_headers() {
        let base = wire(b"{}", b"");
        for length in [DISCARD_CAP, DISCARD_CAP + 1] {
            let mut preamble = vec![b'p'; length];
            preamble.extend_from_slice(b"\r\n");
            preamble.extend_from_slice(&base);
            assert_eq!(
                parse(Bytes::from(preamble)).await.is_ok(),
                length == DISCARD_CAP
            );
            let mut epilogue = base.clone();
            epilogue.extend(std::iter::repeat_n(b'e', length));
            assert_eq!(
                parse(Bytes::from(epilogue)).await.is_ok(),
                length == DISCARD_CAP
            );
        }
        let mut body = b"--boundary\r\nX-Long: ".to_vec();
        body.extend(std::iter::repeat_n(b'x', HEADER_CAP));
        body.extend_from_slice(b"\r\n\r\n{}\r\n--boundary--");
        assert!(parse(Bytes::from(body)).await.is_err());
    }

    #[tokio::test]
    async fn multipart_parser_rejects_missing_parts_bad_headers_and_truncation() {
        let valid = wire(b"{}", b"media");
        for length in 0..valid.len() - 4 {
            assert!(
                parse(Bytes::copy_from_slice(&valid[..length]))
                    .await
                    .is_err(),
                "truncation {length}"
            );
        }
        for body in [b"--boundary--".as_slice(), b"--boundary\r\nBroken\r\n\r\n{}\r\n--boundary--", b"--boundary\r\nContent-Type: application/json\r\nContent-Type: application/json\r\n\r\n{}\r\n--boundary--"] {
            assert!(parse(Bytes::copy_from_slice(body)).await.is_err());
        }
        let third = String::from_utf8(valid.clone())
            .unwrap()
            .replace("--boundary--", "--boundary\r\n\r\nthird\r\n--boundary--");
        assert!(parse(Bytes::from(third)).await.is_err());
        let without_final_crlf = &valid[..valid.len() - 2];
        assert!(
            parse(Bytes::copy_from_slice(without_final_crlf))
                .await
                .is_ok()
        );
    }
}
