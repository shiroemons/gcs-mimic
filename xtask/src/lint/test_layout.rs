//! Test module layout: a module's tests live in `foo/tests.rs`, or in files under `foo/tests/`
//! when they need several, declared by `#[cfg(test)] mod tests;` in `foo`.
//!
//! A `*_tests.rs` file or a `*_tests/` directory gives the same tests a second layout, so a
//! test's ID no longer follows from the module it tests and a search for `tests` misses it.

use super::{EntryKind, in_test_directory, source_entries};
use std::path::Path;

/// The check's name in the Rules table of `docs/en/development.md` and in its errors.
pub(super) const RULE: &str = "layout::test_files";

/// Every `*_tests.rs` file and `*_tests/` directory under `src/`, with where its tests go.
pub(super) fn check(root: &Path) -> Result<Vec<String>, String> {
    Ok(source_entries(root, &["src"])?
        .iter()
        .filter_map(|entry| {
            let target = target(&entry.relative, entry.kind)?;
            Some(format!(
                "{RULE}: {entry} is outside the test layout; move it to {target}"
            ))
        })
        .collect())
}

/// Where the tests of a `*_tests.rs` file or `*_tests/` directory go, or `None` for any other
/// path.
fn target(relative: &str, kind: EntryKind) -> Option<String> {
    let (parent, name) = relative.rsplit_once('/')?;
    let stem = match kind {
        EntryKind::File => name.strip_suffix("_tests.rs"),
        EntryKind::Directory => name.strip_suffix("_tests"),
    }?;
    // Inside a `tests/` directory the name only drops its suffix; elsewhere the tests move under
    // the parent module's `tests/` directory. A bare `_tests` is that `tests` module itself.
    let tests = if in_test_directory(parent) {
        parent.to_owned()
    } else {
        format!("{parent}/tests")
    };
    Some(match (kind, stem.is_empty()) {
        (EntryKind::File, false) => format!("{tests}/{stem}.rs"),
        (EntryKind::Directory, false) => format!("{tests}/{stem}/"),
        (EntryKind::File, true) => format!("{tests}.rs"),
        (EntryKind::Directory, true) => format!("{tests}/"),
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_support::TempRoot;
    use super::*;
    use std::fs;

    #[test]
    fn names_where_test_files_and_directories_go() {
        use EntryKind::{Directory, File};
        for (relative, kind, expected) in [
            (
                "src/storage/catalog_tests.rs",
                File,
                Some("src/storage/tests/catalog.rs"),
            ),
            (
                "src/storage/resumable_http_tests",
                Directory,
                Some("src/storage/tests/resumable_http/"),
            ),
            (
                "src/storage/catalog/appendable/tests/owner_tests.rs",
                File,
                Some("src/storage/catalog/appendable/tests/owner.rs"),
            ),
            (
                "src/storage/catalog/tests/memory/extra_tests.rs",
                File,
                Some("src/storage/catalog/tests/memory/extra.rs"),
            ),
            (
                "src/storage/tests/resumable_http/more_tests",
                Directory,
                Some("src/storage/tests/resumable_http/more/"),
            ),
            ("src/storage/_tests.rs", File, Some("src/storage/tests.rs")),
            ("src/storage/_tests", Directory, Some("src/storage/tests/")),
            ("src/server.rs", File, None),
            ("src/server/tests.rs", File, None),
            ("src/server/tests", Directory, None),
            ("src/server/tests/protocol.rs", File, None),
            ("src/contests.rs", File, None),
            ("src/json/error/golden_tests.txt", File, None),
            ("src/json/error/golden_tests", File, None),
            ("src/json/error/golden_tests.rs", Directory, None),
        ] {
            assert_eq!(target(relative, kind).as_deref(), expected, "{relative}");
        }
    }

    #[test]
    fn reports_each_test_file_and_directory_in_the_tree() {
        let root = TempRoot::new();
        for directory in [
            "src/storage/tests",
            "src/storage/stray_tests",
            "src/json/golden_tests",
        ] {
            fs::create_dir_all(root.path().join(directory)).unwrap();
        }
        for file in [
            "src/storage/mod.rs",
            "src/storage/tests.rs",
            "src/storage/tests/catalog.rs",
            "src/storage/object_tests.rs",
            "src/json/golden_tests/responses.txt",
        ] {
            fs::write(root.path().join(file), "").unwrap();
        }
        assert_eq!(
            check(root.path()),
            Ok(vec![
                "layout::test_files: src/json/golden_tests/ is outside the test layout; \
                 move it to src/json/tests/golden/"
                    .to_owned(),
                "layout::test_files: src/storage/object_tests.rs is outside the test layout; \
                 move it to src/storage/tests/object.rs"
                    .to_owned(),
                "layout::test_files: src/storage/stray_tests/ is outside the test layout; \
                 move it to src/storage/tests/stray/"
                    .to_owned(),
            ])
        );
    }
}
