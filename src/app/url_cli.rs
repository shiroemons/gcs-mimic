//! `gcs-mimic url public|sign`: object URLs built offline from explicit options, without a
//! server, the environment or the network.

use super::CliError;
use crate::clock::{Clock, SystemClock};
use crate::{
    config_input::{Fix as UrlFix, UrlStyle, option_pairs},
    diagnostics::{DiagnosticSource, Diagnostics},
};
use std::{
    collections::{BTreeMap, btree_map},
    path::Path,
};

pub(super) const URL_PUBLIC_HELP: &str =
    "Usage: gcs-mimic url public --base-url URL --bucket NAME --object NAME [--style path|virtual-hosted]
       gcs-mimic url public --config PATH --bucket NAME --object NAME [--style path|virtual-hosted]

Prints <base-url>/<bucket>/<encoded object> for the XML-style path endpoint. Bucket and object
are required exactly once, in any order. The name is percent-encoded except for RFC 3986
unreserved characters and '/'; if any '/'-separated segment is '.' or '..', '/' is encoded as %2F.
Style defaults to path; virtual-hosted uses <bucket>.<base-domain>/<object>, without a base path.
Enable the DNS base in --xml-virtual-host-domains; HTTPS needs a matching supplied certificate.
No config file is read unless --config PATH is explicit; its public_base_url supplies the default
base, overridden by --base-url. No environment, data directory or network is read, and no permission
is changed.";

pub(super) const URL_SIGN_HELP: &str =
    "Usage: gcs-mimic url sign --base-url URL --bucket NAME --object NAME --method GET|HEAD|PUT|DELETE|POST
       --expires DURATION [--signer ID --private-key PATH] [--header NAME:VALUE]...
       [--query NAME=VALUE]... [--timestamp YYYYMMDDTHHMMSSZ] [--style path|virtual-hosted]

Prints a V4 RSA signed URL for the final HTTP(S) endpoint, retaining non-default ports.
Without --signer and --private-key it signs as the built-in test-signer@gcs-mimic.invalid,
whose private key is published: such URLs authenticate nothing outside local tests.
The base may come from --base-url URL or an explicit --config PATH containing public_base_url.
Default HTTP port 80 and HTTPS port 443 are omitted before signing, as browsers send Host.
Duration is integer seconds, or an integer with s/m/h/d suffix, from 1 second through 7 days.
Private keys must be local RSA PKCS#8 or PKCS#1 PEM files (at most 16 KiB).
POST signs only a resumable upload start, so it needs --header x-goog-resumable:start.
Headers may repeat; Host is derived from the final URL and cannot be overridden.
Query names and values are literal, encoded before signing; duplicate names are rejected.
Style defaults to path; virtual-hosted prepends the bucket to a DNS base with no path prefix.
Enable that base in --xml-virtual-host-domains; HTTPS requires a matching supplied certificate.
No config file is read unless --config PATH is explicit; its public_base_url supplies the default
base, overridden by --base-url. No environment, Google IAM call or permission change occurs.";

/// Prints the URL a `url` helper builds, after reading an explicit `--config` base.
pub(super) fn url_command(
    args: &[String],
    build: fn(&[String], Option<String>) -> Result<String, UrlFix>,
) -> Result<(), CliError> {
    let configured = helper_public_base(args)?;
    let url = build(args, configured)
        .map_err(|UrlFix(fix)| Diagnostics::error(DiagnosticSource::Cli, "url", fix))?;
    println!("{url}");
    Ok(())
}

pub(super) fn helper_public_base(args: &[String]) -> Result<Option<String>, Diagnostics> {
    let file = option_pairs(args)
        .filter_map(Result::ok)
        .find(|(name, _)| *name == "--config");
    match file {
        Some((_, value)) => crate::config::read_public_base_url(value).map_err(Diagnostics::from),
        None => Ok(None),
    }
}

/// The options `url public` accepts, each at most once.
pub(super) const URL_PUBLIC_OPTIONS: [&str; 5] =
    ["--base-url", "--config", "--bucket", "--object", "--style"];

/// The options `url sign` accepts at most once; `--header` and `--query` may repeat.
pub(super) const URL_SIGN_OPTIONS: [&str; 10] = [
    "--base-url",
    "--config",
    "--bucket",
    "--object",
    "--method",
    "--expires",
    "--signer",
    "--private-key",
    "--timestamp",
    "--style",
];

/// The options of a `url` helper that may each be given once.
pub(super) struct UrlOptions<'a> {
    values: BTreeMap<&'a str, &'a str>,
    /// The usage text that a missing option's error repeats.
    help: &'static str,
}

impl<'a> UrlOptions<'a> {
    fn new(help: &'static str) -> Self {
        Self {
            values: BTreeMap::new(),
            help,
        }
    }

    fn insert(&mut self, name: &'a str, value: &'a str) -> Result<(), UrlFix> {
        match self.values.entry(name) {
            btree_map::Entry::Vacant(entry) => {
                entry.insert(value);
                Ok(())
            }
            btree_map::Entry::Occupied(_) => Err(format!("duplicate option: {name}").into()),
        }
    }

    fn get(&self, name: &str) -> Option<&'a str> {
        self.values.get(name).copied()
    }

    fn required(&self, name: &str) -> Result<&'a str, UrlFix> {
        self.get(name)
            .ok_or_else(|| format!("missing required option: {name}\n{}", self.help).into())
    }

    /// The object URL both helpers start from, in the selected style.
    fn object_url(&self, configured: Option<String>) -> Result<String, UrlFix> {
        let build = match self.get("--style").unwrap_or("path").parse()? {
            UrlStyle::Path => crate::url::public_object_url,
            UrlStyle::VirtualHosted => crate::url::virtual_host_object_url,
        };
        let base = self.get("--base-url").map(str::to_owned).or(configured).ok_or(
            "missing required option: --base-url; provide --base-url URL or --config PATH containing public_base_url.",
        )?;
        build(
            &base,
            self.required("--bucket")?,
            self.required("--object")?,
        )
        .map_err(|error| error.to_string().into())
    }
}

pub(super) fn url_public(args: &[String], configured: Option<String>) -> Result<String, UrlFix> {
    let mut options = UrlOptions::new(URL_PUBLIC_HELP);
    for pair in option_pairs(args) {
        let (name, value) = pair.map_err(|_| {
            format!("url public options require --name VALUE pairs\n{URL_PUBLIC_HELP}")
        })?;
        if !URL_PUBLIC_OPTIONS.contains(&name) {
            return Err(format!("unknown url public option: {name}\n{URL_PUBLIC_HELP}").into());
        }
        options.insert(name, value)?;
    }
    options.object_url(configured)
}

pub(super) fn url_sign(args: &[String], configured: Option<String>) -> Result<String, UrlFix> {
    let mut options = UrlOptions::new(URL_SIGN_HELP);
    let mut headers = hyper::HeaderMap::new();
    let mut query = Vec::new();
    for pair in option_pairs(args) {
        let (name, value) = pair
            .map_err(|_| format!("url sign options require --name VALUE pairs\n{URL_SIGN_HELP}"))?;
        if name == "--header" {
            let (key, value) = value.split_once(':').ok_or("header must be NAME:VALUE")?;
            let key = hyper::header::HeaderName::from_bytes(key.as_bytes())
                .map_err(|_| "invalid header name")?;
            headers.append(key, value.parse().map_err(|_| "invalid header value")?);
        } else if name == "--query" {
            let (key, value) = value.split_once('=').ok_or("query must be NAME=VALUE")?;
            if key.is_empty() {
                return Err("query name must not be empty".into());
            }
            query.push(format!(
                "{}={}",
                crate::auth::signature::encode_query_component(key),
                crate::auth::signature::encode_query_component(value)
            ));
        } else {
            if !URL_SIGN_OPTIONS.contains(&name) {
                return Err(format!("unknown url sign option: {name}").into());
            }
            options.insert(name, value)?;
        }
    }
    let mut url = options.object_url(configured)?;
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query.join("&"));
    }
    let method = options
        .required("--method")?
        .parse()
        .map_err(|_| "invalid signing method")?;
    let duration = options.required("--expires")?;
    let expires = crate::config_input::duration(
        duration,
        &[("s", 1), ("m", 60), ("h", 3600), ("d", 86400), ("", 1)],
    )
    .ok()
    .filter(|_| duration.as_bytes().first().is_some_and(u8::is_ascii_digit))
    .ok_or("invalid signing duration")?;
    let now = options
        .get("--timestamp")
        .map(crate::auth::signature::parse_timestamp)
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_else(|| SystemClock.now());
    let (signer, key) = signing_credentials(&options)?;
    crate::auth::signature::sign_url(crate::auth::signature::SignUrlRequest {
        url: &url,
        method: &method,
        signer,
        private_key: &key,
        expires,
        now,
        headers,
    })
    .map_err(|error| error.to_string().into())
}

/// The explicit signer and its key file, or the built-in test signer when neither is given. A
/// signer without its key, or a key without its signer, would sign as someone unintended.
pub(super) fn signing_credentials<'a>(
    options: &UrlOptions<'a>,
) -> Result<(&'a str, std::borrow::Cow<'static, [u8]>), UrlFix> {
    use crate::auth::test_signer;
    match (options.get("--signer"), options.get("--private-key")) {
        (None, None) => Ok((
            test_signer::ID,
            std::borrow::Cow::Borrowed(test_signer::PRIVATE_KEY_PEM.as_bytes()),
        )),
        (Some(signer), Some(path)) => {
            let key = crate::bounded_file::read(Path::new(path), 16_384).map_err(|error| {
                match error {
                    crate::bounded_file::ReadError::Limit => {
                        "Private key exceeds 16 KiB; provide a bounded RSA PEM file."
                    }
                    crate::bounded_file::ReadError::Io(_) => {
                        "Cannot read private key; provide a readable local RSA PEM file."
                    }
                }
            })?;
            Ok((signer, std::borrow::Cow::Owned(key)))
        }
        (Some(_), None) | (None, Some(_)) => Err(format!(
            "--signer and --private-key must be given together; omit both to sign as the built-in test signer {}\n{URL_SIGN_HELP}",
            test_signer::ID
        )
        .into()),
    }
}
