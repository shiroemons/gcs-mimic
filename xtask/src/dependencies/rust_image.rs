//! The official Rust image for a newer compiler. The Dockerfile builds with the `library/rust`
//! image whose version tag names the pinned toolchain, so a new stable Rust can be adopted only
//! once that image is published for every platform the project builds on. When the toolchain
//! check finds a newer release, this looks the image up on its registry and says whether the
//! update can be adopted or waits under a publication-lag exception.

use super::{
    CurlOutput, Result, fetch, fetch_response, published_manifest, registry_manifest_source, text,
};
use serde_json::{Map, Value};
use std::fmt;

/// The repository of the build image. Its version tag names the compiler, and the Debian
/// snapshot that the apt install scripts pin is the one it was built from.
pub(super) const RUST_IMAGE: &str = "library/rust";

/// The `library/rust` input of the dependency snapshot.
pub(super) fn input(status: &Value) -> Result<&Value> {
    let mut images = status["docker"]["digests"]
        .as_array()
        .ok_or("missing Docker inputs")?
        .iter()
        .filter(|image| image["repository"] == RUST_IMAGE);
    match (images.next(), images.next()) {
        (Some(image), None) => Ok(image),
        _ => Err(format!("expected one {RUST_IMAGE} Docker input")),
    }
}

/// The image tag for `latest`: the pinned tag with its leading compiler version replaced. The
/// pinned tag must start with the toolchain pin, so the Dockerfile cannot build with another
/// compiler unnoticed.
pub(super) fn tag_for(tag: &str, pin: &str, latest: &str) -> Result<String> {
    match tag.strip_prefix(pin) {
        Some(variant) if variant.is_empty() || variant.starts_with('-') => {
            Ok(format!("{latest}{variant}"))
        }
        _ => Err(format!(
            "{RUST_IMAGE}:{tag} does not name the pinned toolchain {pin}"
        )),
    }
}

/// Whether the image for a newer compiler can be adopted.
#[derive(Debug, PartialEq, Eq)]
enum Availability {
    /// The registry knows no manifest under the tag.
    NotPublished,
    /// An index is published under the tag, without these declared platforms.
    Partial { missing: Vec<String> },
    /// An index under the tag holds every declared platform.
    Published { digest: String },
}

impl Availability {
    fn new(declared: &Map<String, Value>, manifest: Option<(String, Value)>) -> Result<Self> {
        if declared.is_empty() {
            return Err(format!("{RUST_IMAGE} declares no platforms"));
        }
        let Some((digest, index)) = manifest else {
            return Ok(Self::NotPublished);
        };
        let manifests = index["manifests"].as_array().ok_or("missing image index")?;
        let mut missing = Vec::new();
        for platform in declared.keys() {
            let (os, arch) = platform.split_once('/').ok_or("invalid platform")?;
            if !manifests
                .iter()
                .any(|m| m["platform"]["os"] == os && m["platform"]["architecture"] == arch)
            {
                missing.push(platform.clone());
            }
        }
        Ok(if missing.is_empty() {
            Self::Published { digest }
        } else {
            Self::Partial { missing }
        })
    }
}

impl fmt::Display for Availability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPublished => f.write_str("NOT_PUBLISHED"),
            Self::Partial { missing } => write!(f, "PARTIAL missing={}", missing.join(",")),
            Self::Published { digest } => write!(f, "PUBLISHED digest={digest}"),
        }
    }
}

/// Prints whether the image for `latest` is published under `tag`. The toolchain's own line
/// reports the update and decides the exit code, so this line only says whether the update can
/// be adopted yet. A registry failure other than an unknown tag stays an error.
pub(super) fn print_availability(image: &Value, tag: &str, latest: &str) -> Result<()> {
    let (source, headers) = registry_manifest_source(image, |url| fetch(url, &[]))?;
    let url = format!("{source}{tag}");
    let manifest = published_manifest(
        &url,
        fetch_response(&url, &headers, CurlOutput::HeadersAndBody)?,
    )?;
    let declared = image["platforms"]
        .as_object()
        .ok_or("missing platform pins")?;
    println!(
        "rust {latest} build image {}:{tag}: {}",
        text(image, "repository")?,
        Availability::new(declared, manifest)?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn declared() -> Map<String, Value> {
        serde_json::json!({"linux/amd64": "sha256:a", "linux/arm64": "sha256:b"})
            .as_object()
            .unwrap()
            .clone()
    }

    fn index(platforms: &[(&str, &str, Option<&str>)]) -> Value {
        serde_json::json!({"manifests": platforms.iter().map(|(os, arch, variant)| {
            serde_json::json!({"digest": "sha256:p", "platform": {"os": os, "architecture": arch, "variant": variant}})
        }).collect::<Vec<_>>()})
    }

    #[test]
    fn the_tag_for_a_newer_compiler_replaces_only_the_pinned_version() {
        for (tag, expected) in [
            ("1.100.0-slim-trixie", "1.100.1-slim-trixie"),
            ("1.100.0-trixie", "1.100.1-trixie"),
            ("1.100.0", "1.100.1"),
        ] {
            assert_eq!(tag_for(tag, "1.100.0", "1.100.1").unwrap(), expected);
        }
        assert_eq!(
            tag_for("1.100.0-slim-trixie", "1.100.0", "1.100.0").unwrap(),
            "1.100.0-slim-trixie"
        );
    }

    #[test]
    fn a_tag_that_does_not_name_the_pinned_toolchain_is_an_error() {
        for tag in [
            "1.99.1-slim-trixie",
            "1.100.01-slim-trixie",
            "slim-trixie",
            "",
        ] {
            let err = tag_for(tag, "1.100.0", "1.100.1").unwrap_err();
            assert_eq!(
                err,
                format!("library/rust:{tag} does not name the pinned toolchain 1.100.0")
            );
        }
    }

    #[test]
    fn the_snapshot_has_one_rust_image_and_its_tag_names_the_pinned_toolchain() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let status = crate::read_json(&root.join("compatibility/dependency-status.json")).unwrap();
        let toolchain = std::fs::read_to_string(root.join("rust-toolchain.toml")).unwrap();
        let pin = super::super::scalar(&toolchain, "channel").unwrap();
        let tag = text(input(&status).unwrap(), "tag").unwrap();
        assert_eq!(tag_for(tag, &pin, &pin).unwrap(), tag);

        let rust = serde_json::json!({"repository": RUST_IMAGE});
        let other = serde_json::json!({"repository": "library/gcc"});
        for digests in [vec![], vec![other], vec![rust.clone(), rust]] {
            let status = serde_json::json!({"docker": {"digests": digests}});
            assert_eq!(
                input(&status).unwrap_err(),
                "expected one library/rust Docker input"
            );
        }
        assert!(input(&serde_json::json!({})).is_err());
    }

    #[test]
    fn availability_requires_every_declared_platform() {
        let digest = format!("sha256:{}", "c".repeat(64));
        let published = index(&[
            ("linux", "amd64", None),
            ("linux", "arm64", Some("v8")),
            ("unknown", "unknown", None),
        ]);
        let availability =
            Availability::new(&declared(), Some((digest.clone(), published))).unwrap();
        assert_eq!(
            availability.to_string(),
            format!("PUBLISHED digest={digest}")
        );

        let partial = index(&[("linux", "amd64", None), ("unknown", "unknown", None)]);
        let availability = Availability::new(&declared(), Some((digest.clone(), partial))).unwrap();
        assert_eq!(
            availability,
            Availability::Partial {
                missing: vec!["linux/arm64".into()]
            }
        );
        assert_eq!(availability.to_string(), "PARTIAL missing=linux/arm64");

        let none = index(&[("unknown", "unknown", None)]);
        assert_eq!(
            Availability::new(&declared(), Some((digest, none)))
                .unwrap()
                .to_string(),
            "PARTIAL missing=linux/amd64,linux/arm64"
        );

        let availability = Availability::new(&declared(), None).unwrap();
        assert_eq!(availability.to_string(), "NOT_PUBLISHED");
    }

    #[test]
    fn availability_needs_declared_platforms_and_an_image_index() {
        let digest = format!("sha256:{}", "c".repeat(64));
        assert_eq!(
            Availability::new(&Map::new(), None).unwrap_err(),
            "library/rust declares no platforms"
        );
        let err =
            Availability::new(&declared(), Some((digest, serde_json::json!({})))).unwrap_err();
        assert_eq!(err, "missing image index");
    }
}
