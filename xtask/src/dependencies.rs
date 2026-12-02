use crate::{UnknownName, Verdict, date::Date, named};
use exceptions::{Deferrals, Exceptions, Inputs, Report};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::Read,
    path::Path,
    process::{Command, Stdio},
    str::FromStr,
    time::{SystemTime, UNIX_EPOCH},
};
mod clients;
mod exceptions;
mod images;
mod platforms;
mod rust_image;

pub use images::update_images;

type Result<T> = std::result::Result<T, String>;
const MAX_RESPONSE: u64 = 8 * 1024 * 1024;

/// The dependency snapshot. It also declares the GitHub Actions, Docker images and apt packages
/// the check compares, so an exception for one of them names it as the manifest.
const LEDGER: &str = "compatibility/dependency-status.json";
/// The manifest of the pinned Rust toolchain.
const RUST_TOOLCHAIN: &str = "rust-toolchain.toml";
/// The workspace manifest, which declares the direct crates the check compares.
const WORKSPACE: &str = "Cargo.toml";

named! {
    /// Ecosystems whose pins live in a registry manifest checked by `check_registry_sdk`.
    pub(crate) enum RegistryEcosystem { Npm => "npm", Pypi => "pypi", Composer => "composer" }
}

named! {
    /// Standalone client graphs checked by `clients::check`. `SourceArchive` is a client without a
    /// package manager whose Dockerfile pins GitHub release archives by SHA-256.
    pub(crate) enum ClientEcosystem {
        Cargo => "cargo",
        Maven => "maven",
        Nuget => "nuget",
        SourceArchive => "source-archive",
    }
}

/// `sdk_ecosystems[].ecosystem` of the dependency ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Ecosystem {
    Go,
    Ruby,
    Registry(RegistryEcosystem),
    Client(ClientEcosystem),
}

impl FromStr for Ecosystem {
    type Err = UnknownName;

    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        match text {
            "go" => Ok(Self::Go),
            "ruby" => Ok(Self::Ruby),
            _ => text
                .parse()
                .map(Self::Registry)
                .or_else(|UnknownName| text.parse().map(Self::Client)),
        }
    }
}

impl fmt::Display for Ecosystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Go => f.write_str("go"),
            Self::Ruby => f.write_str("ruby"),
            Self::Registry(ecosystem) => ecosystem.fmt(f),
            Self::Client(ecosystem) => ecosystem.fmt(f),
        }
    }
}

/// What curl writes before the status line.
#[derive(Clone, Copy)]
enum CurlOutput {
    Body,
    /// The response headers first, for a registry's digest header.
    HeadersAndBody,
}

fn fetch(url: &str, headers: &[String]) -> Result<String> {
    success(url, fetch_response(url, headers, CurlOutput::Body)?)
}

/// A registry manifest request: its digest header and its JSON index.
fn fetch_manifest(url: &str, headers: &[String]) -> Result<(String, Value)> {
    registry_response(&success(
        url,
        fetch_response(url, headers, CurlOutput::HeadersAndBody)?,
    )?)
}

/// The body of a 2xx response; any other status fails the fetch.
fn success(url: &str, (status, body): (u16, String)) -> Result<String> {
    if !(200..300).contains(&status) {
        return Err(format!("fetch failed: {url}: HTTP {status}"));
    }
    Ok(body)
}

/// A manifest request for a tag that may not be published yet: `None` when the registry answers
/// that it knows no manifest under the tag, and the digest and index otherwise. Any other failure
/// stays an error, so a wrong repository or a refused token cannot read as an unpublished tag.
fn published_manifest(
    url: &str,
    (status, response): (u16, String),
) -> Result<Option<(String, Value)>> {
    if status == 404 {
        let (_, body) = registry_headers(&response)?;
        let unknown_tag = json(body).is_ok_and(|body| {
            body["errors"]
                .as_array()
                .is_some_and(|errors| errors.iter().any(|e| e["code"] == "MANIFEST_UNKNOWN"))
        });
        if unknown_tag {
            return Ok(None);
        }
    }
    registry_response(&success(url, (status, response))?).map(Some)
}

// Unauthenticated GitHub API calls share a small per-IP limit on hosted runners.
// The prefix check keeps the token away from response-supplied URLs on other hosts.
fn github_api_headers(url: &str, token: Option<&str>) -> Vec<String> {
    match token.map(str::trim) {
        Some(token) if !token.is_empty() && url.starts_with("https://api.github.com/") => {
            vec![format!("Authorization: Bearer {token}")]
        }
        _ => Vec::new(),
    }
}

fn fetch_github_api(url: &str) -> Result<String> {
    let token = std::env::var("GITHUB_TOKEN").ok();
    fetch(url, &github_api_headers(url, token.as_deref()))
}

fn fetch_response(url: &str, headers: &[String], output: CurlOutput) -> Result<(u16, String)> {
    let mut command = Command::new("curl");
    command.args([
        "--disable",
        "--silent",
        "--show-error",
        "--compressed",
        "--location",
        "--proto",
        "=https",
        "--max-time",
        "30",
        "--max-filesize",
        "8388608",
        "--user-agent",
        "gcs-mimic-dependency-check",
        "--write-out",
        "\n%{http_code}",
    ]);
    match output {
        CurlOutput::Body => {}
        CurlOutput::HeadersAndBody => {
            command.arg("--include");
        }
    }
    for header in headers {
        command.args(["--header", header]);
    }
    let mut child = command
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("curl: {e}"))?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or("curl stdout was not captured")?
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut bytes);
    if bytes.len() as u64 > MAX_RESPONSE || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    read.map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err(format!("response exceeds 8 MiB: {url}"));
    }
    if !status.success() {
        return Err(format!("fetch failed: {url}: {status}"));
    }
    let response = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let (body, status) = response.rsplit_once('\n').ok_or("missing HTTP status")?;
    Ok((
        status.parse().map_err(|_| "invalid HTTP status")?,
        body.to_owned(),
    ))
}

pub(crate) fn scalar(source: &str, key: &str) -> Result<String> {
    let prefix = format!("{key} = \"");
    let values: Vec<_> = source
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix(&prefix)
                .and_then(|v| v.strip_suffix('"'))
        })
        .collect();
    if values.len() != 1 {
        return Err(format!("expected one quoted {key}"));
    }
    Ok(values[0].to_owned())
}

pub(crate) fn version(text: &str) -> Option<(u64, u64, u64)> {
    let pieces: Vec<_> = text.split('.').collect();
    if pieces.len() != 3
        || pieces
            .iter()
            .any(|v| v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some((
        pieces[0].parse().ok()?,
        pieces[1].parse().ok()?,
        pieces[2].parse().ok()?,
    ))
}

#[derive(Debug, PartialEq)]
struct GoModule {
    go: String,
    toolchain: String,
    direct: BTreeMap<String, String>,
}

fn go_mod(source: &str) -> Result<GoModule> {
    let mut go = None;
    let mut toolchain = None;
    let mut direct = BTreeMap::new();
    let mut block = false;
    for line in source.lines() {
        let (code, comment) = line.split_once("//").unwrap_or((line, ""));
        let words: Vec<_> = code.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        let requirement = if block {
            if words == [")"] {
                block = false;
                continue;
            }
            words.as_slice()
        } else {
            match words.as_slice() {
                ["module", _] => continue,
                ["go", value] if go.is_none() && version(value).is_some() => {
                    go = Some((*value).to_owned());
                    continue;
                }
                ["toolchain", value]
                    if toolchain.is_none()
                        && value.strip_prefix("go").and_then(version).is_some() =>
                {
                    toolchain = Some(value[2..].to_owned());
                    continue;
                }
                ["require", "("] => {
                    block = true;
                    continue;
                }
                ["require", rest @ ..] => rest,
                _ => return Err(format!("unsupported Go manifest directive: {code}")),
            }
        };
        let [name, pin] = requirement else {
            return Err(format!("invalid Go requirement: {code}"));
        };
        if comment.trim() == "indirect" {
            continue;
        }
        if (go_stable_version(pin).is_none() && go_pseudo_version(pin).is_none())
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/.-_".contains(&b))
            || direct
                .insert((*name).to_owned(), (*pin).to_owned())
                .is_some()
        {
            return Err(format!(
                "invalid or duplicate direct Go requirement: {code}"
            ));
        }
    }
    if block || direct.is_empty() {
        return Err("unterminated or empty direct Go requirements".into());
    }
    Ok(GoModule {
        go: go.ok_or("missing exact Go version")?,
        toolchain: toolchain.ok_or("missing exact Go toolchain")?,
        direct,
    })
}

fn go_stable_version(name: &str) -> Option<(u64, u64, u64)> {
    let core = name.strip_prefix('v')?;
    version(core.trim_suffix("+incompatible"))
}

/// Returns the commit timestamp of a Go pseudo-version, such as
/// `v0.0.0-20260715232425-e75dac1f907d` or `v1.2.4-0.20260715232425-e75dac1f907d`,
/// which is how a module without tagged releases is published.
fn go_pseudo_version(name: &str) -> Option<&str> {
    let (rest, hash) = name.rsplit_once('-')?;
    let (base, stamp) = rest.split_once('-')?;
    let stamp = stamp.rsplit('.').next()?;
    let valid = hash.len() == 12
        && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && stamp.len() == 14
        && stamp.bytes().all(|b| b.is_ascii_digit())
        && go_stable_version(base).is_some();
    valid.then_some(stamp)
}

fn proxy_path(name: &str) -> String {
    name.chars()
        .flat_map(|c| {
            if c.is_ascii_uppercase() {
                vec!['!', c.to_ascii_lowercase()]
            } else {
                vec![c]
            }
        })
        .collect()
}

fn go_retractions(source: &str) -> Result<Vec<(String, String)>> {
    let mut block = false;
    let mut ranges = Vec::new();
    for line in source.lines() {
        let code = line.split_once("//").map_or(line, |(code, _)| code).trim();
        let value = if block {
            if code == ")" {
                block = false;
                continue;
            }
            code
        } else if let Some(value) = code
            .strip_prefix("retract ")
            .or_else(|| code.strip_prefix("retract\t"))
        {
            if value.trim() == "(" {
                block = true;
                continue;
            }
            value.trim()
        } else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        let (low, high) =
            if let Some(range) = value.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let (low, high) = range.split_once(',').ok_or("invalid Go retraction range")?;
                (low.trim(), high.trim())
            } else {
                (value, value)
            };
        go_version_bound(low)?;
        go_version_bound(high)?;
        ranges.push((low.to_owned(), high.to_owned()));
    }
    if block {
        return Err("unterminated Go retractions".into());
    }
    Ok(ranges)
}

fn go_version_bound(name: &str) -> Result<((u64, u64, u64), bool)> {
    let name = name.strip_prefix('v').ok_or("invalid Go version prefix")?;
    let name = name.trim_suffix("+incompatible");
    let (core, pre) = name
        .split_once('-')
        .map_or((name, None), |(v, p)| (v, Some(p)));
    if pre.is_some_and(|p| {
        p.is_empty()
            || !p
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    }) {
        return Err("invalid Go prerelease bound".into());
    }
    Ok((version(core).ok_or("invalid Go version")?, pre.is_none()))
}

fn latest_go_module(versions: &str, manifest: &str) -> Result<String> {
    let retractions = go_retractions(manifest)?;
    let mut latest = None;
    for name in versions.lines().map(str::trim) {
        let Some(v) = go_stable_version(name) else {
            continue;
        };
        let mut retracted = false;
        for (low, high) in &retractions {
            retracted |=
                go_version_bound(low)? <= (v, true) && (v, true) <= go_version_bound(high)?;
        }
        if !retracted && latest.as_ref().is_none_or(|(current, _)| v > *current) {
            latest = Some((v, name.to_owned()));
        }
    }
    latest
        .map(|(_, name)| name)
        .ok_or("no non-retracted stable Go module version".into())
}

fn go_proxy_response(status: u16, body: String) -> Result<Option<String>> {
    match status {
        200 => Ok(Some(body)),
        404 | 410 => Ok(None),
        _ => Err(format!("Go module proxy returned HTTP {status}")),
    }
}

fn latest_go_dependency(
    name: &str,
    fetch: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<String> {
    latest_stable_go(name, fetch)?.ok_or_else(|| format!("missing Go module: {name}"))
}

/// A pseudo-version pin targets the newest stable release once the module has
/// one; until then it follows the proxy's `@latest` pseudo-version.
fn latest_untagged_go(
    name: &str,
    mut fetch: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<String> {
    if let Some(stable) = latest_stable_go(name, &mut fetch)? {
        return Ok(stable);
    }
    let url = format!("https://proxy.golang.org/{}/@latest", proxy_path(name));
    let info = json(&fetch(&url)?.ok_or_else(|| format!("missing Go module: {name}"))?)?;
    let latest = text(&info, "Version")?;
    go_pseudo_version(latest)
        .map(|_| latest.to_owned())
        .ok_or_else(|| format!("invalid Go pseudo-version for {name}: {latest}"))
}

fn latest_stable_go(
    name: &str,
    mut fetch: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<Option<String>> {
    let (root, major) = match name.rsplit_once("/v") {
        Some((root, suffix)) => match suffix.parse::<u64>() {
            Ok(major) if major >= 2 => (root, major),
            _ => (name, 1),
        },
        None => (name, 1),
    };
    let mut path = name.to_owned();
    let mut major = major;
    let mut latest = None;
    loop {
        let base = format!("https://proxy.golang.org/{}", proxy_path(&path));
        let Some(versions) = fetch(&format!("{base}/@v/list"))? else {
            return Ok(latest);
        };
        let highest = versions
            .lines()
            .filter_map(|name| Some((go_stable_version(name)?, name)))
            .max_by_key(|(v, _)| *v)
            .map(|(_, name)| name);
        if let Some(highest) = highest {
            // Go loads retractions from the highest release, including self-retractions.
            let manifest =
                fetch(&format!("{base}/@v/{highest}.mod"))?.ok_or("missing Go module manifest")?;
            let candidate = latest_go_module(&versions, &manifest)?;
            if latest.as_ref().is_none_or(|current: &String| {
                go_stable_version(&candidate) > go_stable_version(current)
            }) {
                latest = Some(candidate);
            }
        }
        major = major.checked_add(1).ok_or("Go major version overflow")?;
        path = format!("{root}/v{major}");
    }
}

/// The `go` directive a manifest should declare, given the stable releases go.dev lists: the
/// newest patch of each supported release series. The published `go/` module declares the
/// oldest supported series, so that a user on either series can require it without raising
/// their own directive; every other manifest tracks the newest series.
fn go_language_baseline(
    manifest: &str,
    stable: impl Iterator<Item = (u64, u64, u64)>,
) -> Option<String> {
    let series = stable.map(|(major, minor, _)| (major, minor));
    let (major, minor) = if manifest == "go/go.mod" {
        series.min()?
    } else {
        series.max()?
    };
    Some(format!("{major}.{minor}.0"))
}

fn check_go(root: &Path, scope: &Value, inputs: &mut Inputs<'_>) -> Result<bool> {
    if !matches!(
        text(scope, "manifest")?,
        "sdk-tests/go/go.mod" | "sdk-scorecard/go/go.mod" | "go/go.mod" | "go/sourceexport/go.mod"
    ) {
        return Err("unsupported SDK ecosystem or manifest".into());
    }
    let module = go_mod(
        &std::fs::read_to_string(root.join(text(scope, "manifest")?)).map_err(|e| e.to_string())?,
    )?;
    clients::snapshot_pins(scope, &module.direct)?;
    if scope["toolchain"]["version"] != module.toolchain || scope["toolchain"]["go"] != module.go {
        return Err("Go toolchain snapshot mismatch".into());
    }
    let sum = std::fs::read_to_string(root.join(text(scope, "manifest")?).with_file_name("go.sum"))
        .map_err(|e| e.to_string())?;
    for (name, pin) in &module.direct {
        if !sum
            .lines()
            .any(|line| line.starts_with(&format!("{name} {pin} h1:")))
        {
            return Err(format!("Go checksum lock mismatch: {name}"));
        }
    }
    let releases = json(&fetch("https://go.dev/dl/?mode=json", &[])?)?;
    let stable: Vec<_> = releases
        .as_array()
        .ok_or("invalid Go releases")?
        .iter()
        .filter(|r| r["stable"] == true)
        .filter_map(|r| {
            let name = r["version"].as_str()?.strip_prefix("go")?;
            Some((version(name)?, name))
        })
        .collect();
    let (_, latest) = stable
        .iter()
        .max_by_key(|(v, _)| *v)
        .ok_or("no stable Go release")?;
    let baseline = go_language_baseline(text(scope, "manifest")?, stable.iter().map(|(v, _)| *v))
        .ok_or("no stable Go release")?;
    let mut drift = inputs.compare("Go language baseline", &module.go, &baseline);
    drift |= inputs.compare("Go toolchain", &module.toolchain, latest);
    for (name, current) in module.direct {
        let proxy = |url: &str| {
            let (status, body) = fetch_response(url, &[], CurlOutput::Body)?;
            go_proxy_response(status, body).map_err(|error| format!("{url}: {error}"))
        };
        let latest = if go_pseudo_version(&current).is_some() {
            latest_untagged_go(&name, proxy)?
        } else {
            latest_go_dependency(&name, proxy)?
        };
        if text(scope, "manifest")? == "go/sourceexport/go.mod"
            && name == "github.com/fsouza/fake-gcs-server"
        {
            if current != "v1.56.1" {
                return Err(
                    "source exporter must retain its explicit v1.56.1 reference baseline".into(),
                );
            }
            println!(
                "{name}: PINNED_REFERENCE current={current} latest={latest}; migration contract is revision 896ece51e49eed0946089f3089f6343855c0d106"
            );
            continue;
        }
        drift |= inputs.compare(&name, &current, &latest);
    }
    Ok(drift)
}

fn ruby_manifest(source: &str) -> Result<BTreeMap<String, String>> {
    let mut direct = BTreeMap::new();
    let mut registry = false;
    for line in source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if line.starts_with('#') || line == "ruby file: \".ruby-version\"" {
            continue;
        }
        if line == "source \"https://rubygems.org\"" && !registry {
            registry = true;
            continue;
        }
        let (name, pin) = line
            .strip_prefix("gem \"")
            .and_then(|line| line.strip_suffix('"'))
            .and_then(|line| line.split_once("\", \"= "))
            .ok_or_else(|| format!("unsupported Ruby manifest directive: {line}"))?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            || gem_version(pin).is_none()
            || direct.insert(name.to_owned(), pin.to_owned()).is_some()
        {
            return Err(format!(
                "invalid or duplicate direct Ruby requirement: {line}"
            ));
        }
    }
    if !registry || direct.is_empty() {
        return Err("missing RubyGems registry or direct Ruby requirements".into());
    }
    Ok(direct)
}

fn latest_ruby(source: &str) -> Result<&str> {
    let mut releases = source.lines().filter_map(|line| {
        line.strip_prefix("The current stable version is ")?
            .strip_suffix('.')
    });
    let latest = releases.next().ok_or("missing stable Ruby release")?;
    if version(latest).is_none() || releases.next().is_some() {
        return Err("invalid stable Ruby release".into());
    }
    Ok(latest)
}

fn latest_gem(source: &str) -> Result<String> {
    let releases = json(source)?;
    releases
        .as_array()
        .ok_or("invalid RubyGems versions")?
        .iter()
        .filter(|release| release["prerelease"] == false && release["yanked"] != true)
        .filter_map(|release| {
            let name = release["number"].as_str()?;
            Some((gem_version(name)?, name))
        })
        .max_by(|(left, _), (right, _)| left.cmp(right))
        .map(|(_, name)| name.to_owned())
        .ok_or("no non-yanked stable gem release".into())
}

fn gem_version(pin: &str) -> Option<Vec<u64>> {
    pin.split('.')
        .map(|piece| {
            if piece.is_empty() || !piece.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            piece.parse().ok()
        })
        .collect()
}

fn check_ruby(root: &Path, scope: &Value, inputs: &mut Inputs<'_>) -> Result<bool> {
    let directory = ruby_directory(root, text(scope, "manifest")?)?;
    let direct = ruby_manifest(
        &std::fs::read_to_string(directory.join("Gemfile")).map_err(|e| e.to_string())?,
    )?;
    let current =
        std::fs::read_to_string(directory.join(".ruby-version")).map_err(|e| e.to_string())?;
    if version(current.trim()).is_none() {
        return Err("invalid pinned Ruby version".into());
    }
    let releases = fetch("https://www.ruby-lang.org/en/downloads.md", &[])?;
    let mut drift = inputs.compare("Ruby toolchain", current.trim(), latest_ruby(&releases)?);
    let lock =
        std::fs::read_to_string(directory.join("Gemfile.lock")).map_err(|e| e.to_string())?;
    let bundler = lock
        .split_once("\nBUNDLED WITH\n")
        .map(|(_, pin)| pin.trim())
        .filter(|pin| gem_version(pin).is_some())
        .ok_or("missing exact Bundler lockfile pin")?;
    for (name, current) in direct
        .iter()
        .map(|(name, pin)| (name.as_str(), pin.as_str()))
        .chain(std::iter::once(("bundler", bundler)))
    {
        if name != "bundler" && !ruby_lock_pin(&lock, name, current) {
            return Err(format!("Ruby lockfile pin mismatch: {name}"));
        }
        let latest = latest_gem(&fetch(
            &format!("https://rubygems.org/api/v1/versions/{name}.json"),
            &[],
        )?)?;
        drift |= inputs.compare(name, current, &latest);
    }
    Ok(drift)
}

fn ruby_lock_pin(lock: &str, name: &str, current: &str) -> bool {
    let prefix = format!("    {name} (");
    let mut found = false;
    for resolved in lock
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix)?.strip_suffix(')'))
    {
        let (version, platform) = resolved.split_once('-').unwrap_or((resolved, "ruby"));
        if version != current || platform.is_empty() {
            return false;
        }
        found = true;
    }
    found
}

/// Every Ruby manifest the freshness check reads. Each keeps its own lockfile, so each needs a
/// snapshot entry even where the pins agree; a missing one fails instead of going unchecked.
const RUBY_MANIFESTS: &[&str] = &[
    "sdk-tests/ruby/Gemfile",
    "sdk-tests/ruby/active_storage/Gemfile",
    "sdk-scorecard/ruby/Gemfile",
];

fn ruby_directory(root: &Path, manifest: &str) -> Result<std::path::PathBuf> {
    if !RUBY_MANIFESTS.contains(&manifest) {
        return Err("unsupported Ruby SDK manifest".into());
    }
    root.join(manifest)
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "Ruby SDK manifest has no directory".into())
}

fn index_path(name: &str) -> String {
    match name.len() {
        1 => format!("1/{name}"),
        2 => format!("2/{name}"),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    }
}

fn latest_crate(source: &str) -> Result<String> {
    let releases = source
        .lines()
        .filter(|s| !s.trim().is_empty())
        .map(serde_json::from_str::<Value>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    releases
        .iter()
        .filter(|r| r["yanked"] == false)
        .filter_map(|r| {
            let name = r["vers"].as_str()?;
            Some((version(name)?, name))
        })
        .max_by_key(|(v, _)| *v)
        .map(|(_, name)| name.to_owned())
        .ok_or("no non-yanked stable crate release".into())
}

/// A package-registry SDK manifest the freshness check reads.
struct RegistryManifest {
    ecosystem: RegistryEcosystem,
    manifest: &'static str,
    /// Exact runtime pin beside the manifest, checked against the newest stable release.
    runtime_pin: Option<&'static str>,
    /// The releases the manifest's pins are judged against.
    line: ReleaseLine,
}

/// The releases a pin must keep up with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseLine {
    /// The newest stable release, new majors included.
    Newest,
    /// The newest release of one major, for a manifest that keeps testing a previous major
    /// after a newer one is adopted elsewhere.
    Major(u64),
}

impl ReleaseLine {
    fn contains(self, (major, _, _): (u64, u64, u64)) -> bool {
        match self {
            Self::Newest => true,
            Self::Major(line) => major == line,
        }
    }
}

// The optional scorecard and the official SDK suites keep separate manifests and
// lockfiles, so every one is declared and checked even when their pins agree.
const REGISTRY_MANIFESTS: &[RegistryManifest] = &[
    RegistryManifest {
        ecosystem: RegistryEcosystem::Npm,
        manifest: "sdk-scorecard/node/package.json",
        runtime_pin: None,
        line: ReleaseLine::Newest,
    },
    RegistryManifest {
        ecosystem: RegistryEcosystem::Npm,
        manifest: "sdk-tests/node/package.json",
        runtime_pin: None,
        line: ReleaseLine::Newest,
    },
    // The Node.js suite also runs against the previous major line of @google-cloud/storage.
    RegistryManifest {
        ecosystem: RegistryEcosystem::Npm,
        manifest: "sdk-tests/node/storage-8/package.json",
        runtime_pin: None,
        line: ReleaseLine::Major(8),
    },
    RegistryManifest {
        ecosystem: RegistryEcosystem::Npm,
        manifest: "sdk-tests/testcontainers/node/package.json",
        runtime_pin: None,
        line: ReleaseLine::Newest,
    },
    RegistryManifest {
        ecosystem: RegistryEcosystem::Pypi,
        manifest: "sdk-scorecard/python/pyproject.toml",
        runtime_pin: Some("sdk-scorecard/python/.python-version"),
        line: ReleaseLine::Newest,
    },
    RegistryManifest {
        ecosystem: RegistryEcosystem::Pypi,
        manifest: "sdk-tests/python/pyproject.toml",
        runtime_pin: Some("sdk-tests/python/.python-version"),
        line: ReleaseLine::Newest,
    },
    RegistryManifest {
        ecosystem: RegistryEcosystem::Composer,
        manifest: "sdk-scorecard/php/composer.json",
        runtime_pin: None,
        line: ReleaseLine::Newest,
    },
    RegistryManifest {
        ecosystem: RegistryEcosystem::Composer,
        manifest: "sdk-tests/php/composer.json",
        runtime_pin: None,
        line: ReleaseLine::Newest,
    },
];

fn registry_manifest(
    ecosystem: RegistryEcosystem,
    manifest: &str,
) -> Result<&'static RegistryManifest> {
    REGISTRY_MANIFESTS
        .iter()
        .find(|entry| entry.ecosystem == ecosystem && entry.manifest == manifest)
        .ok_or_else(|| format!("unsupported {ecosystem} SDK manifest: {manifest}"))
}

fn latest_python(source: &str) -> Result<String> {
    json(source)?
        .as_array()
        .ok_or("invalid Python releases")?
        .iter()
        .filter(|release| release["is_published"] == true && release["pre_release"] == false)
        .filter_map(|release| {
            let name = release["name"].as_str()?.strip_prefix("Python ")?;
            Some((version(name)?, name))
        })
        .max_by_key(|(numeric, _)| *numeric)
        .map(|(_, name)| name.to_owned())
        .ok_or("no published stable Python release".into())
}

fn check_python_runtime(
    root: &Path,
    scope: &Value,
    pin: &str,
    inputs: &mut Inputs<'_>,
) -> Result<bool> {
    let current = std::fs::read_to_string(root.join(pin)).map_err(|e| e.to_string())?;
    let current = current.trim();
    if version(current).is_none() {
        return Err(format!("invalid pinned Python version: {pin}"));
    }
    if text(&scope["toolchain"], "pin")? != pin || text(&scope["toolchain"], "version")? != current
    {
        return Err(format!("Python toolchain snapshot mismatch: {pin}"));
    }
    let releases = fetch(
        "https://www.python.org/api/v2/downloads/release/?is_published=true&pre_release=false",
        &[],
    )?;
    Ok(inputs.compare(
        &format!("Python toolchain ({pin})"),
        current,
        &latest_python(&releases)?,
    ))
}

fn registry_pins(source: &str, ecosystem: RegistryEcosystem) -> Result<BTreeMap<String, String>> {
    let pins: BTreeMap<String, String> = match ecosystem {
        RegistryEcosystem::Npm => serde_json::from_value(json(source)?["dependencies"].clone())
            .map_err(|e| e.to_string())?,
        RegistryEcosystem::Composer => {
            let mut pins: BTreeMap<String, String> =
                serde_json::from_value(json(source)?["require"].clone())
                    .map_err(|e| e.to_string())?;
            pins.remove("php");
            pins
        }
        RegistryEcosystem::Pypi => {
            // The Python harnesses deliberately use a single JSON-compatible array of exact pins.
            let entries: Vec<String> = serde_json::from_value(json(
                source
                    .lines()
                    .find_map(|line| line.strip_prefix("dependencies = "))
                    .ok_or("missing Python dependencies array")?,
            )?)
            .map_err(|e| e.to_string())?;
            let mut pins = BTreeMap::new();
            for entry in entries {
                let (requirement, pin) = entry
                    .split_once("==")
                    .ok_or("Python dependency must be exact")?;
                if pins
                    .insert(python_distribution(requirement)?.to_owned(), pin.to_owned())
                    .is_some()
                {
                    return Err("duplicate Python dependency".into());
                }
            }
            pins
        }
    };
    if pins.is_empty()
        || pins.iter().any(|(name, pin)| {
            version(pin).is_none()
                || name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"@/._-".contains(&byte))
        })
    {
        return Err("SDK dependencies must have valid names and exact stable pins".into());
    }
    Ok(pins)
}

/// The distribution a Python requirement names. Extras such as `[grpc]` select optional
/// dependencies of that same release, so the registry and the snapshot track the bare name.
fn python_distribution(requirement: &str) -> Result<&str> {
    let Some((name, extras)) = requirement.split_once('[') else {
        return Ok(requirement);
    };
    let valid = extras.strip_suffix(']').is_some_and(|extras| {
        extras.split(',').all(|extra| {
            !extra.is_empty()
                && extra
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
    });
    if valid {
        Ok(name)
    } else {
        Err("Python extras must be a closed, comma-separated list of names".into())
    }
}

fn latest_registry_dependency(
    source: &str,
    ecosystem: RegistryEcosystem,
    name: &str,
    line: ReleaseLine,
) -> Result<String> {
    let metadata = json(source)?;
    let releases: Vec<String> = match ecosystem {
        RegistryEcosystem::Npm => metadata["versions"]
            .as_object()
            .ok_or("missing npm versions")?
            .iter()
            .filter(|(_, release)| release["dist"]["integrity"].is_string())
            .map(|(pin, _)| pin.clone())
            .collect(),
        RegistryEcosystem::Pypi => metadata["releases"]
            .as_object()
            .ok_or("missing PyPI releases")?
            .iter()
            .filter(|(_, files)| {
                files
                    .as_array()
                    .is_some_and(|files| files.iter().any(|file| file["yanked"] == false))
            })
            .map(|(pin, _)| pin.clone())
            .collect(),
        RegistryEcosystem::Composer => metadata["packages"][name]
            .as_array()
            .ok_or("missing Packagist releases")?
            .iter()
            .filter_map(|release| {
                release["version"]
                    .as_str()
                    .map(|pin| pin.trim_start_matches('v').to_owned())
            })
            .collect(),
    };
    releases
        .into_iter()
        .filter_map(|pin| Some((version(&pin)?, pin)))
        .filter(|(numeric, _)| line.contains(*numeric))
        .max_by_key(|(numeric, _)| *numeric)
        .map(|(_, pin)| pin)
        .ok_or("no stable SDK dependency release".into())
}

fn check_registry_sdk(
    root: &Path,
    scope: &Value,
    ecosystem: RegistryEcosystem,
    inputs: &mut Inputs<'_>,
) -> Result<bool> {
    let entry = registry_manifest(ecosystem, text(scope, "manifest")?)?;
    let pins = registry_pins(
        &std::fs::read_to_string(root.join(entry.manifest)).map_err(|e| e.to_string())?,
        ecosystem,
    )?;
    if ecosystem == RegistryEcosystem::Npm {
        let lock = std::fs::read_to_string(
            root.join(entry.manifest)
                .with_file_name("package-lock.json"),
        )
        .map_err(|e| e.to_string())?;
        npm_lock(&json(&lock)?, &pins)?;
    }
    let declared = scope["direct_dependencies"]
        .as_array()
        .ok_or("missing SDK dependency snapshot")?;
    if pins.len() != declared.len() {
        return Err(format!(
            "SDK dependency snapshot count mismatch: {}",
            entry.manifest
        ));
    }
    let mut drift = match entry.runtime_pin {
        Some(pin) => check_python_runtime(root, scope, pin, inputs)?,
        None => false,
    };
    for (name, pin) in pins {
        let record = declared
            .iter()
            .find(|item| item["name"] == name)
            .ok_or_else(|| format!("missing SDK dependency snapshot entry: {name}"))?;
        if text(record, "current")? != pin {
            return Err(format!("SDK dependency snapshot mismatch: {name}"));
        }
        let url = match ecosystem {
            RegistryEcosystem::Npm => format!("https://registry.npmjs.org/{name}"),
            RegistryEcosystem::Pypi => format!("https://pypi.org/pypi/{name}/json"),
            RegistryEcosystem::Composer => format!("https://repo.packagist.org/p2/{name}.json"),
        };
        let latest = latest_registry_dependency(&fetch(&url, &[])?, ecosystem, &name, entry.line)?;
        let label = match entry.line {
            ReleaseLine::Newest => format!("{ecosystem}:{name} ({})", entry.manifest),
            ReleaseLine::Major(major) => {
                format!("{ecosystem}:{name} ({}, major {major})", entry.manifest)
            }
        };
        drift |= inputs.compare(&label, &pin, &latest);
    }
    Ok(drift)
}

fn npm_lock(lock: &Value, pins: &BTreeMap<String, String>) -> Result<()> {
    let locked: BTreeMap<String, String> =
        serde_json::from_value(lock["packages"][""]["dependencies"].clone())
            .map_err(|e| e.to_string())?;
    if &locked != pins {
        return Err("npm root lock differs from exact manifest pins".into());
    }
    for (name, pin) in pins {
        let package = &lock["packages"][format!("node_modules/{name}")];
        if package["version"] != *pin || package["integrity"].as_str().is_none_or(str::is_empty) {
            return Err(format!("npm locked dependency mismatch: {name}"));
        }
    }
    Ok(())
}

/// Reads `name=value` assignments from a shell script, so the script stays the single place
/// that holds an OS package pin.
fn script_assignment<'a>(script: &'a str, name: &str) -> Option<&'a str> {
    script
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
}

/// Drops a `#` comment: a `#` at the start of the line or after whitespace (tab included). A `#`
/// inside a word, as in `$#`, is kept.
fn strip_comment(line: &str) -> &str {
    let mut previous_is_space = true;
    for (index, c) in line.char_indices() {
        if c == '#' && previous_is_space {
            return &line[..index];
        }
        previous_is_space = c.is_whitespace();
    }
    line
}

/// Logical command lines: backslash continuations are joined and comments removed, so a mention in
/// a comment cannot satisfy or defeat a check and a split command cannot hide from it.
fn code_lines(source: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = String::new();
    for raw in source.lines() {
        let code = strip_comment(raw);
        if let Some(head) = code.trim_end().strip_suffix('\\') {
            pending.push_str(head);
            pending.push(' ');
        } else {
            pending.push_str(code);
            lines.push(std::mem::take(&mut pending));
        }
    }
    if !pending.is_empty() {
        lines.push(pending);
    }
    lines
}

/// Whether a line runs an apt front end's `install` subcommand, whatever options sit between the
/// two words. Commands are separated at `&&`, `||`, `;`, `|` and `&`, so `install` belonging to
/// another command (`make install`) does not count. The command name may be a path. Quoting is
/// not parsed, so a quoted mention can also match, which only makes the check stricter.
fn installs_packages(line: &str) -> bool {
    strip_comment(line)
        .split(['&', '|', ';', '\n'])
        .any(|command| {
            let mut words = command.split_whitespace().map(|word| {
                let word = word.trim_matches(|c: char| {
                    matches!(c, '\'' | '"' | '(' | ')' | '$' | '{' | '}' | '`')
                });
                word.rsplit('/').next().unwrap_or(word)
            });
            words.any(|word| matches!(word, "apt-get" | "apt" | "aptitude"))
                && words.any(|word| word == "install")
        })
}

/// Offline part of the apt pin check: the install script must carry the same snapshot and version
/// the snapshot file records, every caller must run the script by its in-container path, and no
/// caller may still install the package itself, which would bypass the pin.
fn verify_apt_pin(package: &Value, script: &str, callers: &[(&str, &str)]) -> Result<()> {
    let name = text(package, "name")?;
    let script_path = text(package, "script")?;
    for (key, field) in [
        ("snapshot", "snapshot"),
        (&format!("{name}_version"), "version"),
    ] {
        if script_assignment(script, key) != Some(text(package, field)?) {
            return Err(format!("apt pin mismatch: {name} {key} in {script_path}"));
        }
    }
    let invocation = format!("/app/{script_path}");
    for (caller, source) in callers {
        if !code_lines(source)
            .iter()
            .any(|line| line.contains(&invocation))
        {
            return Err(format!("apt install script not used: {caller}"));
        }
        if code_lines(source)
            .iter()
            .any(|line| installs_packages(line))
        {
            return Err(format!("unpinned apt install in {caller}"));
        }
    }
    Ok(())
}

/// OS packages installed into pinned images must pin both the snapshot archive and the version in
/// their install script, and the snapshot must record the same values. Returns whether the live
/// Debian suite now carries a different version. The release scope compares only packages that
/// build a release artifact, but still verifies every recorded pin offline.
fn check_apt_packages(
    root: &Path,
    status: &Value,
    scope: Scope,
    inputs: &mut Inputs<'_>,
) -> Result<bool> {
    let mut drift = false;
    for package in status["docker"]["apt_packages"]
        .as_array()
        .ok_or("missing apt_packages")?
    {
        let name = text(package, "name")?;
        let script_path = text(package, "script")?;
        let script = std::fs::read_to_string(root.join(script_path)).map_err(|e| e.to_string())?;
        let mut sources = Vec::new();
        for caller in package["callers"].as_array().ok_or("missing apt callers")? {
            let caller = caller.as_str().ok_or("invalid apt caller")?;
            let source = std::fs::read_to_string(root.join(caller)).map_err(|e| e.to_string())?;
            sources.push((caller, source));
        }
        let callers: Vec<(&str, &str)> = sources.iter().map(|(c, s)| (*c, s.as_str())).collect();
        verify_apt_pin(package, &script, &callers)?;
        if !release_input(package)? && scope == Scope::Release {
            println!("debian {name}: SKIPPED development-only input");
            continue;
        }
        let suite = text(package, "suite")?;
        let versions = json(&fetch(
            &format!("https://sources.debian.org/api/src/{name}/"),
            &[],
        )?)?;
        let latest = versions["versions"]
            .as_array()
            .ok_or("missing Debian source versions")?
            .iter()
            .find(|entry| {
                entry["suites"]
                    .as_array()
                    .is_some_and(|suites| suites.iter().any(|s| s == suite))
            })
            .and_then(|entry| entry["version"].as_str())
            .ok_or("package not found in Debian suite")?;
        drift |= inputs.compare(
            &format!("debian {suite} {name}"),
            text(package, "version")?,
            latest,
        );
    }
    Ok(drift)
}

/// Result of comparing a moving tag's index with the pinned platform manifests.
#[derive(Debug, Default, PartialEq)]
struct PlatformComparison {
    /// Declared platforms whose manifest differs from the pin.
    drifted: Vec<String>,
    /// Platforms outside the declared set that differ between the pinned tag and the moving tag.
    undeclared_differences: Vec<String>,
}

fn platform_key(entry: &Value) -> Option<String> {
    let os = entry["platform"]["os"].as_str()?;
    let arch = entry["platform"]["architecture"].as_str()?;
    // Attestation manifests are reported as unknown/unknown and never run.
    if os == "unknown" || arch == "unknown" {
        return None;
    }
    Some(match entry["platform"]["variant"].as_str() {
        Some(variant) => format!("{os}/{arch}/{variant}"),
        None => format!("{os}/{arch}"),
    })
}

/// Compares a moving tag against the platforms the project actually runs. Only the declared
/// `platforms` decide freshness, so a platform the project does not use cannot make a pin look
/// stale. A declared platform that the moving tag lacks is an error, not a match.
fn compare_platforms(
    declared: &serde_json::Map<String, Value>,
    pinned_index: &Value,
    moving_index: &Value,
) -> Result<PlatformComparison> {
    if declared.is_empty() {
        return Err("no declared platforms to compare".into());
    }
    let manifests = |index: &Value| -> Result<Vec<Value>> {
        Ok(index["manifests"]
            .as_array()
            .ok_or("missing image index")?
            .clone())
    };
    let moving = manifests(moving_index)?;
    let mut result = PlatformComparison::default();
    for (platform, pinned) in declared {
        let (os, arch) = platform.split_once('/').ok_or("invalid platform")?;
        let found = moving
            .iter()
            .find(|m| m["platform"]["os"] == os && m["platform"]["architecture"] == arch)
            .ok_or_else(|| format!("declared platform {platform} is absent from the moving tag"))?;
        if found["digest"] != *pinned {
            result.drifted.push(platform.clone());
        }
    }
    let by_key = |entries: &[Value]| -> BTreeMap<String, Value> {
        entries
            .iter()
            .filter_map(|m| Some((platform_key(m)?, m["digest"].clone())))
            .collect()
    };
    let pinned_by_key = by_key(&manifests(pinned_index)?);
    let moving_by_key = by_key(&moving);
    let is_declared = |key: &str| {
        declared
            .keys()
            .any(|d| key == d || key.starts_with(&format!("{d}/")))
    };
    let keys: BTreeSet<&String> = pinned_by_key.keys().chain(moving_by_key.keys()).collect();
    for key in keys {
        if !is_declared(key) && pinned_by_key.get(key) != moving_by_key.get(key) {
            result.undeclared_differences.push(key.clone());
        }
    }
    Ok(result)
}

/// The version tag must match the pinned index exactly. A moving tag such as `latest` is judged
/// only on the declared platforms, because its index may carry extra platforms the project does
/// not use. Returns whether any drift was found.
fn check_image_tags(
    image: &Value,
    manifest_source: &str,
    headers: &[String],
    inputs: &mut Inputs<'_>,
) -> Result<bool> {
    let repository = text(image, "repository")?;
    let digest = text(image, "digest")?;
    let tag = text(image, "tag")?;
    let latest_tag = text(image, "latest_tag")?;
    let (actual, pinned_index) = fetch_manifest(&format!("{manifest_source}{tag}"), headers)?;
    let mut drift = inputs.compare(&format!("docker {repository}:{tag}"), digest, &actual);
    if actual == digest {
        for (platform, pinned) in image["platforms"]
            .as_object()
            .ok_or("missing platform pins")?
        {
            let (os, arch) = platform.split_once('/').ok_or("invalid platform")?;
            let found = pinned_index["manifests"]
                .as_array()
                .ok_or("missing image index")?
                .iter()
                .find(|m| m["platform"]["os"] == os && m["platform"]["architecture"] == arch)
                .ok_or("missing platform manifest")?;
            if found["digest"] != *pinned {
                return Err(format!(
                    "platform digest mismatch: {} {platform}",
                    text(image, "reference")?
                ));
            }
        }
    }
    if latest_tag == tag {
        return Ok(drift);
    }
    let (latest_digest, latest_index) =
        fetch_manifest(&format!("{manifest_source}{latest_tag}"), headers)?;
    let label = format!("docker {repository}:{latest_tag}");
    if latest_digest == digest {
        return Ok(drift | inputs.compare(&label, digest, &latest_digest));
    }
    let declared = image["platforms"]
        .as_object()
        .ok_or("missing platform pins")?;
    let outcome = compare_platforms(declared, &pinned_index, &latest_index)?;
    if outcome.drifted.is_empty() {
        let declared: Vec<&str> = declared.keys().map(String::as_str).collect();
        drift |= inputs.latest_on(&label, &declared.join(", "));
        if !outcome.undeclared_differences.is_empty() {
            println!(
                "INFO: {latest_tag} differs only on {}",
                outcome.undeclared_differences.join(", ")
            );
        }
    } else {
        drift |= inputs.update_on(&label, &outcome.drifted.join(", "), digest, &latest_digest);
    }
    Ok(drift)
}

fn json(source: &str) -> Result<Value> {
    serde_json::from_str(source).map_err(|e| e.to_string())
}
fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("missing string: {key}"))
}

fn registry_manifest_source(
    image: &Value,
    mut get: impl FnMut(&str) -> Result<String>,
) -> Result<(String, Vec<String>)> {
    let repository = text(image, "repository")?;
    let registry = if image.get("registry").is_some() {
        text(image, "registry")?
    } else {
        "docker.io"
    };
    let mut headers = vec!["Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json".into()];
    let host = match registry {
        "docker.io" => {
            let token = json(&get(&format!(
                "https://auth.docker.io/token?service=registry.docker.io&scope=repository:{repository}:pull"
            ))?)?;
            headers.push(format!("Authorization: Bearer {}", text(&token, "token")?));
            "registry-1.docker.io"
        }
        "gcr.io" => "gcr.io",
        _ => return Err(format!("unsupported image registry: {registry}")),
    };
    Ok((
        format!("https://{host}/v2/{repository}/manifests/"),
        headers,
    ))
}

/// The last header block of a registry response and the body after it. A proxy's answer to
/// `CONNECT` comes first when one is configured.
fn registry_headers(response: &str) -> Result<(&str, &str)> {
    let mut body = response;
    let mut headers = "";
    while body.starts_with("HTTP/") {
        (headers, body) = body
            .split_once("\r\n\r\n")
            .ok_or("invalid registry headers")?;
    }
    Ok((headers, body))
}

fn registry_response(response: &str) -> Result<(String, Value)> {
    let (headers, response) = registry_headers(response)?;
    let digest = headers
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("docker-content-digest")
                .then(|| value.trim().to_owned())
        })
        .ok_or("registry did not return a content digest")?;
    if !is_digest(&digest) {
        return Err("invalid Docker digest".into());
    }
    Ok((digest, json(response)?))
}

fn is_digest(digest: &str) -> bool {
    digest
        .strip_prefix("sha256:")
        .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn direct_crate_resolutions(metadata: &Value) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let packages = metadata["packages"]
        .as_array()
        .ok_or("metadata packages missing")?;
    let members = metadata["workspace_members"]
        .as_array()
        .ok_or("metadata members missing")?;
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("metadata resolve nodes missing")?;
    let mut direct: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for node in nodes.iter().filter(|node| members.contains(&node["id"])) {
        for dependency in node["deps"]
            .as_array()
            .ok_or("metadata resolved dependencies missing")?
        {
            let package = packages
                .iter()
                .find(|package| package["id"] == dependency["pkg"])
                .ok_or("resolved dependency package missing")?;
            if package["source"] == "registry+https://github.com/rust-lang/crates.io-index" {
                direct
                    .entry(text(package, "name")?.to_owned())
                    .or_default()
                    .insert(text(package, "version")?.to_owned());
            }
        }
    }
    Ok(direct)
}

/// Which inputs a freshness check compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every tracked input, as the weekly check and `just check-dependencies` compare them.
    All,
    /// Only inputs that build or ship release artifacts. SDK suites and test-only images ship
    /// nothing, so their drift stays visible in the weekly check without blocking a release.
    Release,
}

/// Parses the arguments after `dependencies check`.
pub fn scope(args: &[String]) -> Option<Scope> {
    match args {
        [] => Some(Scope::All),
        [flag, value] if flag == "--scope" => match value.as_str() {
            "all" => Some(Scope::All),
            "release" => Some(Scope::Release),
            _ => None,
        },
        _ => None,
    }
}

/// Every Docker image and apt package must say whether it builds or ships a release artifact, so
/// a new input cannot fall out of the release gate by omission.
fn release_input(input: &Value) -> Result<bool> {
    input["release_input"].as_bool().ok_or_else(|| {
        let id = input.get("reference").unwrap_or(&input["name"]);
        format!("missing release_input: {id}")
    })
}

/// Offline: the ledger `platforms` of every release-input image must equal the architectures the
/// release workflows and scripts ship.
pub fn check_release_platforms(root: &Path) -> Result<()> {
    let status = crate::read_json(&root.join(LEDGER))?;
    platforms::check(root, &status)
}

/// The `version` of `[pkg.rust]` in a Rust release channel manifest, such as
/// `1.100.0` from `version = "1.100.0 (abcdef 2026-10-30)"`.
fn stable_rust_version(channel: &str) -> Result<String> {
    let rust = channel
        .split_once("[pkg.rust]\n")
        .ok_or("missing stable Rust metadata")?
        .1;
    let rust = rust.split_once("\n[").map_or(rust, |(table, _)| table);
    let latest = scalar(rust, "version")?
        .split_whitespace()
        .next()
        .ok_or("empty stable Rust version")?
        .to_owned();
    if version(&latest).is_none() {
        return Err("invalid stable Rust version".into());
    }
    Ok(latest)
}

/// Fails when any tracked input has a newer release than its pin, unless the full scope runs and
/// a recorded exception still defers that update; fails as well when an exception has lapsed.
pub fn check(root: &Path, scope: Scope) -> Result<Verdict> {
    println!("scope={scope:?}");
    check_release_platforms(root)?;
    let checked_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    println!("checked_at_unix_seconds={checked_at}");
    let status = crate::read_json(&root.join(LEDGER))?;
    let exceptions =
        Exceptions::parse(root, &status["exceptions"]).map_err(|error| with_causes(&error))?;
    let deferrals = match scope {
        Scope::All => Deferrals::Honored {
            today: Date::from_unix_seconds(checked_at),
        },
        Scope::Release => Deferrals::Refused,
    };
    let mut report = Report::new(exceptions, deferrals);
    let mut drift = check_rust_toolchain(root, &status, &mut report)?;
    drift |= check_github_actions(root, &status, &mut report.inputs_of(LEDGER))?;
    drift |= check_docker_images(root, &status, scope, &mut report.inputs_of(LEDGER))?;
    drift |= check_apt_packages(root, &status, scope, &mut report.inputs_of(LEDGER))?;
    match scope {
        Scope::Release => println!("SDK ecosystems: SKIPPED development-only inputs"),
        Scope::All => drift |= check_sdk_ecosystems(root, &status, &mut report)?,
    }
    let summary = report.finish();
    for line in &summary.lines {
        println!("{line}");
    }
    Ok(Verdict::fail_if(drift || summary.fails))
}

/// An error followed by each of its causes, for the one `CHECK_FAILED` line.
fn with_causes(error: &(dyn std::error::Error + 'static)) -> String {
    std::iter::successors(Some(error), |error| error.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

/// The pinned toolchain and every direct crate of the workspace against their newest releases.
/// A newer toolchain is followed by whether the build image for it is published yet.
fn check_rust_toolchain(root: &Path, status: &Value, report: &mut Report) -> Result<bool> {
    let pin = scalar(
        &std::fs::read_to_string(root.join(RUST_TOOLCHAIN)).map_err(|e| e.to_string())?,
        "channel",
    )?;
    let image = rust_image::input(status)?;
    let pinned_tag = text(image, "tag")?;
    // Checked before any network access, so a build image behind the toolchain pin fails even
    // when no newer compiler is out.
    rust_image::tag_for(pinned_tag, &pin, &pin)?;
    let latest = stable_rust_version(&fetch(
        "https://static.rust-lang.org/dist/channel-rust-stable.toml",
        &[],
    )?)?;
    let mut drift = report
        .inputs_of(RUST_TOOLCHAIN)
        .compare("rust", &pin, &latest);
    if latest != pin {
        let tag = rust_image::tag_for(pinned_tag, &pin, &latest)?;
        rust_image::print_availability(image, &tag, &latest)?;
    }
    let output = Command::new("cargo")
        .args(["metadata", "--format-version=1", "--locked", "--offline"])
        .env("RUSTUP_TOOLCHAIN", &pin)
        .current_dir(root)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let metadata: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let mut crates = report.inputs_of(WORKSPACE);
    for (name, versions) in direct_crate_resolutions(&metadata)? {
        let mut resolved = versions.iter();
        let (Some(version), None) = (resolved.next(), resolved.next()) else {
            return Err(format!("ambiguous direct resolution: {name}: {versions:?}"));
        };
        let latest = latest_crate(&fetch(
            &format!("https://index.crates.io/{}", index_path(&name)),
            &[],
        )?)?;
        drift |= crates.compare(&name, version, &latest);
    }
    Ok(drift)
}

/// Each pinned action against the commit of its latest release, after every workflow that
/// uses it is checked to pin that same commit.
fn check_github_actions(root: &Path, status: &Value, inputs: &mut Inputs<'_>) -> Result<bool> {
    let mut drift = false;
    for action in status["github_actions"]
        .as_array()
        .ok_or("missing github_actions")?
    {
        let repo = text(action, "repository")?;
        let release = json(&fetch_github_api(&format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))?)?;
        let tag = text(&release, "tag_name")?;
        let reference = json(&fetch_github_api(&format!(
            "https://api.github.com/repos/{repo}/git/ref/tags/{tag}"
        ))?)?;
        let mut object = reference["object"].clone();
        if object["type"] == "tag" {
            object = json(&fetch_github_api(text(&object, "url")?)?)?["object"].clone();
        }
        let sha = text(&object, "sha")?;
        if object["type"] != "commit"
            || sha.len() != 40
            || !sha.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid action commit".into());
        }
        let pinned = text(action, "sha")?;
        for entry in std::fs::read_dir(root.join(".github/workflows")).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|s| s == "yaml" || s == "yml") {
                let workflow = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                for line in workflow.lines() {
                    if let Some(actual) = line.split(&format!("uses: {repo}@")).nth(1)
                        && actual.split_whitespace().next() != Some(pinned)
                    {
                        return Err(format!("action pin mismatch: {}", path.display()));
                    }
                }
            }
        }
        drift |= inputs.compare(repo, pinned, sha);
    }
    Ok(drift)
}

/// Whether the sources pin `reference` to `digest` and to nothing else. A second copy of a pin,
/// such as the frontend that both Dockerfiles name, must not stay behind when the first moves.
fn pinned_everywhere(sources: &str, reference: &str, digest: &str) -> bool {
    let prefix = format!("{reference}@");
    let pins: Vec<&str> = sources
        .match_indices(&prefix)
        .map(|(at, _)| sources.get(at + prefix.len()..).unwrap_or_default())
        .collect();
    !pins.is_empty() && pins.iter().all(|pin| pin.starts_with(digest))
}

/// The Dockerfiles, scripts and workflows that run pinned images. Every one must be read, or its
/// pin could drift unnoticed.
fn container_sources(root: &Path) -> Result<String> {
    let mut sources = String::new();
    for script in [
        "Dockerfile",
        "scripts/smoke-containers.sh",
        "scripts/strict-recipe-browser.sh",
        "sdk-scorecard/cpp/Dockerfile",
        "sdk-scorecard/run.sh",
        "sdk-tests/php/run.sh",
    ] {
        sources.push_str(&std::fs::read_to_string(root.join(script)).map_err(|e| e.to_string())?);
        sources.push('\n');
    }
    for entry in std::fs::read_dir(root.join(".github/workflows")).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_some_and(|s| s == "yaml" || s == "yml") {
            sources.push_str(&std::fs::read_to_string(path).map_err(|e| e.to_string())?);
        }
    }
    Ok(sources)
}

/// Each pinned image digest against its registry, after the scripts and workflows that run
/// it are checked to carry the same pin.
fn check_docker_images(
    root: &Path,
    status: &Value,
    scope: Scope,
    inputs: &mut Inputs<'_>,
) -> Result<bool> {
    let container_sources = container_sources(root)?;
    let mut drift = false;
    for image in status["docker"]["digests"]
        .as_array()
        .ok_or("missing Docker inputs")?
    {
        let reference = text(image, "reference")?;
        let digest = text(image, "digest")?;
        if !pinned_everywhere(&container_sources, reference, digest) {
            return Err(format!("container pin mismatch: {reference}"));
        }
        if !release_input(image)? && scope == Scope::Release {
            println!("docker {reference}: SKIPPED development-only input");
            continue;
        }
        if image.get("stable_codename").is_some() {
            let expected = text(image, "stable_codename")?;
            let release = fetch("https://deb.debian.org/debian/dists/stable/Release", &[])?;
            let codename = release
                .lines()
                .find_map(|line| line.strip_prefix("Codename: "))
                .ok_or("missing Debian stable codename")?;
            drift |= inputs.compare("Debian stable codename", expected, codename);
        }
        let (manifest_source, headers) = registry_manifest_source(image, |url| fetch(url, &[]))?;
        drift |= check_image_tags(image, &manifest_source, &headers, inputs)?;
    }
    Ok(drift)
}

/// Every declared SDK manifest against its registry, after the declarations are checked to
/// cover each manifest the repository keeps exactly once.
fn check_sdk_ecosystems(root: &Path, status: &Value, report: &mut Report) -> Result<bool> {
    let scopes = status["sdk_ecosystems"]
        .as_array()
        .ok_or("missing sdk_ecosystems")?;
    let mut ecosystems = BTreeSet::new();
    let mut manifests = BTreeSet::new();
    let mut drift = false;
    for scope in scopes {
        let declared = text(scope, "ecosystem")?;
        let manifest = text(scope, "manifest")?;
        if !manifests.insert(manifest) {
            return Err("duplicate SDK manifest".into());
        }
        let ecosystem: Ecosystem = declared
            .parse()
            .map_err(|UnknownName| format!("unsupported SDK ecosystem: {declared}"))?;
        ecosystems.insert(ecosystem);
        let inputs = &mut report.inputs_of(manifest);
        drift |= match ecosystem {
            Ecosystem::Go => check_go(root, scope, inputs)?,
            Ecosystem::Ruby => check_ruby(root, scope, inputs)?,
            Ecosystem::Registry(registry) => check_registry_sdk(root, scope, registry, inputs)?,
            Ecosystem::Client(client) => clients::check(root, scope, client, inputs)?,
        };
    }
    if !ecosystems.contains(&Ecosystem::Go) || !ecosystems.contains(&Ecosystem::Ruby) {
        return Err("expected the declared Go and Ruby SDK ecosystems".into());
    }
    missing_registry_manifests(&manifests)?;
    let client_manifests = clients::MANIFESTS.iter().map(|(_, manifest)| *manifest);
    for manifest in [
        "go/go.mod",
        "go/sourceexport/go.mod",
        "sdk-scorecard/go/go.mod",
    ]
    .into_iter()
    .chain(RUBY_MANIFESTS.iter().copied())
    .chain(client_manifests)
    {
        if !manifests.contains(manifest) {
            return Err(format!("undeclared SDK manifest: {manifest}"));
        }
    }
    Ok(drift)
}

/// A new registry manifest must also get a dependency snapshot, so the freshness
/// check cannot skip it silently.
fn missing_registry_manifests(declared: &BTreeSet<&str>) -> Result<()> {
    let missing: Vec<_> = REGISTRY_MANIFESTS
        .iter()
        .map(|entry| entry.manifest)
        .filter(|manifest| !declared.contains(manifest))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("undeclared SDK manifests: {}", missing.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_published_go_module_declares_the_oldest_supported_series() {
        let stable = [(1, 27, 4), (1, 26, 8)];
        assert_eq!(
            go_language_baseline("go/go.mod", stable.into_iter()).as_deref(),
            Some("1.26.0")
        );
        for manifest in [
            "sdk-tests/go/go.mod",
            "sdk-scorecard/go/go.mod",
            "go/sourceexport/go.mod",
        ] {
            assert_eq!(
                go_language_baseline(manifest, stable.into_iter()).as_deref(),
                Some("1.27.0"),
                "{manifest}"
            );
        }
        assert_eq!(go_language_baseline("go/go.mod", std::iter::empty()), None);
    }

    #[test]
    fn registry_pins_come_from_actual_manifests() {
        let python = registry_pins(
            "dependencies = [\"google-cloud-storage==3.17.1\", \"cryptography==50.0.2\"]",
            RegistryEcosystem::Pypi,
        )
        .unwrap();
        assert_eq!(python["google-cloud-storage"], "3.17.1");
        assert_eq!(python.len(), 2);
        // An extra keeps the distribution's own release; the registry knows only the bare name.
        let extras = registry_pins(
            "dependencies = [\"google-cloud-storage[grpc]==3.17.1\", \"x[a,b-c]==1.0.0\"]",
            RegistryEcosystem::Pypi,
        )
        .unwrap();
        assert_eq!(extras["google-cloud-storage"], "3.17.1");
        assert_eq!(extras["x"], "1.0.0");
        for malformed in [
            "x[grpc==1.0.0",
            "x[]==1.0.0",
            "x[a,]==1.0.0",
            "x[a b]==1.0.0",
        ] {
            let manifest = format!("dependencies = [\"{malformed}\"]");
            assert!(
                registry_pins(&manifest, RegistryEcosystem::Pypi).is_err(),
                "{malformed}"
            );
        }
        assert!(
            registry_pins(
                "dependencies = [\"x[grpc]==1.0.0\", \"x==1.0.0\"]",
                RegistryEcosystem::Pypi
            )
            .is_err()
        );
        assert!(registry_pins("dependencies = [\"x>=1.0.0\"]", RegistryEcosystem::Pypi).is_err());
        assert!(
            registry_pins(
                "dependencies = [\"x==1.0.0\", \"x==1.0.0\"]",
                RegistryEcosystem::Pypi
            )
            .is_err()
        );
        assert!(
            registry_pins(r#"{"dependencies":{"x":"^1.0.0"}}"#, RegistryEcosystem::Npm).is_err()
        );
        let node = registry_pins(
            r#"{"engines":{"node":">=24"},"dependencies":{"@google-cloud/storage":"8.4.0","google-auth-library":"11.3.2"}}"#,
            RegistryEcosystem::Npm,
        )
        .unwrap();
        assert_eq!(node["google-auth-library"], "11.3.2");
        assert_eq!(node.len(), 2);
        assert_eq!(
            registry_pins(
                r#"{"require":{"php":"^8.5","google/cloud-storage":"2.6.1"}}"#,
                RegistryEcosystem::Composer
            )
            .unwrap()
            .len(),
            1
        );
    }

    #[test]
    fn registry_manifests_cover_the_scorecard_and_official_suites_only() {
        for (ecosystem, manifest) in [
            (RegistryEcosystem::Npm, "sdk-scorecard/node/package.json"),
            (RegistryEcosystem::Npm, "sdk-tests/node/package.json"),
            (
                RegistryEcosystem::Npm,
                "sdk-tests/node/storage-8/package.json",
            ),
            (
                RegistryEcosystem::Pypi,
                "sdk-scorecard/python/pyproject.toml",
            ),
            (RegistryEcosystem::Pypi, "sdk-tests/python/pyproject.toml"),
            (
                RegistryEcosystem::Composer,
                "sdk-scorecard/php/composer.json",
            ),
            (RegistryEcosystem::Composer, "sdk-tests/php/composer.json"),
        ] {
            assert!(registry_manifest(ecosystem, manifest).is_ok(), "{manifest}");
        }
        assert_eq!(
            registry_manifest(RegistryEcosystem::Pypi, "sdk-tests/python/pyproject.toml")
                .unwrap()
                .runtime_pin,
            Some("sdk-tests/python/.python-version")
        );
        assert_eq!(
            registry_manifest(
                RegistryEcosystem::Npm,
                "sdk-tests/node/storage-8/package.json"
            )
            .unwrap()
            .line,
            ReleaseLine::Major(8)
        );
        for (ecosystem, manifest) in [
            (RegistryEcosystem::Npm, "sdk-tests/python/pyproject.toml"),
            (RegistryEcosystem::Composer, "../composer.json"),
            (RegistryEcosystem::Pypi, "sdk-tests/other/pyproject.toml"),
        ] {
            assert!(
                registry_manifest(ecosystem, manifest).is_err(),
                "{manifest}"
            );
        }
        let all: BTreeSet<_> = REGISTRY_MANIFESTS.iter().map(|e| e.manifest).collect();
        assert!(missing_registry_manifests(&all).is_ok());
        let mut without_php = all.clone();
        without_php.remove("sdk-tests/php/composer.json");
        assert!(
            missing_registry_manifests(&without_php)
                .unwrap_err()
                .contains("sdk-tests/php/composer.json")
        );
    }

    #[test]
    fn sdk_ecosystems_parse_once_and_print_as_declared() {
        for (text, ecosystem) in [
            ("go", Ecosystem::Go),
            ("ruby", Ecosystem::Ruby),
            ("npm", Ecosystem::Registry(RegistryEcosystem::Npm)),
            ("pypi", Ecosystem::Registry(RegistryEcosystem::Pypi)),
            ("composer", Ecosystem::Registry(RegistryEcosystem::Composer)),
            ("cargo", Ecosystem::Client(ClientEcosystem::Cargo)),
            ("maven", Ecosystem::Client(ClientEcosystem::Maven)),
            ("nuget", Ecosystem::Client(ClientEcosystem::Nuget)),
            (
                "source-archive",
                Ecosystem::Client(ClientEcosystem::SourceArchive),
            ),
        ] {
            assert_eq!(text.parse::<Ecosystem>(), Ok(ecosystem));
            assert_eq!(ecosystem.to_string(), text);
        }
        for unknown in ["gradle", "", "Go", " npm"] {
            assert_eq!(
                unknown.parse::<Ecosystem>(),
                Err(UnknownName),
                "{unknown:?}"
            );
        }
    }

    #[test]
    fn python_release_selection_excludes_prereleases_and_other_products() {
        let releases = r#"[
            {"name":"Python 3.14.10","is_published":true,"pre_release":false},
            {"name":"Python 3.15.2","is_published":true,"pre_release":false},
            {"name":"Python 3.16.0a1","is_published":true,"pre_release":true},
            {"name":"Python 3.15.3","is_published":false,"pre_release":false},
            {"name":"Python install manager 26.4","is_published":true,"pre_release":false}
        ]"#;
        assert_eq!(latest_python(releases).unwrap(), "3.15.2");
        for invalid in [
            "{}",
            "[]",
            "bad",
            r#"[{"name":"Python 3.16.0","is_published":true,"pre_release":true}]"#,
        ] {
            assert!(latest_python(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn registry_release_selection_excludes_prereleases_and_unavailable_files() {
        assert_eq!(latest_registry_dependency(r#"{"versions":{"8.4.0":{"dist":{"integrity":"sha512-test"}},"9.0.0-rc.1":{"dist":{"integrity":"sha512-test"}},"9.0.0":{}}}"#, RegistryEcosystem::Npm, "storage", ReleaseLine::Newest).unwrap(), "8.4.0");
        assert_eq!(latest_registry_dependency(r#"{"releases":{"3.17.1":[{"yanked":false}],"4.0.0":[{"yanked":true}],"4.0.1":[],"4.1.0rc1":[{"yanked":false}]}}"#, RegistryEcosystem::Pypi, "storage", ReleaseLine::Newest).unwrap(), "3.17.1");
        assert_eq!(latest_registry_dependency(r#"{"packages":{"google/cloud-storage":[{"version":"v3.0.0-RC1"},{"version":"v2.6.1"},{"version":"v2.5.0"}]}}"#, RegistryEcosystem::Composer, "google/cloud-storage", ReleaseLine::Newest).unwrap(), "2.6.1");
        assert!(
            latest_registry_dependency(
                "{}",
                RegistryEcosystem::Pypi,
                "storage",
                ReleaseLine::Newest
            )
            .is_err()
        );
        // A major line keeps a previous-major manifest current while a newer major exists.
        let npm = r#"{"versions":{"8.3.0":{"dist":{"integrity":"sha512-test"}},"8.4.0":{"dist":{"integrity":"sha512-test"}},"9.0.0":{"dist":{"integrity":"sha512-test"}}}}"#;
        assert_eq!(
            latest_registry_dependency(npm, RegistryEcosystem::Npm, "storage", ReleaseLine::Newest)
                .unwrap(),
            "9.0.0"
        );
        assert_eq!(
            latest_registry_dependency(
                npm,
                RegistryEcosystem::Npm,
                "storage",
                ReleaseLine::Major(8)
            )
            .unwrap(),
            "8.4.0"
        );
        assert!(
            latest_registry_dependency(
                npm,
                RegistryEcosystem::Npm,
                "storage",
                ReleaseLine::Major(7)
            )
            .is_err()
        );
    }

    #[test]
    fn direct_resolution_excludes_older_transitive_packages_with_the_same_name() {
        let metadata = serde_json::json!({
            "workspace_members": ["app"],
            "packages": [
                {"id":"app", "source":null},
                {"id":"direct", "name":"getrandom", "version":"0.4.3", "source":"registry+https://github.com/rust-lang/crates.io-index"},
                {"id":"transitive", "name":"getrandom", "version":"0.2.17", "source":"registry+https://github.com/rust-lang/crates.io-index"}
            ],
            "resolve": {"nodes":[
                {"id":"app", "deps":[{"pkg":"direct", "dep_kinds":[{"kind":null},{"kind":"dev"}]}]},
                {"id":"direct", "deps":[{"pkg":"transitive"}]}
            ]}
        });
        assert_eq!(
            direct_crate_resolutions(&metadata).unwrap()["getrandom"],
            BTreeSet::from(["0.4.3".to_owned()])
        );
        let mut invalid = metadata;
        invalid["resolve"]["nodes"][0]["deps"][0]["pkg"] = "missing".into();
        assert!(direct_crate_resolutions(&invalid).is_err());
    }

    #[test]
    fn ruby_lock_pins_include_all_native_platform_variants() {
        let lock = "    sqlite3 (2.10.2-arm64-darwin)\n    sqlite3 (2.10.2-x86_64-linux-gnu)\n";
        assert!(ruby_lock_pin(lock, "sqlite3", "2.10.2"));
        assert!(!ruby_lock_pin(lock, "sqlite3", "2.10.1"));
        assert!(!ruby_lock_pin(lock, "other", "2.10.2"));
        assert!(!ruby_lock_pin(
            &format!("{lock}    sqlite3 (2.10.1)\n"),
            "sqlite3",
            "2.10.2"
        ));
        assert!(ruby_lock_pin("    sqlite3 (2.10.2)\n", "sqlite3", "2.10.2"));
    }

    #[test]
    fn ruby_scopes_include_active_storage_without_arbitrary_paths() {
        let root = Path::new("checkout");
        assert_eq!(
            ruby_directory(root, "sdk-tests/ruby/active_storage/Gemfile").unwrap(),
            root.join("sdk-tests/ruby/active_storage")
        );
        // The scorecard probe keeps its own lockfile, so it is checked even where pins agree.
        assert_eq!(
            ruby_directory(root, "sdk-scorecard/ruby/Gemfile").unwrap(),
            root.join("sdk-scorecard/ruby")
        );
        assert!(ruby_directory(root, "../Gemfile").is_err());
        assert!(ruby_directory(root, "sdk-tests/ruby/other/Gemfile").is_err());
    }

    #[test]
    fn ruby_manifest_requires_exact_registry_pins() {
        let source = "source \"https://rubygems.org\"\nruby file: \".ruby-version\"\ngem \"google-cloud-storage\", \"= 1.62.1\"\n";
        let direct = ruby_manifest(source).unwrap();
        assert_eq!(direct["google-cloud-storage"], "1.62.1");
        for invalid in [
            source.replace("= 1.62.1", "~> 1.62"),
            source.replace("1.62.1", "2.0.0.rc1"),
            source.replace("https://rubygems.org", "https://other.invalid"),
            format!("{source}gem \"google-cloud-storage\", \"= 1.62.1\"\n"),
            format!("{source}eval_gemfile \"other\"\n"),
        ] {
            assert!(ruby_manifest(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn ruby_and_gem_latest_versions_include_new_majors() {
        assert_eq!(
            latest_ruby("The current stable version is 4.0.9.\n").unwrap(),
            "4.0.9"
        );
        for invalid in [
            "",
            "The current stable version is 4.1.0-preview1.",
            "The current stable version is 4.0.9.\nThe current stable version is 4.1.0.",
        ] {
            assert!(latest_ruby(invalid).is_err());
        }
        let versions = r#"[
            {"number":"1.62.1","prerelease":false},
            {"number":"2.0.0.1","prerelease":false},
            {"number":"3.0.0.pre1","prerelease":true},
            {"number":"2.1.0","prerelease":false,"yanked":true}
        ]"#;
        assert_eq!(latest_gem(versions).unwrap(), "2.0.0.1");
        for invalid in [
            "{}",
            "[]",
            "bad",
            r#"[{"number":"2.0.0","prerelease":true}]"#,
        ] {
            assert!(latest_gem(invalid).is_err());
        }
    }

    #[test]
    fn go_pseudo_versions_pin_untagged_modules_until_a_stable_release() {
        for (pin, stamp) in [
            ("v0.0.0-20260715232425-e75dac1f907d", "20260715232425"),
            ("v1.2.4-0.20260715232425-e75dac1f907d", "20260715232425"),
            ("v1.2.3-pre.0.20260715232425-e75dac1f907d", "20260715232425"),
        ] {
            assert_eq!(go_pseudo_version(pin), Some(stamp));
        }
        for invalid in [
            "v1.70.0-rc.1",
            "v0.0.0-2026071523242-e75dac1f907d",
            "v0.0.0-20260715232425-E75DAC1F907D",
            "v0.0.0-20260715232425-e75dac1f90",
            "0.0.0-20260715232425-e75dac1f907d",
        ] {
            assert_eq!(go_pseudo_version(invalid), None, "{invalid}");
        }
        let source = "module local/test\ngo 1.27.3\ntoolchain go1.27.3\nrequire google.golang.org/genproto v0.0.0-20260715232425-e75dac1f907d\n";
        assert_eq!(
            go_mod(source).unwrap().direct["google.golang.org/genproto"],
            "v0.0.0-20260715232425-e75dac1f907d"
        );
        let untagged = |url: &str| -> Result<Option<String>> {
            Ok(
                match url.strip_prefix("https://proxy.golang.org/example.com/gen").unwrap() {
                    "/@v/list" => Some(String::new()),
                    "/v2/@v/list" => None,
                    "/@latest" => Some(
                        r#"{"Version":"v0.0.0-20261026165753-2ffab32bce7e","Time":"2026-10-26T16:57:53Z"}"#
                            .into(),
                    ),
                    path => panic!("unexpected proxy path: {path}"),
                },
            )
        };
        assert_eq!(
            latest_untagged_go("example.com/gen", untagged).unwrap(),
            "v0.0.0-20261026165753-2ffab32bce7e"
        );
        // A first stable release replaces the pseudo-version as the update target.
        let released = |url: &str| -> Result<Option<String>> {
            Ok(
                match url
                    .strip_prefix("https://proxy.golang.org/example.com/gen")
                    .unwrap()
                {
                    "/@v/list" => Some("v0.1.0\n".into()),
                    "/@v/v0.1.0.mod" => Some("module example.com/gen\n".into()),
                    "/v2/@v/list" => None,
                    path => panic!("unexpected proxy path: {path}"),
                },
            )
        };
        assert_eq!(
            latest_untagged_go("example.com/gen", released).unwrap(),
            "v0.1.0"
        );
        let malformed = |url: &str| -> Result<Option<String>> {
            Ok(match url.rsplit('/').next().unwrap() {
                "list" => (!url.contains("/v2/")).then(String::new),
                _ => Some(r#"{"Version":"v1.0.0-rc.1"}"#.into()),
            })
        };
        assert!(latest_untagged_go("example.com/gen", malformed).is_err());
    }

    #[test]
    fn go_new_major_paths_are_checked_until_missing() {
        for start in ["example.com/SDK", "example.com/SDK/v2"] {
            let mut requests = Vec::new();
            let latest = latest_go_dependency(start, |url| {
                requests.push(url.to_owned());
                let response = match url
                    .strip_prefix("https://proxy.golang.org/example.com/!s!d!k")
                    .unwrap()
                {
                    "/@v/list" => "v1.9.0\n",
                    "/@v/v1.9.0.mod" => "module example.com/SDK\n",
                    "/v2/@v/list" => "v2.0.0\nv2.1.0\n",
                    "/v2/@v/v2.1.0.mod" => "module example.com/SDK/v2\nretract v2.1.0\n",
                    "/v3/@v/list" => "v3.0.0\nv3.1.0-rc.1\n",
                    "/v3/@v/v3.0.0.mod" => "module example.com/SDK/v3\n",
                    "/v4/@v/list" => return Ok(None),
                    path => panic!("unexpected proxy path: {path}"),
                };
                Ok(Some(response.to_owned()))
            })
            .unwrap();
            assert_eq!(latest, "v3.0.0");
            assert_eq!(requests.len(), if start.ends_with("/v2") { 5 } else { 7 });
            assert!(requests.last().unwrap().ends_with("/v4/@v/list"));
        }
    }

    #[test]
    fn go_missing_majors_and_proxy_failures_are_distinct() {
        for missing in [404, 410] {
            let latest = latest_go_dependency("example.com/sdk", |url| {
                if url.ends_with("/v2/@v/list") {
                    go_proxy_response(missing, "not found".into())
                } else if url.ends_with(".mod") {
                    Ok(Some("module example.com/sdk".into()))
                } else {
                    go_proxy_response(200, "v0.9.0\nv1.0.0".into())
                }
            })
            .unwrap();
            assert_eq!(latest, "v1.0.0");
        }
        for status in [401, 403, 429, 500, 503] {
            assert!(
                latest_go_dependency("example.com/sdk", |_| {
                    go_proxy_response(status, "failure".into())
                })
                .is_err()
            );
        }
        assert!(latest_go_dependency("example.com/sdk", |_| Err("timeout".into())).is_err());
        assert!(latest_go_dependency("example.com/sdk", |_| Ok(None)).is_err());
        assert!(
            latest_go_dependency("example.com/sdk", |url| {
                if url.ends_with("/v2/@v/list") {
                    return Err("new major lookup failed".into());
                }
                Ok(Some(
                    if url.ends_with(".mod") {
                        "module example.com/sdk"
                    } else {
                        "v1.0.0"
                    }
                    .into(),
                ))
            })
            .is_err()
        );
    }

    #[test]
    fn go_manifest_direct_requirements_and_exact_toolchain() {
        let source = "module local/test\ngo 1.27.3\ntoolchain go1.27.3\nrequire cloud.google.com/go/storage v1.69.0\nrequire (\n google.golang.org/api v0.306.0 // options\n example.com/transitive v0.0.0-20260101000000-abcdef // indirect\n)\n";
        let module = go_mod(source).unwrap();
        assert_eq!(module.go, "1.27.3");
        assert_eq!(module.toolchain, "1.27.3");
        assert_eq!(module.direct.len(), 2);
        assert_eq!(module.direct["cloud.google.com/go/storage"], "v1.69.0");
        assert_eq!(module.direct["google.golang.org/api"], "v0.306.0");
        assert!(go_mod(&source.replace("toolchain go1.27.3\n", "")).is_err());
        assert!(go_mod(&source.replace("go 1.27.3", "go 1.27")).is_err());
        assert!(go_mod(&source.replace("v1.69.0", "v1.70.0-rc.1")).is_err());
        assert!(go_mod(&source.replace(")\n", "")).is_err());
        assert!(go_mod(&format!("{source}replace a => b\n")).is_err());
        assert!(go_mod(&format!("{source}require google.golang.org/api v0.305.0\n")).is_err());
        assert_eq!(
            proxy_path("github.com/GoogleCloudPlatform/test"),
            "github.com/!google!cloud!platform/test"
        );
    }

    #[test]
    fn go_versions_exclude_prereleases_and_retractions() {
        let versions = "v1.9.0\nv1.10.0\nv1.11.0\nv1.12.0\nv1.13.0\nv2.0.0-rc.1\nv0.0.0-20260101000000-abcdef\n";
        assert_eq!(
            latest_go_module(versions, "module test\n").unwrap(),
            "v1.13.0"
        );
        let retractions = "retract v1.13.0 // self-retracted\nretract (\n[v1.11.0, v1.12.0]\n)\n";
        assert_eq!(latest_go_module(versions, retractions).unwrap(), "v1.10.0");
        assert_eq!(
            latest_go_module("v2.0.0+incompatible\nv1.9.0", "").unwrap(),
            "v2.0.0+incompatible"
        );
        assert_eq!(
            latest_go_module("v1.9.0\nv1.10.0", "retract [v1.10.0-rc.1, v1.10.0]").unwrap(),
            "v1.9.0"
        );
        assert_eq!(
            latest_go_module("v1.9.0\nv1.10.0", "retract [v1.9.0, v1.10.0-rc.1]").unwrap(),
            "v1.10.0"
        );
        assert!(latest_go_module("v1.0.0", "retract v1.0.0").is_err());
        assert!(latest_go_module("v2.0.0-beta", "").is_err());
        assert!(latest_go_module(versions, "retract (\nv1.9.0").is_err());
        assert!(latest_go_module(versions, "retract [v1.0.0]").is_err());
        assert!(latest_go_module(versions, "retract invalid").is_err());
    }

    #[test]
    fn stable_major_selection_and_registry_paths() {
        let source = "{\"vers\":\"1.9.0\",\"yanked\":false}\n{\"vers\":\"2.0.0\",\"yanked\":false}\n{\"vers\":\"3.0.0-beta.1\",\"yanked\":false}\n{\"vers\":\"2.1.0\",\"yanked\":true}";
        assert_eq!(latest_crate(source).unwrap(), "2.0.0");
        assert!(latest_crate("{\"vers\":\"1.0.0\",\"yanked\":true}").is_err());
        assert!(latest_crate("malformed").is_err());
        for (name, path) in [
            ("a", "1/a"),
            ("ab", "2/ab"),
            ("abc", "3/a/abc"),
            ("serde_json", "se/rd/serde_json"),
        ] {
            assert_eq!(index_path(name), path);
        }
        let mut report = Report::without_exceptions();
        let mut inputs = report.inputs_of("test/Cargo.toml");
        assert!(!inputs.compare("test", "1.0.0", "1.0.0"));
        assert!(inputs.compare("test", "1.0.0", "2.0.0"));
    }

    #[test]
    fn stable_rust_version_reads_only_the_rust_package_and_rejects_malformed_channels() {
        let channel = |rust: &str| {
            format!(
                "manifest-version = \"2\"\n[pkg.cargo]\nversion = \"0.101.0 (abc 2026-10-30)\"\n[pkg.rust]\n{rust}\n[pkg.rust.target.aarch64-apple-darwin]\navailable = true\n"
            )
        };
        assert_eq!(
            stable_rust_version(&channel("version = \"1.100.0 (abc 2026-10-30)\"")).unwrap(),
            "1.100.0"
        );
        for (rust, message) in [
            ("version = \"\"", "empty stable Rust version"),
            ("version = \" \"", "empty stable Rust version"),
            ("version = \"1.100 (abc)\"", "invalid stable Rust version"),
            ("available = true", "expected one quoted version"),
        ] {
            assert_eq!(stable_rust_version(&channel(rust)).unwrap_err(), message);
        }
        assert_eq!(
            stable_rust_version("[pkg.cargo]\nversion = \"0.101.0\"\n").unwrap_err(),
            "missing stable Rust metadata"
        );
    }

    #[test]
    fn scope_arguments() {
        let args = |values: &[&str]| values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        assert_eq!(scope(&args(&[])), Some(Scope::All));
        assert_eq!(scope(&args(&["--scope", "all"])), Some(Scope::All));
        assert_eq!(scope(&args(&["--scope", "release"])), Some(Scope::Release));
        assert_eq!(scope(&args(&["--scope"])), None);
        assert_eq!(scope(&args(&["--scope", "sdk"])), None);
        assert_eq!(scope(&args(&["release"])), None);
    }

    #[test]
    fn release_inputs_are_the_images_that_build_or_ship_releases() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let release_sources = ["Dockerfile", ".github/workflows/ghcr.yaml"]
            .map(|path| std::fs::read_to_string(root.join(path)).unwrap())
            .join("\n");
        let status = crate::read_json(&root.join("compatibility/dependency-status.json")).unwrap();
        for image in status["docker"]["digests"].as_array().unwrap() {
            let pin = format!(
                "{}@{}",
                text(image, "reference").unwrap(),
                text(image, "digest").unwrap()
            );
            assert_eq!(
                release_input(image).unwrap(),
                release_sources.contains(&pin),
                "{pin}"
            );
        }
        for package in status["docker"]["apt_packages"].as_array().unwrap() {
            let builds_release = package["callers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|caller| caller == "Dockerfile");
            assert_eq!(
                release_input(package).unwrap(),
                builds_release,
                "{}",
                package["name"]
            );
        }
        assert!(release_input(&serde_json::json!({"reference": "x:1"})).is_err());
        let err = release_input(&serde_json::json!({"name": "pkg"})).unwrap_err();
        assert!(err.contains("pkg"), "{err}");
    }

    #[test]
    fn every_copy_of_a_container_pin_names_the_recorded_digest() {
        let pinned = format!("sha256:{}", "a".repeat(64));
        let stale = format!("sha256:{}", "b".repeat(64));
        let both = format!(
            "# syntax=docker/dockerfile:1@{pinned}\nFROM x\n# syntax=docker/dockerfile:1@{pinned}\n"
        );
        assert!(pinned_everywhere(&both, "docker/dockerfile:1", &pinned));
        let behind = format!("{both}# syntax=docker/dockerfile:1@{stale}\n");
        assert!(!pinned_everywhere(&behind, "docker/dockerfile:1", &pinned));
        assert!(!pinned_everywhere(&both, "gcc:16.2.0-trixie", &pinned));
        assert!(!pinned_everywhere(&both, "docker/dockerfile:1", &stale));
        assert!(!pinned_everywhere("", "docker/dockerfile:1", &pinned));
    }

    #[test]
    fn committed_container_sources_pin_every_docker_input_everywhere() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let sources = container_sources(root).unwrap();
        let status = crate::read_json(&root.join("compatibility/dependency-status.json")).unwrap();
        for image in status["docker"]["digests"].as_array().unwrap() {
            let reference = text(image, "reference").unwrap();
            assert!(
                pinned_everywhere(&sources, reference, text(image, "digest").unwrap()),
                "{reference}"
            );
        }
    }

    #[test]
    fn apt_pins_are_read_from_the_install_script() {
        let script = "snapshot=20261027T000000Z\nsocat_version=1.8.0.3-1+deb13u1\n# x=1\n";
        assert_eq!(
            script_assignment(script, "snapshot"),
            Some("20261027T000000Z")
        );
        assert_eq!(
            script_assignment(script, "socat_version"),
            Some("1.8.0.3-1+deb13u1")
        );
        assert_eq!(script_assignment(script, "x"), None);
        assert_eq!(script_assignment(script, "socat"), None);
    }

    const APT_SCRIPT: &str = "snapshot=20261027T000000Z\nsocat_version=1.8.0.3-1+deb13u1\n";
    const APT_CALLER: &str = "docker run img bash -c '\n  /app/sdk-scorecard/install-socat.sh\n'\n";

    fn apt_package() -> Value {
        serde_json::json!({
            "name": "socat", "script": "sdk-scorecard/install-socat.sh",
            "snapshot": "20261027T000000Z", "version": "1.8.0.3-1+deb13u1",
        })
    }

    #[test]
    fn recorded_apt_pins_match_the_scripts_and_callers() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let status = crate::read_json(&root.join("compatibility/dependency-status.json")).unwrap();
        for package in status["docker"]["apt_packages"].as_array().unwrap() {
            let script =
                std::fs::read_to_string(root.join(text(package, "script").unwrap())).unwrap();
            let sources: Vec<(&str, String)> = package["callers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| {
                    let c = c.as_str().unwrap();
                    (c, std::fs::read_to_string(root.join(c)).unwrap())
                })
                .collect();
            let callers: Vec<(&str, &str)> =
                sources.iter().map(|(c, s)| (*c, s.as_str())).collect();
            verify_apt_pin(package, &script, &callers).unwrap();
        }
    }

    #[test]
    fn apt_pin_accepts_a_matching_script_and_caller() {
        verify_apt_pin(&apt_package(), APT_SCRIPT, &[("run.sh", APT_CALLER)]).unwrap();
    }

    #[test]
    fn apt_pin_rejects_a_version_mismatch() {
        let script = APT_SCRIPT.replace("deb13u1", "deb13u2");
        let err = verify_apt_pin(&apt_package(), &script, &[("run.sh", APT_CALLER)]).unwrap_err();
        assert!(err.contains("socat_version"), "{err}");
    }

    #[test]
    fn apt_pin_rejects_a_snapshot_mismatch() {
        let script = APT_SCRIPT.replace("20261027", "20261028");
        let err = verify_apt_pin(&apt_package(), &script, &[("run.sh", APT_CALLER)]).unwrap_err();
        assert!(err.contains("snapshot"), "{err}");
    }

    #[test]
    fn apt_pin_rejects_a_caller_that_only_mentions_the_script_in_a_comment() {
        let caller = "# see /app/sdk-scorecard/install-socat.sh\napt-get update\n";
        let err = verify_apt_pin(&apt_package(), APT_SCRIPT, &[("run.sh", caller)]).unwrap_err();
        assert!(err.contains("not used"), "{err}");
    }

    #[test]
    fn apt_pin_rejects_a_caller_that_still_installs_the_package_itself() {
        let caller = format!("{APT_CALLER}apt-get install -y socat\n");
        let err = verify_apt_pin(&apt_package(), APT_SCRIPT, &[("run.sh", &caller)]).unwrap_err();
        assert!(err.contains("unpinned"), "{err}");
    }

    #[test]
    fn apt_install_is_detected_in_every_spelling() {
        for line in [
            "apt-get install -y socat",
            "apt-get -qq install socat",
            "apt-get -y install",
            "apt install socat",
            "apt-get  install socat",
            "apt-get -o Acquire::Retries=3 install -y socat >&2",
            "aptitude install socat",
            "  'apt-get install socat'",
            "apt-get update && apt-get install socat",
        ] {
            assert!(installs_packages(line), "{line}");
        }
    }

    #[test]
    fn apt_install_ignores_other_commands_and_trailing_comments() {
        for line in [
            "apt-get update -qq",
            "bash /app/sdk-scorecard/install-socat.sh",
            "echo install socat",
            "apt-get update # then install socat",
        ] {
            assert!(!installs_packages(line), "{line}");
        }
    }

    #[test]
    fn apt_install_is_detected_through_paths_substitutions_and_separators() {
        for line in [
            "/usr/bin/apt-get install socat",
            "$(apt-get install socat)",
            "{ apt-get install socat; }",
            "make && apt-get install socat",
            "true || apt install socat",
            "echo x | apt-get install socat",
            "sudo -E apt-get -y install socat # comment",
            "apt-get update;apt-get install socat",
        ] {
            assert!(installs_packages(line), "{line}");
        }
    }

    #[test]
    fn apt_install_ignores_install_that_belongs_to_another_command() {
        for line in [
            "apt-get update && make install",
            "apt-get update; install -m 0755 a b",
            "install apt-get",
            "apt-get update\tinstall-socat.sh",
            "apt-get update\t# install socat",
            "apt-get update #install socat",
            "echo $# install",
        ] {
            assert!(!installs_packages(line), "{line}");
        }
    }

    #[test]
    fn code_lines_join_continuations_and_drop_comments() {
        let source =
            "apt-get \\\n  -qq \\\n  install socat\n# apt-get install x\nfoo # bar\n\tbaz\\\n";
        assert_eq!(
            code_lines(source)
                .iter()
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>(),
            ["apt-get -qq install socat", "", "foo", "baz"]
        );
    }

    #[test]
    fn apt_pin_rejects_an_install_split_over_continuation_lines() {
        let caller = format!("{APT_CALLER}apt-get \\\n  -qq \\\n  install socat\n");
        let err = verify_apt_pin(&apt_package(), APT_SCRIPT, &[("run.sh", &caller)]).unwrap_err();
        assert!(err.contains("unpinned"), "{err}");
    }

    fn index(entries: &[(&str, &str, Option<&str>, &str)]) -> Value {
        serde_json::json!({"manifests": entries.iter().map(|(os, arch, variant, digest)| {
            serde_json::json!({"digest": digest, "platform": {"os": os, "architecture": arch, "variant": variant}})
        }).collect::<Vec<_>>()})
    }

    fn declared() -> serde_json::Map<String, Value> {
        serde_json::json!({"linux/amd64": "sha256:a", "linux/arm64": "sha256:b"})
            .as_object()
            .unwrap()
            .clone()
    }

    #[test]
    fn moving_tag_is_current_when_declared_platforms_match() {
        let pinned = index(&[
            ("linux", "amd64", None, "sha256:a"),
            ("linux", "arm64", Some("v8"), "sha256:b"),
        ]);
        let moving = index(&[
            ("linux", "amd64", None, "sha256:a"),
            ("linux", "arm64", Some("v8"), "sha256:b"),
            ("unknown", "unknown", None, "sha256:att"),
        ]);
        let outcome = compare_platforms(&declared(), &pinned, &moving).unwrap();
        assert_eq!(outcome, PlatformComparison::default());
    }

    #[test]
    fn undeclared_platform_differences_are_reported_without_drift() {
        let pinned = index(&[
            ("linux", "amd64", None, "sha256:a"),
            ("linux", "arm64", None, "sha256:b"),
        ]);
        let moving = index(&[
            ("linux", "amd64", None, "sha256:a"),
            ("linux", "arm64", None, "sha256:b"),
            ("linux", "riscv64", None, "sha256:r"),
        ]);
        let outcome = compare_platforms(&declared(), &pinned, &moving).unwrap();
        assert!(outcome.drifted.is_empty());
        assert_eq!(outcome.undeclared_differences, ["linux/riscv64"]);
    }

    #[test]
    fn a_changed_declared_platform_is_drift() {
        let pinned = index(&[
            ("linux", "amd64", None, "sha256:a"),
            ("linux", "arm64", None, "sha256:b"),
        ]);
        let moving = index(&[
            ("linux", "amd64", None, "sha256:a"),
            ("linux", "arm64", None, "sha256:new"),
        ]);
        let outcome = compare_platforms(&declared(), &pinned, &moving).unwrap();
        assert_eq!(outcome.drifted, ["linux/arm64"]);
    }

    #[test]
    fn a_declared_platform_missing_from_the_moving_tag_is_an_error() {
        let pinned = index(&[
            ("linux", "amd64", None, "sha256:a"),
            ("linux", "arm64", None, "sha256:b"),
        ]);
        let moving = index(&[("linux", "amd64", None, "sha256:a")]);
        let err = compare_platforms(&declared(), &pinned, &moving).unwrap_err();
        assert!(err.contains("linux/arm64"), "{err}");
    }

    #[test]
    fn comparing_without_declared_platforms_is_an_error() {
        let empty = serde_json::Map::new();
        let any = index(&[("linux", "amd64", None, "sha256:a")]);
        assert!(compare_platforms(&empty, &any, &any).is_err());
    }
    #[test]
    fn apt_pin_rejects_every_spelling_of_a_leftover_install() {
        for line in [
            "apt-get -qq install socat",
            "apt install socat",
            "apt-get -o X=Y install socat",
        ] {
            let caller = format!("{APT_CALLER}{line}\n");
            let err =
                verify_apt_pin(&apt_package(), APT_SCRIPT, &[("run.sh", &caller)]).unwrap_err();
            assert!(err.contains("unpinned"), "{line}: {err}");
        }
    }

    #[test]
    fn github_token_is_sent_only_to_the_api_host() {
        let api = "https://api.github.com/repos/actions/checkout/releases/latest";
        assert_eq!(
            github_api_headers(api, Some("test-token")),
            ["Authorization: Bearer test-token"]
        );
        assert!(github_api_headers(api, None).is_empty());
        assert!(github_api_headers(api, Some(" \n")).is_empty());
        for url in [
            "https://github.com/actions/checkout",
            "https://api.github.com.example/repos/a/b",
            "http://api.github.com/repos/a/b",
            "https://proxy.golang.org/",
        ] {
            assert!(
                github_api_headers(url, Some("test-token")).is_empty(),
                "{url}"
            );
        }
    }

    #[test]
    fn metadata_and_proxy_headers_fail_closed() {
        assert_eq!(scalar("channel = \"1.99.1\"", "channel").unwrap(), "1.99.1");
        assert!(scalar("channel = \"a\"\nchannel = \"b\"", "channel").is_err());
        let digest = format!("sha256:{}", "a".repeat(64));
        let response = format!(
            "HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 200\r\nDocker-Content-Digest: {digest}\r\n\r\n{{\"manifests\":[]}}"
        );
        assert_eq!(registry_response(&response).unwrap().0, digest);
        assert!(registry_response("HTTP/2 200\r\n\r\n{}").is_err());
        assert!(registry_response("bad").is_err());
    }

    #[test]
    fn only_an_unknown_manifest_reads_as_an_unpublished_tag() {
        let url = "https://registry-1.docker.io/v2/library/rust/manifests/1.100.1-slim-trixie";
        let digest = format!("sha256:{}", "a".repeat(64));
        let found = format!(
            "HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 200\r\nDocker-Content-Digest: {digest}\r\n\r\n{{\"manifests\":[]}}"
        );
        let (actual, index) = published_manifest(url, (200, found)).unwrap().unwrap();
        assert_eq!(actual, digest);
        assert_eq!(index["manifests"], serde_json::json!([]));
        let unknown = "HTTP/2 404\r\ncontent-type: application/json\r\n\r\n{\"errors\":[{\"code\":\"MANIFEST_UNKNOWN\",\"message\":\"manifest unknown\"}]}";
        assert_eq!(
            published_manifest(url, (404, unknown.into())).unwrap(),
            None
        );
        for (status, response) in [
            (
                404,
                "HTTP/2 404\r\n\r\n{\"errors\":[{\"code\":\"NAME_UNKNOWN\"}]}",
            ),
            (404, "HTTP/2 404\r\n\r\nnot found"),
            (404, "HTTP/2 404\r\n\r\n{}"),
            (
                401,
                "HTTP/2 401\r\n\r\n{\"errors\":[{\"code\":\"MANIFEST_UNKNOWN\"}]}",
            ),
            (500, "HTTP/2 500\r\n\r\n{}"),
        ] {
            assert_eq!(
                published_manifest(url, (status, response.into())).unwrap_err(),
                format!("fetch failed: {url}: HTTP {status}"),
                "{response}"
            );
        }
        assert!(published_manifest(url, (200, "HTTP/2 200\r\n\r\n{}".into())).is_err());
    }

    #[test]
    fn docker_hub_registry_default_preserves_token_authentication() {
        for source in [
            r#"{"repository":"library/rust"}"#,
            r#"{"registry":"docker.io","repository":"library/rust"}"#,
        ] {
            let (url, headers) = registry_manifest_source(&json(source).unwrap(), |url| {
                assert_eq!(url, "https://auth.docker.io/token?service=registry.docker.io&scope=repository:library/rust:pull");
                Ok(r#"{"token":"test-token"}"#.into())
            })
            .unwrap();
            assert_eq!(
                url,
                "https://registry-1.docker.io/v2/library/rust/manifests/"
            );
            assert!(
                headers
                    .iter()
                    .any(|header| header == "Authorization: Bearer test-token")
            );
        }
    }

    #[test]
    fn public_gcr_registry_does_not_request_or_send_authentication() {
        let image = json(r#"{"registry":"gcr.io","repository":"distroless/cc-debian13"}"#).unwrap();
        let (url, headers) = registry_manifest_source(&image, |_| {
            panic!("public GCR must not request a Docker Hub token")
        })
        .unwrap();
        assert_eq!(url, "https://gcr.io/v2/distroless/cc-debian13/manifests/");
        assert_eq!(headers.len(), 1);
        assert!(headers[0].starts_with("Accept: application/vnd.oci.image.index.v1+json"));
    }

    #[test]
    fn unknown_or_malformed_registry_is_rejected_before_network_access() {
        for registry in [r#""unknown.example""#, "null", "42", "true"] {
            let image = json(&format!(
                r#"{{"registry":{registry},"repository":"distroless/cc-debian13"}}"#
            ))
            .unwrap();
            assert!(
                registry_manifest_source(&image, |_| {
                    panic!("invalid registry must not trigger authentication")
                })
                .is_err()
            );
        }
    }

    #[test]
    fn gcr_oci_index_and_lowercase_digest_headers_are_preserved() {
        let digest = format!("sha256:{}", "a".repeat(64));
        let body = format!(
            r#"{{"mediaType":"application/vnd.oci.image.index.v1+json","manifests":[{{"digest":"{digest}","platform":{{"os":"linux","architecture":"arm64"}}}}]}}"#
        );
        let response = format!(
            "HTTP/2 200 \r\ncontent-type: application/vnd.oci.image.index.v1+json\r\ndocker-content-digest: {digest}\r\n\r\n{body}"
        );
        let (actual, manifest) = registry_response(&response).unwrap();
        assert_eq!(actual, digest);
        assert_eq!(manifest["manifests"][0]["digest"], digest);
        assert_eq!(
            manifest["manifests"][0]["platform"]["architecture"],
            "arm64"
        );
    }
}
