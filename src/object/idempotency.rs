//! Retry identifiers are opaque and must retain their exact text when used for replay.

use crate::http_header::{TextError, sole};
use hyper::HeaderMap;

pub(crate) struct IdempotencyToken<'a>(&'a str);

#[derive(Debug, thiserror::Error)]
pub(crate) enum TokenError {
    #[error(transparent)]
    Header(#[from] TextError),
    #[error("empty idempotency token")]
    Empty,
}

impl<'a> IdempotencyToken<'a> {
    pub(crate) const HEADER: &str = "x-goog-gcs-idempotency-token";

    /// The request's one token, which every route that accepts it requires as visible, nonblank
    /// text, whether or not the route replays with it. The pinned SDKs send a UUID (checked
    /// 2026-11-29), so a route that only checks the token refuses what replay could not use.
    /// The accepted token keeps its exact spelling, without trimming.
    pub(crate) fn from_headers(headers: &'a HeaderMap) -> Result<Option<Self>, TokenError> {
        let Some(value) = sole(headers, Self::HEADER).text()? else {
            return Ok(None);
        };
        if value.trim_ascii().is_empty() {
            return Err(TokenError::Empty);
        }
        Ok(Some(Self(value)))
    }

    pub(crate) fn as_str(&self) -> &'a str {
        self.0
    }
}

#[cfg(test)]
mod tests;
