//! Statements rustfmt left as written.
//!
//! rustfmt rewrites a statement only when every line of the result fits `max_width`. When one
//! line cannot, because of a long literal, a long chain or a macro body, it keeps the whole
//! statement exactly as written, so cramped code such as `let a=b.c;` can sit around that line
//! while `cargo fmt --check` passes. rustfmt's `error_on_line_overflow` names those lines; this
//! check runs it over the crate and fails on any of them in production code. A literal that
//! is long on its own line is not reported, so the fix is to make the statement fit: name a
//! value, hoist SQL into a `const`, extract a helper, or wrap a macro body by hand, which rustfmt
//! keeps as written.

use super::{mask, normalize, production_file, test_lines};
use std::{
    env, fs,
    path::{Component, Path},
    process::Command,
};

/// The check's name in the Rules table of `docs/en/development.md` and in its errors.
pub(super) const RULE: &str = "fmt::line_overflow";

/// The workspace edition, which `cargo fmt` passes to rustfmt; a test keeps it equal to
/// `Cargo.toml`'s.
const EDITION: &str = "2024";
/// The crate roots of the server; rustfmt follows their `mod` declarations through the crate.
const CRATE_ROOTS: [&str; 2] = ["src/lib.rs", "src/main.rs"];
const OVERFLOW: &str = "line formatted, but exceeded maximum width";

/// Every line rustfmt could not fit in a production item of the server crate.
pub(super) fn check(root: &Path) -> Result<Vec<String>, String> {
    let rustfmt = env::var_os("RUSTFMT").unwrap_or_else(|| "rustfmt".into());
    let output = Command::new(rustfmt)
        .current_dir(root)
        .args(["--edition", EDITION, "--check", "--color", "never"])
        .args(["--config", "error_on_line_overflow=true"])
        .args(CRATE_ROOTS)
        .output()
        .map_err(|error| format!("{RULE}: cannot run rustfmt: {error}"))?;
    let root = root
        .canonicalize()
        .map_err(|error| format!("{RULE}: {}: {error}", root.display()))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let found = overflows(&stderr, &root)?;
    if !looked(output.status.code(), found.len(), !output.stdout.is_empty()) {
        return Err(format!(
            "{RULE}: rustfmt exited with {}:\n{stderr}",
            output.status
        ));
    }
    let mut problems = Vec::new();
    for (file, line) in found {
        if !production_file(&file) || in_test_item(&root, &file, line)? {
            continue;
        }
        problems.push(format!(
            "{RULE}: {file}:{line} does not fit in 100 columns, so rustfmt left its statement as written"
        ));
    }
    problems.sort();
    problems.dedup();
    Ok(problems)
}

/// Whether rustfmt's exit status shows that it read the crate. It exits 0 when it found
/// nothing, and 1 for the overflows it reported or, under `--check`, for a diff on stdout. A
/// refused option or edition also exits 1 with neither, and a panic or a signal exits
/// otherwise; any of them would let the check pass without having looked.
fn looked(code: Option<i32>, overflows: usize, diff: bool) -> bool {
    match code {
        Some(0) => true,
        Some(1) => overflows > 0 || diff,
        _ => false,
    }
}

/// The repository-relative file and one-based line of each overflow rustfmt reports in
/// `stderr`. Any other rustfmt error, or a warning that it ignored the option, fails: either
/// would let the check pass without having looked.
fn overflows(stderr: &str, root: &Path) -> Result<Vec<(String, usize)>, String> {
    let mut found = Vec::new();
    let mut lines = stderr.lines();
    while let Some(line) = lines.next() {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("error") && line.contains(OVERFLOW) {
            let location = lines
                .next()
                .and_then(|next| next.trim_start().strip_prefix("--> "))
                .ok_or_else(|| format!("{RULE}: no location after `{line}`"))?;
            let (path, line) = location_of(location)?;
            found.push((repository_relative(path, root)?, line));
        } else if lower.starts_with("error") || lower.contains("can't set") {
            return Err(format!("{RULE}: rustfmt failed:\n{stderr}"));
        }
    }
    Ok(found)
}

/// Splits `path:line:..` after the `.rs` extension, so a colon in a Windows drive letter stays
/// in the path.
fn location_of(location: &str) -> Result<(&str, usize), String> {
    let malformed = || format!("{RULE}: unexpected rustfmt location `{location}`");
    let end = location.rfind(".rs:").ok_or_else(malformed)? + ".rs".len();
    let line = location[end + 1..]
        .split(':')
        .next()
        .and_then(|line| line.parse().ok())
        .ok_or_else(malformed)?;
    Ok((&location[..end], line))
}

/// `path` relative to the repository. An absolute path outside `root` fails rather than being
/// read as a non-production file, which would drop its overflow unchecked. A path that starts
/// at a root or a drive counts as absolute: on Windows `/src/url.rs` has no drive, so
/// `Path::is_relative` holds for it although it does not name a file under `root`.
fn repository_relative(path: &str, root: &Path) -> Result<String, String> {
    let path = Path::new(path);
    let anchored = matches!(
        path.components().next(),
        Some(Component::Prefix(_) | Component::RootDir)
    );
    let relative = match path.strip_prefix(root) {
        Ok(relative) => relative,
        Err(_) if !anchored => path,
        Err(_) => {
            return Err(format!(
                "{RULE}: rustfmt reported {}, outside {}",
                path.display(),
                root.display()
            ));
        }
    };
    Ok(normalize(&relative.to_string_lossy()))
}

/// Whether `line` of `file` lies in an item marked `#[cfg(test)]`, which the gate leaves to the
/// tests' own conventions as the text rules do.
fn in_test_item(root: &Path, file: &str, line: usize) -> Result<bool, String> {
    let text = fs::read_to_string(root.join(file)).map_err(|error| format!("{file}: {error}"))?;
    let masked = mask(&text);
    Ok(masked.trim_start().starts_with("#![cfg(test)]")
        || test_lines(&masked)
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "/work/gcs-mimic";

    fn report(path: &str, line: usize) -> String {
        format!(
            "error[internal]: {OVERFLOW} (maximum: 100 (see `max_width` option), found: 104)\n  --> {path}:{line}:{line}:101\n   |\n{line} |     long line\n   |\n\n"
        )
    }

    #[test]
    fn overflows_are_read_as_repository_relative_lines() {
        let stderr = [
            report(&format!("{ROOT}/src/notification.rs"), 74),
            report(&format!("{ROOT}/src/grpc/v2/bidi_read.rs"), 533),
            "warning: rustfmt has failed to format. See previous 2 errors.\n".to_owned(),
        ]
        .concat();
        assert_eq!(
            overflows(&stderr, Path::new(ROOT)).unwrap(),
            [
                ("src/notification.rs".to_owned(), 74),
                ("src/grpc/v2/bidi_read.rs".to_owned(), 533)
            ]
        );
        assert_eq!(overflows("", Path::new(ROOT)).unwrap(), []);
    }

    #[test]
    fn a_failure_that_is_not_an_overflow_fails_the_check() {
        for stderr in [
            "error: expected one of `;` or `}`, found `)`\n --> src/a.rs:3:1\n",
            "Error writing files: failed to resolve mod `missing`: src/missing.rs does not exist\n",
            "Warning: can't set `error_on_line_overflow = true`, unstable features are only available in nightly channel.\n",
        ] {
            assert!(overflows(stderr, Path::new(ROOT)).is_err(), "{stderr}");
        }
        let unlocated = format!("error[internal]: {OVERFLOW}\n");
        assert!(overflows(&unlocated, Path::new(ROOT)).is_err());
        let outside = report("/elsewhere/src/url.rs", 12);
        assert!(overflows(&outside, Path::new(ROOT)).is_err());
    }

    /// A refused option or edition prints no overflow and exits 1, which only the exit status
    /// tells apart from a clean run.
    #[test]
    fn an_exit_that_did_not_read_the_crate_fails_the_check() {
        for stderr in [
            "invalid key=val pair: `not_an_option=true`\n",
            "Invalid value for `--edition`\n",
        ] {
            let found = overflows(stderr, Path::new(ROOT)).unwrap();
            assert!(!looked(Some(1), found.len(), false), "{stderr}");
        }
        assert!(!looked(Some(101), 0, false));
        assert!(!looked(None, 0, false));
        assert!(looked(Some(0), 0, false));
        assert!(looked(Some(1), 1, false));
        assert!(looked(Some(1), 0, true));
    }

    #[test]
    fn a_drive_letter_stays_in_the_path() {
        assert_eq!(
            location_of(r"C:\work\gcs-mimic\src\url.rs:12:12:101").unwrap(),
            (r"C:\work\gcs-mimic\src\url.rs", 12)
        );
    }

    #[test]
    fn a_reported_path_is_read_relative_to_the_repository() {
        let root = Path::new(ROOT);
        assert_eq!(
            repository_relative(&format!("{ROOT}/src/url.rs"), root).unwrap(),
            "src/url.rs"
        );
        assert_eq!(
            repository_relative("src/url.rs", root).unwrap(),
            "src/url.rs"
        );
        assert!(repository_relative("/elsewhere/src/url.rs", root).is_err());
        // Only Windows parses a drive; elsewhere `C:\..` is one relative file name.
        #[cfg(windows)]
        assert!(repository_relative(r"C:\elsewhere\src\url.rs", root).is_err());
    }

    #[test]
    fn the_edition_is_the_workspace_edition() {
        let manifest = include_str!("../../../Cargo.toml");
        assert!(
            manifest
                .lines()
                .any(|line| line.trim() == format!("edition = \"{EDITION}\"")),
            "Cargo.toml must declare edition {EDITION}"
        );
    }
}
