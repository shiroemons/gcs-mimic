#![deny(clippy::unwrap_used, clippy::expect_used)]

//! Versioned bucket initialization with complete validation before create-missing.

use crate::{
    auth::{Policy, valid_project_id},
    bucket::{BucketRecord, Location, resource::parse_insert},
    cause::MemoryBudget,
    clock::Clock,
    config::{
        DocumentKind, DocumentSource, Form, Setting,
        buckets_document::{ENTRY_LIMIT, ParsedDocument, json_value, parse_document, read_file},
    },
    diagnostics::{DiagnosticSource, Diagnostics},
    profile::CompatProfile,
    storage::{
        Catalog,
        admin::{
            AdminError, Origin,
            initialization::{InitTarget, Initialization},
        },
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::{collections::BTreeMap, num::NonZeroUsize, sync::Arc, time::SystemTime};

mod check;
mod collected;
use check::{
    array, check_shape, check_values, closed, duplicates, error, members, path, project, value,
};
use collected::{Collected, Reason, inspected_entries};
pub(crate) mod generate;
mod plan;
mod policy;
mod written;

use written::{Member, Written};

#[derive(Debug, thiserror::Error)]
#[error(
    "Encoded native resource exceeds 16 MiB; reduce it to at most 16,777,216 bytes after removing project."
)]
struct ResourceSizeError;

fn check_resource_size(bytes: &[u8]) -> Result<(), ResourceSizeError> {
    if bytes.len() > ENTRY_LIMIT {
        Err(ResourceSizeError)
    } else {
        Ok(())
    }
}

// Conversion follows collecting native validation, preserving API semantics for null/defaults.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(rename = "version")]
    _version: u64,
    #[serde(rename = "project")]
    _project: Option<String>,
    #[serde(rename = "buckets")]
    _buckets: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Entry {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    storage_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    labels: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cors: Option<Vec<Cors>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    versioning: Option<Versioning>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_event_based_hold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    iam_configuration: Option<IamConfiguration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    soft_delete_policy: Option<SoftDeletePolicy>,
    /// Not a bucket resource member, so the encoded resource that the insert parser reads leaves
    /// it out; the catalog stores it as the bucket's policy instead.
    #[serde(skip_serializing)]
    iam_policy: Option<policy::IamPolicy>,
}

impl Entry {
    /// The members this entry sets. A null member sets nothing, and neither does an empty
    /// location, which selects the default one, nor a nested object without its setting.
    fn written(&self) -> Written {
        [
            (
                Member::Location,
                self.location
                    .as_deref()
                    .is_some_and(|location| !location.is_empty()),
            ),
            (Member::StorageClass, self.storage_class.is_some()),
            (Member::Labels, self.labels.is_some()),
            (Member::Cors, self.cors.is_some()),
            (
                Member::Versioning,
                self.versioning
                    .as_ref()
                    .is_some_and(|versioning| versioning.enabled.is_some()),
            ),
            (
                Member::DefaultEventBasedHold,
                self.default_event_based_hold.is_some(),
            ),
            (
                Member::PublicAccessPrevention,
                self.iam_configuration
                    .as_ref()
                    .is_some_and(|iam| iam.public_access_prevention.is_some()),
            ),
            (
                Member::SoftDeletePolicy,
                self.soft_delete_policy
                    .as_ref()
                    .is_some_and(|policy| policy.retention_duration_seconds.is_some()),
            ),
            (Member::IamPolicy, self.iam_policy.is_some()),
        ]
        .into_iter()
        .filter_map(|(member, written)| written.then_some(member))
        .collect()
    }
}

/// Only the writable field: `effectiveTime` is output-only and has no meaning in a definition.
/// The value stays untyped so `bucket::resource::parse_insert` applies the same validation as a
/// JSON API insert.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SoftDeletePolicy {
    #[serde(skip_serializing_if = "Option::is_none")]
    retention_duration_seconds: Option<Value>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Versioning {
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct IamConfiguration {
    #[serde(skip_serializing_if = "Option::is_none")]
    public_access_prevention: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Cors {
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_header: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_age_seconds: Option<i32>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub(crate) enum InitOutcome {
    Disabled,
    Applied {
        created: usize,
        existing: usize,
        project_mismatches: usize,
        /// Existing buckets that still differ in a member their entry writes: in create mode one
        /// whose entry changed since it was recorded, in reconcile mode one whose location differs.
        unapplied: usize,
        /// Existing buckets that reconcile mode changed.
        reconciled: usize,
    },
}

/// One validated entry: the bucket an insert would create, the policy it starts with, and the
/// members the entry writes.
#[derive(Debug)]
pub(crate) struct InitEntry {
    pub(crate) record: BucketRecord,
    pub(crate) policy: Option<Policy>,
    pub(crate) written: Written,
}

/// What startup initialization applied, and the document it read. A reset to the startup state
/// re-applies this document instead of reading a file that may have changed since startup, so
/// the server keeps it in its configuration when local administration is enabled.
pub(crate) struct Initialized {
    pub(crate) outcome: InitOutcome,
    pub(crate) document: Option<ParsedDocument>,
}

/// One read of the configured document, validated and checked against the catalog's rules.
struct Read {
    document: ParsedDocument,
    targets: Vec<InitTarget>,
    prepared: Vec<plan::Prepared>,
    setting: Setting,
}

async fn read(
    source: DocumentSource,
    config: &crate::config::Config,
    clock: Arc<dyn Clock>,
) -> Result<Read, Diagnostics> {
    let setting = DocumentKind::Buckets.setting(source.form());
    let project = config.seed_project().to_owned();
    let default_location = config.default_location();
    let bucket_limit = config.max_buckets_per_batch();
    let (document, entries) = crate::task::run_blocking("bucket-initializer", move || {
        // Parsing first keeps the bytes, which loading the parse validates without a second read.
        let document = parse_document(&source, bucket_limit)?;
        let entries = load(
            &DocumentSource::Parsed(document.clone()),
            &project,
            clock.as_ref(),
            default_location,
            bucket_limit,
        )?;
        Ok::<_, Diagnostics>((document, entries))
    })
    .await
    .map_err(|_| {
        Diagnostics::error(
            DiagnosticSource::Initializer,
            setting.as_str(),
            "Cannot finish reading bucket initialization; inspect local resources and restart.",
        )
    })??;
    let (targets, prepared) =
        plan::prepare(entries).map_err(|error| initialization_failure(&error, setting))?;
    Ok(Read {
        document,
        targets,
        prepared,
        setting,
    })
}

/// Validate once, then publish missing buckets through local administrative authority.
pub(crate) async fn apply(
    catalog: &Catalog,
    config: &crate::config::Config,
    clock: Arc<dyn Clock>,
) -> Result<Initialized, Diagnostics> {
    let Some(source) = config.buckets().cloned() else {
        return Ok(Initialized {
            outcome: InitOutcome::Disabled,
            document: None,
        });
    };
    let Read {
        document,
        targets,
        prepared,
        setting,
    } = read(source, config, clock).await?;
    let (bucket_limit, mode) = (config.max_buckets_per_batch(), config.buckets_mode());
    let report = catalog
        .admin(Origin::BucketInit)
        .initialize_buckets(targets, move |observed| {
            plan::plan(prepared, observed, bucket_limit, mode)
        })
        .await
        .map_err(|error| match error {
            plan::PlanError::Admin(error) => initialization_failure(&error, setting),
            plan::PlanError::Rejected(diagnostics) => diagnostics,
        })?;
    report
        .warnings
        .write(std::io::stderr().lock())
        .map_err(|error| Diagnostics::startup_failure(&error))?;
    Ok(Initialized {
        outcome: report.outcome(),
        document: Some(document),
    })
}

/// Plans the configured document again for a reset to the startup state, which applies it in
/// the transaction that clears the catalog. The server configuration holds the document startup
/// read, so this validates those bytes rather than a file that may have changed.
pub(crate) async fn restoration(
    catalog: &Catalog,
    config: &crate::config::Config,
    clock: Arc<dyn Clock>,
) -> Result<Option<Initialization>, Diagnostics> {
    let Some(source) = config.buckets().cloned() else {
        return Ok(None);
    };
    let Read {
        targets,
        prepared,
        setting,
        ..
    } = read(source, config, clock).await?;
    let (bucket_limit, mode) = (config.max_buckets_per_batch(), config.buckets_mode());
    let plan = move |observed| {
        // The cleared catalog has no bucket to keep or reconcile, so the warnings a startup
        // reports about existing buckets cannot arise.
        plan::plan(prepared, observed, bucket_limit, mode)
            .map(|(planned, _)| planned)
            .map_err(|error| match error {
                plan::PlanError::Admin(error) => error,
                // Startup accepted this document, so only state that a reset keeps, such as a
                // project's public access prevention, can refuse it now.
                plan::PlanError::Rejected(diagnostics) => {
                    AdminError::Invalid(diagnostics.to_string())
                }
            })
    };
    Initialization::new(&catalog.admin(Origin::BucketInit), targets, plan)
        .map(Some)
        .map_err(|error| initialization_failure(&error, setting))
}

/// `setting` is the one that supplied the document, which the diagnostic names.
fn initialization_failure(error: &AdminError, setting: Setting) -> Diagnostics {
    let reason = match error {
        // Each store names its own remedy: a disk has no RAM budget, and RAM no data directory.
        AdminError::DiskFull(cause) => match cause.memory_budget() {
            None => "disk full; free space in the data directory",
            Some(MemoryBudget::Catalog) => {
                "memory catalog full; restart with a larger memory_catalog_max_bytes"
            }
            Some(MemoryBudget::Blobs) => {
                "memory object budget full; restart with a larger memory_max_bytes"
            }
        },
        AdminError::Busy { .. } => "administrative admission timed out",
        AdminError::Closed => "catalog closed",
        AdminError::Corrupt(_) => "catalog corrupt",
        AdminError::Io(_) => "storage I/O failure",
        AdminError::Invalid(_) => "invalid bucket definition",
        AdminError::Precondition
        | AdminError::Hold
        | AdminError::SeedProjectMismatch
        | AdminError::SeedMetadataBudget { .. }
        | AdminError::SourceChanged { .. }
        | AdminError::NotFound
        | AdminError::Checksum
        | AdminError::TooLarge
        | AdminError::Forbidden
        | AdminError::BodyAborted(_)
        | AdminError::Backend(_) => "catalog operation failed",
    };
    Diagnostics::error(
        DiagnosticSource::Initializer,
        setting.as_str(),
        format!(
            "Cannot initialize buckets ({reason}); inspect the native catalog and available disk space, then restart to retry create-missing."
        ),
    )
}

/// Reads the document that `source` names, then validates it with [`parse`]. A file must be a
/// regular file; a relative path uses the process working directory.
pub(crate) fn load(
    source: &DocumentSource,
    seed_project: &str,
    clock: &dyn Clock,
    default_location: Location,
    bucket_limit: Option<NonZeroUsize>,
) -> Result<Vec<InitEntry>, Diagnostics> {
    let check = |bytes: &[u8]| {
        parse(
            bytes,
            source.form(),
            seed_project,
            clock,
            default_location,
            bucket_limit,
        )
    };
    match source {
        DocumentSource::File(path) => check(&read_file(path, bucket_limit)?),
        DocumentSource::Inline(text) => check(text.as_bytes()),
        // Configuration already read the document and parsed it as one JSON value.
        DocumentSource::Parsed(document) => validate(
            document.bytes(),
            document.form(),
            seed_project,
            clock,
            default_location,
            bucket_limit,
        ),
    }
}

/// Validate the entire document before returning any records, always using native semantics.
/// `form` names the setting that supplied it in document-level diagnostics.
pub(crate) fn parse(
    bytes: &[u8],
    form: Form,
    seed_project: &str,
    clock: &dyn Clock,
    default_location: Location,
    bucket_limit: Option<NonZeroUsize>,
) -> Result<Vec<InitEntry>, Diagnostics> {
    json_value(bytes, form, bucket_limit)?;
    validate(
        bytes,
        form,
        seed_project,
        clock,
        default_location,
        bucket_limit,
    )
}

/// [`parse`] after [`json_value`] accepted `bytes`: the document's shape, every entry and the
/// records the initializer applies.
fn validate(
    bytes: &[u8],
    form: Form,
    seed_project: &str,
    clock: &dyn Clock,
    default_location: Location,
    bucket_limit: Option<NonZeroUsize>,
) -> Result<Vec<InitEntry>, Diagnostics> {
    let setting = DocumentKind::Buckets.setting(form).as_str();
    let failure = |key, fix| Diagnostics::error(DiagnosticSource::Initializer, key, fix);
    let raw: &RawValue = serde_json::from_slice(bytes).map_err(|_| {
        failure(
            setting,
            "Provide one valid JSON document, for example {\"version\":1,\"buckets\":[]}.",
        )
    })?;
    let Some(root) = members(raw) else {
        return Err(failure(
            "$",
            "Expected an object; use {\"version\":1,\"buckets\":[]}.",
        ));
    };
    let mut diagnostics = Collected::new(bucket_limit);
    duplicates(raw, "", bucket_limit, &mut diagnostics);
    closed::<Document>(&root, "", &mut diagnostics);
    let find = |name: &str| {
        root.0
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, raw)| *raw)
    };
    let version_valid = find("version").is_some_and(|raw| raw.get() == "1");
    for (_, raw) in root.0.iter().filter(|(key, _)| key == "version") {
        if raw.get() != "1" {
            error(
                &mut diagnostics,
                Reason::Shape,
                "version",
                "Unsupported version; use the integer token \"version\":1.",
            );
        }
    }
    if find("version").is_none() {
        error(
            &mut diagnostics,
            Reason::Shape,
            "version",
            "Missing version; add \"version\":1.",
        );
    }
    for (_, raw) in root.0.iter().filter(|(key, _)| key == "project") {
        project(raw, "project", &mut diagnostics)?;
    }
    if !valid_project_id(seed_project) {
        error(
            &mut diagnostics,
            Reason::Project,
            "seed_project",
            "Invalid inherited project; set seed_project to local-project.",
        );
    }
    if find("buckets").is_none() {
        error(
            &mut diagnostics,
            Reason::Shape,
            "buckets",
            "Missing buckets array; use \"buckets\":[].",
        );
    }
    let now = clock.now();
    let mut names = BTreeMap::new();
    let mut checked = Vec::new();
    for (_, raw) in root.0.iter().filter(|(key, _)| key == "buckets") {
        let Some(entries) = array(raw) else {
            error(
                &mut diagnostics,
                Reason::Shape,
                "buckets",
                "Expected an array; use \"buckets\":[{\"name\":\"example-bucket\"}].",
            );
            continue;
        };
        let inspected = inspected_entries(bucket_limit, entries.len());
        if inspected < entries.len() {
            error(
                &mut diagnostics,
                Reason::Limit,
                "buckets",
                format!(
                    "Too many buckets; keep at most {inspected} entries or raise max_buckets_per_batch. Remaining {} entries were not inspected.",
                    entries.len() - inspected
                ),
            );
        }
        if !version_valid {
            continue;
        }
        for (index, raw) in entries.iter().take(inspected).enumerate() {
            if let Some(entry) = check_entry(raw, index, now, &mut names, &mut diagnostics)? {
                checked.push(entry);
            }
        }
    }
    if diagnostics.is_err() {
        return Err(diagnostics.finish());
    }
    let inherited = find("project")
        .map(value)
        .transpose()?
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| seed_project.to_owned());
    records(checked, &inherited, now, default_location, diagnostics)
}

struct CheckedEntry {
    index: usize,
    project: Option<String>,
    resource: Value,
}

/// Checks one bucket entry, recording the first index that uses each bucket name.
fn check_entry(
    raw: &RawValue,
    index: usize,
    now: SystemTime,
    names: &mut BTreeMap<String, usize>,
    diagnostics: &mut Collected,
) -> Result<Option<CheckedEntry>, Diagnostics> {
    let key = format!("buckets[{index}]");
    let raw_oversized = raw.get().len() > ENTRY_LIMIT;
    if raw_oversized {
        error(
            diagnostics,
            Reason::Limit,
            &key,
            "Entry exceeds 16 MiB; reduce its original JSON span, including project and whitespace, to at most 16,777,216 bytes.",
        );
    }
    let Some(fields) = members(raw) else {
        error(
            diagnostics,
            Reason::Shape,
            &key,
            "Expected a bucket object; use {\"name\":\"example-bucket\"}.",
        );
        return Ok(None);
    };
    let mut resource = value(raw)?;
    for (_, raw) in fields.0.iter().filter(|(field, _)| field == "name") {
        if let Some(name) = value(raw)?.as_str() {
            if let Some(first) = names.get(name) {
                if *first != index {
                    error(
                        diagnostics,
                        Reason::Duplicate,
                        path(&key, "name"),
                        format!(
                            "Duplicate bucket name; first used by buckets[{first}].name. Use a different name, for example example-bucket-other."
                        ),
                    );
                }
            } else {
                names.insert(name.to_owned(), index);
            }
        }
    }
    let project = resource
        .as_object_mut()
        .and_then(|object| object.shift_remove("project"))
        .and_then(|value| value.as_str().map(str::to_owned));
    let encoded = resource.to_string();
    let encoded_limit = check_resource_size(encoded.as_bytes());
    let encoded_oversized = encoded_limit.is_err();
    if let Err(fix) = encoded_limit {
        error(diagnostics, Reason::Limit, &key, fix.to_string());
    }
    check_shape(&fields, &key, diagnostics)?;
    // Oversized entries are reported once; decoding their values would only add noise.
    if !raw_oversized && !encoded_oversized {
        check_values(&fields, &key, now, diagnostics)?;
    }
    Ok(Some(CheckedEntry {
        index,
        project,
        resource,
    }))
}

/// Builds the bucket records of a document whose entries all passed validation.
fn records(
    entries: Vec<CheckedEntry>,
    inherited: &str,
    now: SystemTime,
    default_location: Location,
    mut diagnostics: Collected,
) -> Result<Vec<InitEntry>, Diagnostics> {
    let failure = |key, fix| Diagnostics::error(DiagnosticSource::Initializer, key, fix);
    let mut records = Vec::with_capacity(entries.len());
    for entry in entries {
        let index = entry.index;
        let project = entry.project.unwrap_or_else(|| inherited.to_owned());
        let mut entry: Entry = serde_json::from_value(entry.resource).map_err(|_| {
            failure(
                "$",
                "Invalid initializer schema; use version 1 with native bucket resources.",
            )
        })?;
        let written = entry.written();
        if entry.location.as_deref() == Some("") {
            entry.location = None;
        }
        let policy = entry
            .iam_policy
            .take()
            .map(|policy| policy.into_policy(&format!("buckets[{index}].iamPolicy")))
            .transpose()?;
        let value = serde_json::to_value(&entry).map_err(|_| {
            failure(
                "$",
                "Cannot encode bucket resource; use supported native settings.",
            )
        })?;
        // The limit counts the compact JSON rendering of the entry.
        if let Err(fix) = check_resource_size(value.to_string().as_bytes()) {
            error(
                &mut diagnostics,
                Reason::Limit,
                format!("buckets[{index}]"),
                fix.to_string(),
            );
            continue;
        }
        let parsed = value
            .as_object()
            .map(|body| parse_insert(body, &project, now, CompatProfile::Native, default_location));
        match parsed {
            Some(Ok(record)) => records.push(InitEntry {
                record,
                policy,
                written,
            }),
            Some(Err(_)) | None => error(
                &mut diagnostics,
                Reason::Native,
                format!("buckets[{index}]"),
                "Invalid native bucket resource; use supported native settings, for example {\"name\":\"example-bucket\"}.",
            ),
        }
    }
    if diagnostics.is_err() {
        Err(diagnostics.finish())
    } else {
        Ok(records)
    }
}

#[cfg(test)]
mod tests {

    use super::check::distance;
    use super::check::schema_fields;
    use super::collected::{
        ARRAY_DIAGNOSTIC_LIMIT, DIAGNOSTIC_BYTES_LIMIT, DIAGNOSTIC_LIMIT, FULLY_LISTED_BUCKETS,
        Priority, RECORD_BYTES_LIMIT, Retained, RetentionLimit, RootKey, diagnostic_bytes,
        group_digest, retain,
    };
    use super::*;
    use crate::clock::ManualClock;
    use crate::config::buckets_document::{
        FILE_BYTES_PER_BUCKET, FILE_LIMIT, UNLIMITED_FILE_LIMIT, file_limit, file_limit_fix,
    };
    use crate::diagnostics::Diagnostic;
    use crate::diagnostics::test_support::has;
    use crate::json::parse_insert_with_profile;
    use proptest::prelude::*;
    use serde::de::DeserializeOwned;
    use serde_json::json;
    use std::collections::BTreeSet;
    use std::{
        fs,
        path::Path,
        time::{Duration, UNIX_EPOCH},
    };

    #[test]
    fn root_key_spellings_are_exact() {
        for (spelling, key) in [
            ("version", RootKey::Version),
            ("project", RootKey::Project),
            ("buckets", RootKey::Buckets),
            ("seed_project", RootKey::SeedProject),
        ] {
            assert!(RootKey::parse(spelling) == Some(key), "{spelling}");
        }
        for rejected in ["Version", "bucket", "seedProject", "project "] {
            assert!(RootKey::parse(rejected).is_none(), "{rejected}");
        }
    }

    /// Labels of the form `"label123456":1e9`, which fit an entry as written and pass its limit
    /// once encoded: each takes 18 bytes as written and 27 with the number expanded.
    const EXPANDING_LABELS: usize = 800_000;

    fn fixture_time() -> SystemTime {
        UNIX_EPOCH + Duration::from_micros(1_700_000_000_123_456)
    }

    fn fixed_clock() -> ManualClock {
        ManualClock::new(fixture_time())
    }

    /// Most cases here check a limit an operator named, so they name one.
    const LIMIT: usize = 1000;

    fn named(limit: usize) -> Option<NonZeroUsize> {
        NonZeroUsize::new(limit)
    }

    fn records(
        entries: Result<Vec<InitEntry>, Diagnostics>,
    ) -> Result<Vec<BucketRecord>, Diagnostics> {
        entries.map(|entries| entries.into_iter().map(|entry| entry.record).collect())
    }

    fn parse(
        bytes: &[u8],
        seed_project: &str,
        clock: &dyn Clock,
        default_location: Location,
    ) -> Result<Vec<BucketRecord>, Diagnostics> {
        records(super::parse(
            bytes,
            Form::File,
            seed_project,
            clock,
            default_location,
            named(LIMIT),
        ))
    }

    fn file(path: &Path) -> DocumentSource {
        DocumentSource::File(path.to_owned())
    }

    fn load(
        path: &Path,
        seed_project: &str,
        clock: &dyn Clock,
        default_location: Location,
    ) -> Result<Vec<BucketRecord>, Diagnostics> {
        records(super::load(
            &file(path),
            seed_project,
            clock,
            default_location,
            named(LIMIT),
        ))
    }

    fn entries(document: &str) -> Result<Vec<InitEntry>, Diagnostics> {
        super::parse(
            document.as_bytes(),
            Form::File,
            "seed-project",
            &fixed_clock(),
            Location::US,
            named(LIMIT),
        )
    }

    fn parsed_with(
        document: &str,
        limit: Option<NonZeroUsize>,
    ) -> Result<Vec<BucketRecord>, Diagnostics> {
        records(super::parse(
            document.as_bytes(),
            Form::File,
            "seed-project",
            &fixed_clock(),
            Location::US,
            limit,
        ))
    }

    fn parsed_within(document: &str, limit: usize) -> Result<Vec<BucketRecord>, Diagnostics> {
        parsed_with(document, named(limit))
    }

    fn parsed(document: &str) -> Result<Vec<BucketRecord>, Diagnostics> {
        parsed_within(document, LIMIT)
    }

    fn rendered_bytes(errors: &Diagnostics) -> usize {
        let mut output = Vec::new();
        errors.write(&mut output).unwrap();
        output.len()
    }

    /// Every entry is valid unless `failing` says otherwise, and valid names stay unique.
    fn document_of(failing: impl Iterator<Item = bool>) -> String {
        let entries = failing
            .enumerate()
            .map(|(index, failing)| {
                if failing {
                    json!({"name":format!("bad name-{index}")})
                } else {
                    json!({"name":format!("bucket-{index:07}")})
                }
            })
            .collect::<Vec<_>>();
        json!({"version":1,"buckets":entries}).to_string()
    }

    fn keys(document: &str) -> Vec<String> {
        parsed(document)
            .unwrap_err()
            .errors
            .into_iter()
            .map(|error| error.key)
            .collect()
    }

    fn arbitrary_json() -> impl Strategy<Value = Value> {
        prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(|n| json!(n)),
            ".{0,24}".prop_map(Value::String)
        ]
        .prop_recursive(12, 256, 12, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..12).prop_map(Value::Array),
                prop::collection::btree_map(".{0,16}", inner, 0..12)
                    .prop_map(|fields| Value::Object(fields.into_iter().collect())),
            ]
        })
    }

    fn schema_values() -> BoxedStrategy<Value> {
        prop_oneof![
            arbitrary_json(),
            Just(json!(null)),
            Just(json!(1.0)),
            Just(json!("US")),
            Just(json!("STANDARD")),
            Just(json!([])),
            Just(json!({"enabled":true})),
            Just(json!({"publicAccessPrevention":"inherited"})),
            Just(json!({"env":"dev"})),
            Just(json!([{"origin":["https://example.invalid"],"method":["GET"]}])),
            Just(json!(i32::MIN)),
            Just(json!(i32::MAX)),
            Just(json!("inherited")),
            Just(json!("enforced")),
            Just(json!(["Content-Type"])),
            Just(json!(["GET"])),
            Just(json!(["https://example.invalid"]))
        ]
        .boxed()
    }

    fn schema_object<T: DeserializeOwned>() -> BoxedStrategy<Value> {
        prop::collection::btree_map(
            prop::sample::select(schema_fields::<T>().to_vec()),
            schema_values(),
            0..=schema_fields::<T>().len(),
        )
        .prop_map(|fields| {
            Value::Object(
                fields
                    .into_iter()
                    .map(|(key, value)| (key.into(), value))
                    .collect(),
            )
        })
        .boxed()
    }

    fn schema_resource() -> impl Strategy<Value = Value> {
        (
            schema_object::<Entry>(),
            prop::option::of(prop_oneof![
                schema_values(),
                prop::collection::vec(schema_object::<Cors>(), 0..4).prop_map(Value::Array)
            ]),
            prop::option::of(prop_oneof![schema_values(), schema_object::<Versioning>()]),
            prop::option::of(prop_oneof![
                schema_values(),
                schema_object::<IamConfiguration>()
            ]),
        )
            .prop_map(|(mut resource, cors, versioning, iam)| {
                let fields = resource.as_object_mut().unwrap();
                fields
                    .entry("name")
                    .or_insert_with(|| json!("example-bucket"));
                for (name, value) in [
                    ("cors", cors),
                    ("versioning", versioning),
                    ("iamConfiguration", iam),
                ] {
                    if let Some(value) = value {
                        fields.insert(name.into(), value);
                    }
                }
                resource
            })
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..4096)) {
            let result = parse(&bytes, "seed-project", &fixed_clock(), Location::US);
            if let Err(errors) = result {
                prop_assert!(errors.is_err());
                let mut output = Vec::new();
                errors.write(&mut output).unwrap();
                prop_assert!(output.len() <= DIAGNOSTIC_BYTES_LIMIT);
            }
        }

        #[test]
        fn arbitrary_bytes_never_panic_at_any_limit(
            bytes in prop::collection::vec(any::<u8>(), 0..4096),
            limit in prop_oneof![Just(0usize), Just(1), 1usize..=1_000_000, Just(1_000_000)],
        ) {
            if let Err(errors) = super::parse(&bytes, Form::Inline, "seed-project", &fixed_clock(), Location::US, named(limit)) {
                prop_assert!(errors.is_err());
                prop_assert!(rendered_bytes(&errors) <= DIAGNOSTIC_BYTES_LIMIT);
            }
        }

        #[test]
        fn arbitrary_json_shapes_and_depths_never_panic(value in arbitrary_json(), depth in 0..160usize) {
            let _ = parsed(&value.to_string());
            let nested = format!("{}{}{}", "[".repeat(depth), value, "]".repeat(depth));
            let _ = parsed(&nested);
        }

        #[test]
        fn successful_parses_preserve_input_count_names_and_order(names in prop::collection::btree_set("[a-fh-np-z1-9]{1,16}", 0..40)) {
            let expected: Vec<_> = names.into_iter().map(|name| format!("bucket-{name}")).collect();
            let document = json!({"version":1,"buckets":expected.iter().map(|name| json!({"name":name})).collect::<Vec<_>>()});
            let result = parsed(&document.to_string());
            prop_assert!(result.is_ok(), "{result:?}");
            let records = result.unwrap();
            prop_assert_eq!(records.iter().map(|record| &record.name).collect::<Vec<_>>(), expected.iter().collect::<Vec<_>>());
        }

        #[test]
        fn schema_shaped_inputs_keep_native_and_typed_conversion_consistent(resource in schema_resource()) {
            let document = json!({"version":1,"buckets":[resource]});
            match parsed(&document.to_string()) {
                Ok(records) => { prop_assert_eq!(records.len(), 1); prop_assert_eq!(records[0].name.as_str(), resource["name"].as_str().unwrap()); }
                Err(errors) => { prop_assert!(errors.errors.iter().all(|record| record.key != "$" || record.fix.starts_with("Omitted")), "{errors:?}"); }
            }
        }
    }

    proptest! {
        // Each case parses a whole document, so a few cases keep the suite fast.
        #![proptest_config(ProptestConfig::with_cases(16))]

        #[test]
        fn any_failure_pattern_at_any_limit_stays_within_the_diagnostic_bounds(
            failing in prop::collection::vec(any::<bool>(), 0..3000),
            limit in prop_oneof![Just(0usize), 1usize..3000, Just(1_000_000)],
        ) {
            let document = document_of(failing.iter().copied());
            let result = parsed_within(&document, limit);
            let within = limit == 0 || failing.len() <= limit;
            let expect_success = within && !failing.iter().any(|failing| *failing);
            prop_assert_eq!(result.is_ok(), expect_success);
            if let Err(errors) = result {
                prop_assert!(errors.errors.len() <= DIAGNOSTIC_LIMIT);
                prop_assert!(rendered_bytes(&errors) <= DIAGNOSTIC_BYTES_LIMIT);
            }
        }
    }

    #[test]
    fn diagnostics_are_bounded_with_an_exact_omitted_count() {
        let values = vec!["1"; 32_700].join(",");
        let entries = (0..15)
            .map(|index| {
                format!(r#"{{"name":"bucket-{index:04}","cors":[{{"origin":[{values}]}}]}}"#)
            })
            .collect::<Vec<_>>()
            .join(",");
        let document = format!(r#"{{"version":1,"buckets":[{entries}]}}"#);
        assert!(document.len() <= FILE_LIMIT);
        let errors = parsed(&document).unwrap_err();
        assert!(errors.errors.len() <= DIAGNOSTIC_LIMIT);
        let kept = errors.errors.len() - 1;
        let omitted = 32_700 * 15 - kept;
        assert!(
            errors
                .errors
                .last()
                .unwrap()
                .fix
                .contains(&format!("Omitted {omitted} additional diagnostics"))
        );
        let mut output = Vec::new();
        errors.write(&mut output).unwrap();
        assert!(output.len() <= DIAGNOSTIC_BYTES_LIMIT);
        let retained = errors
            .errors
            .iter()
            .map(|record| {
                record.key.capacity() + record.fix.capacity() + std::mem::size_of::<Diagnostic>()
            })
            .sum::<usize>();
        assert!(
            retained
                <= 2 * DIAGNOSTIC_BYTES_LIMIT
                    + DIAGNOSTIC_LIMIT * std::mem::size_of::<Diagnostic>()
        );
        let long_key = "z".repeat(DIAGNOSTIC_BYTES_LIMIT);
        let errors =
            parsed(&json!({"version":1,"buckets":[],long_key:null}).to_string()).unwrap_err();
        assert_eq!(errors.errors.len(), 1);
        assert!(errors.errors[0].fix.contains("Field path shortened"));
        assert!(diagnostic_bytes(&errors.errors[0]) <= RECORD_BYTES_LIMIT);
    }

    #[test]
    fn diagnostic_noise_preserves_other_entries_and_document_failures() {
        let document = json!({"version":1,"extraRoot":true,"buckets":[
            {"name":"first-bucket","cors":[{"origin":vec![1;300]}]},
            {"name":"second-bucket","storageClas":"secret"},
            {"name":"third-bucket","lifecycle":{"rule":[]}}
        ]});
        let errors = parsed(&document.to_string()).unwrap_err();
        assert_eq!(
            errors
                .errors
                .iter()
                .filter(|record| record.key.starts_with("buckets[0].cors[0].origin["))
                .count(),
            ARRAY_DIAGNOSTIC_LIMIT
        );
        for key in [
            "extraRoot",
            "buckets[1].storageClas",
            "buckets[2].lifecycle",
        ] {
            assert!(
                errors.errors.iter().any(|record| record.key == key),
                "{key}"
            );
        }
        assert!(
            errors
                .errors
                .last()
                .unwrap()
                .fix
                .contains("Omitted 296 additional diagnostics")
        );
        let fields = (0..300)
            .map(|index| (format!("unknown{index}"), json!(true)))
            .chain([("name".into(), json!("first-bucket"))])
            .collect::<serde_json::Map<_, _>>();
        let document = json!({"version":1,"buckets":[fields,{"name":"second-bucket","storageClas":null},{"name":"third-bucket","lifecycle":null}]});
        let errors = parsed(&document.to_string()).unwrap_err();
        assert!(
            errors
                .errors
                .iter()
                .any(|record| record.key == "buckets[1].storageClas")
        );
        assert!(
            errors
                .errors
                .iter()
                .any(|record| record.key == "buckets[2].lifecycle")
        );
        let noise = vec!["\"noise\":1"; 300].join(",");
        let errors = parsed(&format!(
            r#"{{{noise},"version":1,"version":2,"buckets":null}}"#
        ))
        .unwrap_err();
        has(&errors, "version", "Unsupported version");
        has(&errors, "buckets", "Expected an array");
        let mut rendered = Vec::new();
        errors.write(&mut rendered).unwrap();
        assert!(rendered.len() <= DIAGNOSTIC_BYTES_LIMIT);
    }

    #[test]
    fn generalized_detail_groups_preserve_fields_after_rule_and_member_noise() {
        for rules in [vec![json!(1); 300], vec![json!({"x":1}); 300]] {
            let errors = parsed(&json!({"version":1,"buckets":[{"name":"example-bucket","cors":rules,"location":1}]}).to_string()).unwrap_err();
            assert_eq!(
                errors
                    .errors
                    .iter()
                    .filter(|record| record.key.starts_with("buckets[0].cors["))
                    .count(),
                ARRAY_DIAGNOSTIC_LIMIT
            );
            assert!(
                errors
                    .errors
                    .iter()
                    .any(|record| record.key == "buckets[0].location")
            );
        }
        let repeated = vec!["\"origin\":[]"; 300].join(",");
        let errors = parsed(&format!(r#"{{"version":1,"buckets":[{{"name":"example-bucket","cors":[{{{repeated}}}],"location":1}}]}}"#)).unwrap_err();
        assert_eq!(
            errors
                .errors
                .iter()
                .filter(|record| record.key == "buckets[0].cors[0].origin")
                .count(),
            ARRAY_DIAGNOSTIC_LIMIT
        );
        assert!(
            errors
                .errors
                .iter()
                .any(|record| record.key == "buckets[0].location")
        );
        assert_eq!(
            group_digest("buckets[0].cors[12].x"),
            group_digest("buckets[0].cors[3].x")
        );
        assert_ne!(
            group_digest("buckets[0].cors[1].x"),
            group_digest("buckets[1].cors[1].x")
        );
        assert_ne!(
            group_digest(r#"buckets[0]["x[1]"]"#),
            group_digest(r#"buckets[0]["x[2]"]"#)
        );
    }

    #[test]
    fn shortened_first_errors_and_root_typo_advice_remain_visible() {
        let long_key = "z".repeat(3000);
        let errors = parsed(
            &json!({"version":1,"buckets":[{"name":"example-bucket",long_key:1,"location":1}]})
                .to_string(),
        )
        .unwrap_err();
        assert_eq!(errors.errors.len(), 2);
        let first = errors
            .errors
            .iter()
            .find(|record| record.fix.contains("Field path shortened"))
            .unwrap();
        assert!(first.key.starts_with("buckets[0]"));
        assert!(diagnostic_bytes(first) <= RECORD_BYTES_LIMIT);
        assert!(
            errors
                .errors
                .iter()
                .any(|record| record.key == "buckets[0].location")
        );
        let noise = vec!["\"noise\":1"; 40].join(",");
        let errors = parsed(&format!(r#"{{"version":1,{noise},"bucket":[]}}"#)).unwrap_err();
        has(&errors, "bucket", "use buckets,");
        assert!(errors.errors.iter().any(|record| record.key == "buckets"));
    }

    #[test]
    fn failed_retention_never_evicts_an_existing_diagnostic() {
        let record = |key, bytes, priority| Retained {
            diagnostic: Diagnostic::new(DiagnosticSource::Initializer, key, "fix"),
            bytes,
            priority,
            reason: Reason::Shape,
            group: [0; 32],
        };
        let mut records = vec![record("old", 9, Priority::Extra)];
        let mut bytes = 9;
        assert!(!retain(
            &mut records,
            &mut bytes,
            record("too-large", 11, Priority::Structural),
            RetentionLimit {
                records: 1,
                bytes: 10
            }
        ));
        assert_eq!(records[0].diagnostic.key, "old");
        assert_eq!(bytes, 9);
        records[0].priority = Priority::Structural;
        assert!(!retain(
            &mut records,
            &mut bytes,
            record("lower-priority", 2, Priority::FirstKey),
            RetentionLimit {
                records: 1,
                bytes: 10
            }
        ));
        assert_eq!(records[0].diagnostic.key, "old");
    }

    #[test]
    fn first_error_summaries_cover_all_entries_with_bounded_ranges() {
        for alternating in [false, true] {
            let entries = (0..FULLY_LISTED_BUCKETS).map(|index| json!({"name":if !alternating || index % 2 == 0 { format!("bad name-{index}") } else { format!("bucket-{index:04}") }})).collect::<Vec<_>>();
            let errors = parsed(&json!({"version":1,"buckets":entries}).to_string()).unwrap_err();
            let summary = &errors.errors.last().unwrap().fix;
            if alternating {
                assert!(summary.contains("buckets[478]"));
                assert!(summary.contains("buckets[998]"));
                assert!(summary.contains("native-value=500"));
            } else {
                assert!(summary.contains("buckets[239..999]"));
                assert!(summary.contains("native-value=1000"));
            }
            assert!(!summary.contains("more ranges"), "{summary}");
            assert!(errors.errors.len() <= DIAGNOSTIC_LIMIT);
            assert!(rendered_bytes(&errors) <= DIAGNOSTIC_BYTES_LIMIT);
        }
    }

    /// Alternating failures make one range per failing entry: without a byte limit on the list,
    /// this summary alone would be about 400 KiB against a 64 KiB budget for the whole report.
    #[test]
    fn a_raised_limit_shortens_the_summary_and_counts_the_ranges_it_left_out() {
        const COUNT: usize = 40_000;
        let document = document_of((0..COUNT).map(|index| index % 2 == 0));
        let errors = parsed_within(&document, COUNT).unwrap_err();
        assert!(errors.errors.len() <= DIAGNOSTIC_LIMIT);
        assert!(rendered_bytes(&errors) <= DIAGNOSTIC_BYTES_LIMIT);
        let summary = &errors.errors.last().unwrap().fix;
        assert!(summary.contains("native-value=20000"), "{summary}");
        let (ranges, rest) = summary
            .split_once(" more ranges; ")
            .expect("a list past the byte limit ends with a count");
        let (ranges, more) = ranges.rsplit_once(" and ").unwrap();
        let listed = ranges.matches("buckets[").count();
        let detailed = errors.errors.len() - 1;
        assert_eq!(
            listed + more.parse::<usize>().unwrap() + detailed,
            COUNT / 2
        );
        assert!(rest.starts_with("first-error reasons:"), "{summary}");
    }

    #[test]
    fn the_bucket_limit_is_inclusive_and_its_failure_names_the_setting() {
        for limit in [1, 2, LIMIT + 1, 5000] {
            let at_limit = document_of((0..limit).map(|_| false));
            assert_eq!(parsed_within(&at_limit, limit).unwrap().len(), limit);
            let past_limit = document_of((0..=limit).map(|_| false));
            let errors = parsed_within(&past_limit, limit).unwrap_err();
            assert_eq!(errors.errors.len(), 1, "{errors}");
            assert_eq!(errors.errors[0].key, "buckets");
            assert!(
                errors.errors[0]
                    .fix
                    .contains(&format!("at most {limit} entries")),
                "{errors}"
            );
            assert!(
                errors.errors[0].fix.contains("max_buckets_per_batch"),
                "{errors}"
            );
            assert!(
                errors.errors[0]
                    .fix
                    .contains("Remaining 1 entries were not inspected"),
                "{errors}"
            );
        }
    }

    #[test]
    fn no_bucket_limit_inspects_every_entry_up_to_the_file_limit() {
        let entries = (0..LIMIT + 1)
            .map(|index| json!({"name":format!("bucket-{index:04}")}))
            .collect::<Vec<_>>();
        let document = json!({"version":1,"buckets":entries}).to_string();
        assert_eq!(parsed_with(&document, None).unwrap().len(), LIMIT + 1);
        assert_eq!(file_limit(None), UNLIMITED_FILE_LIMIT);
        let fix = file_limit_fix(Form::File, None);
        assert!(fix.contains("buckets_file"), "{fix}");
        assert!(!fix.contains("max_buckets_per_batch"), "{fix}");
        let fix = file_limit_fix(Form::Inline, None);
        assert!(!fix.contains("buckets_file"), "{fix}");
        assert!(!fix.contains("max_buckets_per_batch"), "{fix}");
    }

    #[test]
    fn the_file_limit_follows_the_bucket_limit_and_never_shrinks_below_its_floor() {
        let file_limit = |limit| file_limit(named(limit));
        // The first bucket limit whose allowance passes the floor.
        let limit = FILE_LIMIT / FILE_BYTES_PER_BUCKET + 1;
        assert_eq!(file_limit(1), FILE_LIMIT);
        assert_eq!(file_limit(LIMIT), FILE_LIMIT);
        assert_eq!(file_limit(FILE_LIMIT / FILE_BYTES_PER_BUCKET), FILE_LIMIT);
        assert_eq!(file_limit(limit), limit * FILE_BYTES_PER_BUCKET);
        assert_eq!(file_limit(1_000_000), 1_000_000 * FILE_BYTES_PER_BUCKET);

        let directory = crate::test_support::TestDir::new();
        let path = directory.0.join("buckets.json");
        let empty = r#"{"version":1,"buckets":[]}"#;
        let fill = |extra: usize| {
            format!(
                "{empty}{}",
                " ".repeat(file_limit(limit) - empty.len() + extra)
            )
        };
        assert!(parsed_within(&fill(0), limit).is_ok());
        for failure in [
            parsed_within(&fill(1), limit).unwrap_err(),
            {
                fs::write(&path, fill(1)).unwrap();
                super::load(
                    &file(&path),
                    "seed-project",
                    &fixed_clock(),
                    Location::US,
                    named(limit),
                )
                .unwrap_err()
            },
            {
                fs::write(&path, fill(0)).unwrap();
                load(&path, "seed-project", &fixed_clock(), Location::US).unwrap_err()
            },
        ] {
            assert_eq!(failure.errors[0].key, "buckets_file");
            assert!(
                failure.errors[0].fix.contains("max_buckets_per_batch"),
                "{failure}"
            );
        }
        fs::write(&path, fill(0)).unwrap();
        assert!(
            super::load(
                &file(&path),
                "seed-project",
                &fixed_clock(),
                Location::US,
                named(limit)
            )
            .is_ok()
        );
        // Inline text is held to the same limit, and the fix names the inline setting.
        let inline = |extra| {
            super::load(
                &DocumentSource::Inline(fill(extra).into()),
                "seed-project",
                &fixed_clock(),
                Location::US,
                named(limit),
            )
        };
        assert!(inline(0).is_ok());
        let failure = inline(1).unwrap_err();
        assert_eq!(failure.errors[0].key, "buckets");
        assert!(
            failure.errors[0]
                .fix
                .starts_with("Bucket initialization document exceeds"),
            "{failure}"
        );
    }

    #[test]
    fn oversized_entries_keep_structural_and_duplicate_name_diagnostics() {
        let base = r#"{"name":"first-bucket","storageClas":"secret""#;
        let oversized = format!("{base}{}}}", " ".repeat(ENTRY_LIMIT));
        let document =
            format!(r#"{{"version":1,"buckets":[{oversized},{{"name":"first-bucket"}}]}}"#);
        let errors = parsed(&document).unwrap_err();
        for key in ["buckets[0]", "buckets[0].storageClas", "buckets[1].name"] {
            assert!(
                errors.errors.iter().any(|record| record.key == key),
                "{key}"
            );
        }
        let values = (0..EXPANDING_LABELS)
            .map(|index| format!(r#""label{index}":1e9"#))
            .collect::<Vec<_>>()
            .join(",");
        let document = format!(
            r#"{{"version":1,"buckets":[{{"name":"first-bucket","storageClas":null,"labels":{{{values}}}}}]}}"#
        );
        let errors = parsed(&document).unwrap_err();
        assert!(
            errors
                .errors
                .iter()
                .any(|record| record.key == "buckets[0].storageClas")
        );
        assert!(
            errors
                .errors
                .iter()
                .any(|record| record.fix.contains("Encoded native resource"))
        );
    }

    #[test]
    fn entries_after_the_count_limit_are_not_interpreted() {
        let mut entries = (0..LIMIT)
            .map(|index| json!({"name":format!("bucket-{index:04}")}))
            .collect::<Vec<_>>();
        entries.push(json!({"unknown":true}));
        let errors = parsed(&json!({"version":1,"buckets":entries}).to_string()).unwrap_err();
        assert_eq!(errors.errors.len(), 1);
        assert_eq!(errors.errors[0].key, "buckets");
        assert!(
            errors.errors[0]
                .fix
                .contains("Remaining 1 entries were not inspected")
        );
    }

    #[test]
    fn native_settings_project_precedence_and_injected_microseconds() {
        let document = r#"{"version":1,"project":"file-project","buckets":[
            {"name":"first-bucket","project":"entry-project","location":"EU","storageClass":"NEARLINE",
             "labels":{"env":"dev"},"cors":[{"origin":["https://example.invalid"],"method":["GET"],"responseHeader":["Content-Type"],"maxAgeSeconds":3600}],
             "versioning":{"enabled":true},"defaultEventBasedHold":true,"iamConfiguration":{"publicAccessPrevention":"enforced"}},
            {"name":"second-bucket"}]}"#;
        let records = parsed(document).unwrap();
        assert_eq!(records[0].project, "entry-project");
        assert_eq!(records[1].project, "file-project");
        assert_eq!(records[0].time_created, fixture_time());
        assert_eq!(records[0].updated, fixture_time());
        assert_eq!(records[0].metageneration, 1);
        assert_eq!(records[0].location.as_str(), "EU");
        assert_eq!(records[0].storage_class.as_str(), "NEARLINE");
        assert_eq!(records[0].labels["env"], "dev");
        assert_eq!(records[0].cors[0].max_age_seconds(), Some(3600));
        assert!(records[0].versioning.is_enabled());
        assert!(records[0].default_event_based_hold);
        assert_eq!(
            records[0].public_access_prevention,
            crate::bucket::PublicAccessPrevention::Enforced
        );
        let defaults = parsed(r#"{"version":1,"buckets":[{"name":"default-bucket","cors":null,"versioning":{},"iamConfiguration":{}}]}"#).unwrap();
        assert_eq!(defaults[0].project, "seed-project");
        assert_eq!(defaults[0].location.as_str(), "US");
        assert_eq!(defaults[0].storage_class.as_str(), "STANDARD");
        assert!(!defaults[0].versioning.is_enabled());
        assert!(!defaults[0].default_event_based_hold);
        assert_eq!(
            defaults[0].public_access_prevention,
            crate::bucket::PublicAccessPrevention::Inherited
        );
        assert!(parsed(r#"{"version":1,"buckets":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn initializer_location_normalizes_names_and_defaults() {
        let [asia, nam4] = ["ASIA", "NAM4"].map(|name| name.parse::<Location>().unwrap());
        let document = br#"{"version":1,"buckets":[{"name":"default-bucket"},{"name":"explicit-bucket","location":"EU"}]}"#;
        let records = parse(document, "seed-project", &fixed_clock(), asia).unwrap();
        assert_eq!(records[0].location.as_str(), "ASIA");
        assert_eq!(records[1].location.as_str(), "EU");
        for value in [json!(""), Value::Null] {
            let document =
                json!({"version":1,"buckets":[{"name":"example-bucket","location":value}]})
                    .to_string();
            assert_eq!(
                parse(document.as_bytes(), "seed-project", &fixed_clock(), nam4).unwrap()[0]
                    .location
                    .as_str(),
                "NAM4"
            );
        }
        for (value, kind) in [("asia-northeast1", "region"), ("eur4", "dual-region")] {
            let document =
                json!({"version":1,"buckets":[{"name":"example-bucket","location":value}]})
                    .to_string();
            let records = parse(
                document.as_bytes(),
                "seed-project",
                &fixed_clock(),
                Location::US,
            )
            .unwrap();
            assert_eq!(records[0].location.as_str(), value.to_ascii_uppercase());
            assert_eq!(records[0].location.kind().as_str(), kind);
        }
        for value in [json!("invalid"), json!("MARS-CENTRAL1"), json!(1)] {
            let document =
                json!({"version":1,"buckets":[{"name":"example-bucket","location":value}]})
                    .to_string();
            assert!(parse(document.as_bytes(), "seed-project", &fixed_clock(), asia).is_err());
        }
    }

    #[test]
    fn malformed_documents_versions_and_shapes_fail_without_parser_leaks() {
        for bytes in [
            b"\xff".as_slice(),
            b"\xef\xbb\xbf{}",
            b"",
            b"{} {}",
            b"{/* secret */}",
            b"{\"secret-token\":",
        ] {
            let errors = parse(bytes, "seed-project", &fixed_clock(), Location::US).unwrap_err();
            assert_eq!(errors.errors.len(), 1);
            assert_eq!(errors.errors[0].key, "buckets_file");
            assert!(!errors.to_string().contains("secret"));
            // The inline form names its own setting and never echoes the text either.
            if let Ok(text) = std::str::from_utf8(bytes) {
                let inline = DocumentSource::Inline(text.into());
                let errors = super::load(
                    &inline,
                    "seed-project",
                    &fixed_clock(),
                    Location::US,
                    named(LIMIT),
                )
                .unwrap_err();
                assert_eq!(errors.errors.len(), 1);
                assert_eq!(errors.errors[0].key, "buckets");
                assert!(!errors.to_string().contains("secret"));
                assert!(!errors.to_string().contains("file"), "{errors}");
            }
        }
        for document in ["null", "[]", "true", "1", "\"text\""] {
            assert_eq!(keys(document), ["$"]);
        }
        for version in ["null", "0", "2", "1.0", "1e0", "true", "\"1\"", "[]", "{}"] {
            let document = format!(r#"{{"version":{version},"buckets":[{{"secret":1}}]}}"#);
            assert_eq!(keys(&document), ["version"], "{version}");
        }
        assert_eq!(keys("{}"), ["version", "buckets"]);
        assert_eq!(keys(r#"{"version":1,"buckets":null}"#), ["buckets"]);
        assert_eq!(
            keys(r#"{"version":1,"buckets":[null,1,"name",[]]}"#),
            ["buckets[0]", "buckets[1]", "buckets[2]", "buckets[3]"]
        );
        let deep = format!("{}0{}", "[".repeat(130), "]".repeat(130));
        assert!(parsed(&deep).is_err());
    }

    #[test]
    fn inclusive_file_entry_and_count_limits_include_original_bytes() {
        let empty = r#"{"version":1,"buckets":[]}"#;
        let at_file = format!("{empty}{}", " ".repeat(FILE_LIMIT - empty.len()));
        assert!(parsed(&at_file).is_ok());
        assert_eq!(keys(&format!("{at_file} ")), ["buckets_file"]);
        for prefix in [
            r#"{"name":"example-bucket""#,
            r#"{"name":"example-bucket","project":"entry-project""#,
            r#"{"name":"ex\u0061mple-bucket""#,
        ] {
            let entry = format!("{prefix}{}}}", " ".repeat(ENTRY_LIMIT - prefix.len() - 1));
            assert_eq!(entry.len(), ENTRY_LIMIT);
            assert!(parsed(&format!(r#"{{"version":1,"buckets":[  {entry}  ]}}"#)).is_ok());
            assert_eq!(
                keys(&format!(
                    r#"{{"version":1,"buckets":[{prefix}{} }}]}}"#,
                    " ".repeat(ENTRY_LIMIT - prefix.len() - 1)
                )),
                ["buckets[0]"]
            );
        }
        for count in [1000, 1001] {
            let entries = (0..count)
                .map(|i| format!(r#"{{"name":"bucket-{i:04}"}}"#))
                .collect::<Vec<_>>()
                .join(",");
            let result = parsed(&format!(r#"{{"version":1,"buckets":[{entries}]}}"#));
            if count == 1000 {
                assert_eq!(result.unwrap().len(), count);
            } else {
                assert_eq!(result.unwrap_err().errors[0].key, "buckets");
            }
        }
    }

    #[test]
    fn encoded_resource_cannot_expand_past_the_native_body_limit() {
        let resource = json!({"name":"abc","cors":[{"origin":[""]}]}).to_string();
        let exact = resource.replacen(
            "[\"\"]",
            &format!("[\"{}\"]", "a".repeat(ENTRY_LIMIT - resource.len())),
            1,
        );
        assert_eq!(exact.len(), ENTRY_LIMIT);
        assert!(parsed(&format!(r#"{{"version":1,"buckets":[{exact}]}}"#)).is_ok());
        let base = r#"{"name":"abc","cors":[{"origin":[""],"maxAgeSeconds":1000}]}"#;
        let encoded_len = serde_json::from_str::<Value>(base)
            .unwrap()
            .to_string()
            .len();
        for extra in [0, 1] {
            let entry = base.replacen(
                "[\"\"]",
                &format!("[\"{}\"]", "a".repeat(ENTRY_LIMIT - encoded_len + extra)),
                1,
            );
            assert_eq!(
                serde_json::from_str::<Value>(&entry)
                    .unwrap()
                    .to_string()
                    .len(),
                ENTRY_LIMIT + extra
            );
            assert!(
                parse_insert_with_profile(
                    entry.as_bytes(),
                    "local-project",
                    fixture_time(),
                    CompatProfile::Native,
                    Location::US
                )
                .is_ok()
            );
            if extra == 0 {
                assert!(check_resource_size(entry.as_bytes()).is_ok());
                assert!(parsed(&format!(r#"{{"version":1,"buckets":[{entry}]}}"#)).is_ok());
            } else {
                assert_eq!(
                    check_resource_size(entry.as_bytes())
                        .unwrap_err()
                        .to_string(),
                    "Encoded native resource exceeds 16 MiB; reduce it to at most 16,777,216 bytes after removing project."
                );
            }
        }
        assert_eq!(
            keys(
                r#"{"version":1,"buckets":[{"name":"example-bucket","cors":[{"maxAgeSeconds":1e3}]}]}"#
            ),
            ["buckets[0].cors[0].maxAgeSeconds"]
        );
        let labels = (0..EXPANDING_LABELS)
            .map(|i| format!(r#""label{i}":1e9"#))
            .collect::<Vec<_>>()
            .join(",");
        let entry = format!(r#"{{"name":"example-bucket","labels":{{{labels}}}}}"#);
        assert!(entry.len() < ENTRY_LIMIT);
        assert!(
            serde_json::from_str::<Value>(&entry)
                .unwrap()
                .to_string()
                .len()
                > ENTRY_LIMIT
        );
        let errors = parsed(&format!(
            r#"{{"version":1,"buckets":[{entry},{{"name":"other-bucket","location":"invalid"}}]}}"#
        ))
        .unwrap_err();
        has(&errors, "buckets[0]", "Encoded");
        assert!(
            errors
                .errors
                .iter()
                .any(|error| error.key == "buckets[1].location")
        );
    }

    #[test]
    fn invalid_projects_do_not_hide_independent_native_errors() {
        let document = r#"{"version":1,"project":"secret bad","buckets":[
            {"name":"UPPERCASE","project":"entry-project","location":"secret-location","storageClass":"secret-class","labels":{"Bad":"bad","good":1},
             "cors":[{"origin":["bad origin","also bad"],"method":["bad method"],"responseHeader":["bad header"],"maxAgeSeconds":-1}],
             "versioning":{"enabled":1},"defaultEventBasedHold":null,"iamConfiguration":{"publicAccessPrevention":"secret-pap"}},
            {"name":"second-bucket","project":null,"location":"bad"}]}"#;
        let errors = parsed(document).unwrap_err();
        let paths: Vec<_> = errors
            .errors
            .iter()
            .map(|error| error.key.as_str())
            .collect();
        for expected in [
            "project",
            "buckets[0].name",
            "buckets[0].location",
            "buckets[0].storageClass",
            "buckets[0].labels.Bad",
            "buckets[0].labels.good",
            "buckets[0].cors[0].origin[0]",
            "buckets[0].cors[0].origin[1]",
            "buckets[0].cors[0].method[0]",
            "buckets[0].cors[0].responseHeader[0]",
            "buckets[0].cors[0].maxAgeSeconds",
            "buckets[0].versioning.enabled",
            "buckets[0].defaultEventBasedHold",
            "buckets[0].iamConfiguration.publicAccessPrevention",
            "buckets[1].project",
            "buckets[1].location",
        ] {
            assert!(paths.contains(&expected), "missing {expected}: {paths:?}");
        }
        assert_eq!(paths.len(), 16);
        assert!(!errors.to_string().contains("secret"));
        for project in [
            json!(null),
            json!(""),
            json!("a b"),
            json!("a\n"),
            json!("x".repeat(257)),
            json!(1),
        ] {
            let document = json!({"version":1,"project":project,"buckets":[{"name":"example-bucket","project":"valid-project"}]}).to_string();
            assert_eq!(keys(&document), ["project"]);
        }
        assert_eq!(
            parse(
                br#"{"version":1,"buckets":[{"name":"example-bucket","location":"bad"}]}"#,
                "bad project",
                &fixed_clock(),
                Location::US
            )
            .unwrap_err()
            .errors
            .len(),
            2
        );
    }

    #[test]
    fn closed_schema_rejects_unknown_unsupported_and_disabled_noops() {
        for (field, value) in [
            ("iam", json!({})),
            ("bindings", json!([])),
            ("acl", json!([])),
            ("defaultObjectAcl", json!([])),
            ("timeCreated", json!("secret")),
            ("lifecycle", json!(null)),
            ("lifecycle", json!({})),
            ("lifecycle", json!({"rule":[]})),
            ("lifecycle", json!({"rule":[{}]})),
        ] {
            let document =
                json!({"version":1,"buckets":[{"name":"example-bucket",field:value}]}).to_string();
            let errors = parsed(&document).unwrap_err();
            assert_eq!(errors.errors.len(), 1, "{document}");
            assert!(errors.errors[0].fix.contains("Unsupported"));
            // Bindings belong in iamPolicy, so the advice for the IAM spellings points there.
            assert_eq!(
                errors.errors[0].fix.contains("\"iamPolicy\""),
                matches!(field, "iam" | "bindings"),
                "{document}"
            );
        }
        for field in ["uniformBucketLevelAccess", "bucketPolicyOnly"] {
            let document = json!({"version":1,"buckets":[{"name":"example-bucket","iamConfiguration":{field:{"enabled":false}}}]}).to_string();
            assert_eq!(
                keys(&document),
                [format!("buckets[0].iamConfiguration.{field}")]
            );
        }
        let errors = parsed(r#"{"version":1,"projec":"secret","buckets":[{"name":"example-bucket","storageClas":"secret","versioning":{"enable":true},"cors":[{"origins":[]}],"iamConfiguration":{"publicAccessPreventio":"secret"}}]}"#).unwrap_err();
        assert_eq!(errors.errors.len(), 5);
        assert!(errors.errors[1].fix.contains("storageClass"));
        assert!(!errors.to_string().contains("secret"));
        assert_eq!(distance("aa", "ab"), 1);
        let raw: &RawValue = serde_json::from_str(r#"{"":1}"#).unwrap();
        let mut errors = Collected::new(named(LIMIT));
        closed::<Document>(&members(raw).unwrap(), "", &mut errors);
        assert!(errors.finish().errors[0].fix.contains("use buckets,"));
    }

    #[test]
    fn iam_policy_keeps_the_written_bindings_and_drops_empty_ones_like_set_iam_policy() {
        let document = json!({"version":1,"buckets":[
            {"name":"public-bucket","iamPolicy":{"bindings":[
                {"role":"roles/storage.objectViewer","members":["allUsers","user:reader@example.invalid"]},
                {"role":"roles/storage.legacyBucketReader","members":[]}
            ]}},
            {"name":"cleared-bucket","iamPolicy":{"bindings":[]}},
            {"name":"default-bucket"}
        ]})
        .to_string();
        let entries = entries(&document).unwrap();
        assert_eq!(
            entries[0].policy,
            Some(Policy {
                bindings: vec![crate::auth::Binding {
                    role: "roles/storage.objectViewer".parse().unwrap(),
                    members: vec![
                        "allUsers".parse().unwrap(),
                        "user:reader@example.invalid".parse().unwrap()
                    ],
                }],
                etag: None,
            })
        );
        assert_eq!(
            entries[1].policy,
            Some(Policy {
                bindings: Vec::new(),
                etag: None
            })
        );
        assert_eq!(entries[2].policy, None);
        // The policy is not a bucket resource member, so it does not reach the record.
        assert_eq!(entries[0].record.name, "public-bucket");
    }

    /// Recorded entries keep these digests in the catalog, so the normalized value of every member
    /// must keep its bytes.
    #[test]
    fn entry_digest_of_every_member_is_stable() {
        let document = json!({"version":1,"buckets":[{
            "name":"every-member","location":"eu","storageClass":"NEARLINE",
            "labels":{"team":"storage","env":"test"},
            "cors":[{"origin":["https://example.test"],"method":["GET"],
                "responseHeader":["Content-Type"],"maxAgeSeconds":60}],
            "versioning":{"enabled":true},
            "defaultEventBasedHold":true,
            "iamConfiguration":{"publicAccessPrevention":"enforced"},
            "softDeletePolicy":{"retentionDurationSeconds":604_800},
            "iamPolicy":{"bindings":[
                {"role":"roles/storage.objectViewer","members":["user:a@example.invalid"]}]}}]});
        let entry = entries(&document.to_string()).unwrap().remove(0);
        for member in [
            Member::Location,
            Member::StorageClass,
            Member::Labels,
            Member::Cors,
            Member::Versioning,
            Member::DefaultEventBasedHold,
            Member::PublicAccessPrevention,
            Member::SoftDeletePolicy,
            Member::IamPolicy,
        ] {
            assert!(entry.written.contains(member), "{member:?}");
        }
        assert_eq!(
            entry
                .written
                .record(&entry.record, entry.policy.as_ref())
                .digest,
            crate::storage::admin::initialization::EntryDigest::new(
                crate::hex::decode(
                    "65336417bd829b0d35f43b208c71721b064fd2e745b971321b63979d46aba741"
                )
                .unwrap()
            )
        );
    }

    #[test]
    fn entry_digests_follow_what_an_entry_sets_not_how_it_is_spelled() {
        let digest = |entry: Value, project: Option<&str>| {
            let mut document = json!({"version":1,"buckets":[entry]});
            if let Some(project) = project {
                document["project"] = json!(project);
            }
            let entry = entries(&document.to_string()).unwrap().remove(0);
            entry
                .written
                .record(&entry.record, entry.policy.as_ref())
                .digest
        };
        let base = digest(
            json!({"name":"first-bucket","location":"US","labels":{"a":"1","b":"2"},
                "softDeletePolicy":{"retentionDurationSeconds":5},
                "iamPolicy":{"bindings":[
                    {"role":"roles/storage.objectViewer","members":["allUsers","user:a@example.invalid"]},
                    {"role":"roles/storage.objectCreator","members":["user:b@example.invalid"]}]}}),
            None,
        );
        for (same, project) in [
            // The name selects the bucket and the project is compared on its own.
            (
                json!({"name":"other-bucket","location":"US","labels":{"a":"1","b":"2"},
                    "softDeletePolicy":{"retentionDurationSeconds":5},
                    "iamPolicy":{"bindings":[
                        {"role":"roles/storage.objectViewer","members":["allUsers","user:a@example.invalid"]},
                        {"role":"roles/storage.objectCreator","members":["user:b@example.invalid"]}]}}),
                Some("other-project"),
            ),
            // Case, number spelling, member order, binding order, repeats and null members.
            (
                json!({"name":"first-bucket","location":"us","labels":{"b":"2","a":"1"},
                    "softDeletePolicy":{"retentionDurationSeconds":"5"},"cors":null,
                    "iamPolicy":{"bindings":[
                        {"role":"roles/storage.objectCreator","members":["user:b@example.invalid"]},
                        {"role":"roles/storage.objectViewer","members":["user:a@example.invalid"]},
                        {"role":"roles/storage.objectViewer","members":["allUsers","allUsers"]},
                        {"role":"roles/storage.legacyBucketReader","members":[]}]}}),
                None,
            ),
        ] {
            assert_eq!(digest(same, project), base);
        }
        for changed in [
            json!({"name":"first-bucket","location":"EU","labels":{"a":"1","b":"2"},
                "softDeletePolicy":{"retentionDurationSeconds":5},
                "iamPolicy":{"bindings":[
                    {"role":"roles/storage.objectViewer","members":["allUsers","user:a@example.invalid"]},
                    {"role":"roles/storage.objectCreator","members":["user:b@example.invalid"]}]}}),
            json!({"name":"first-bucket","location":"US","labels":{"a":"1"},
                "softDeletePolicy":{"retentionDurationSeconds":5},
                "iamPolicy":{"bindings":[
                    {"role":"roles/storage.objectViewer","members":["allUsers","user:a@example.invalid"]},
                    {"role":"roles/storage.objectCreator","members":["user:b@example.invalid"]}]}}),
            json!({"name":"first-bucket","location":"US","labels":{"a":"1","b":"2"},
                "iamPolicy":{"bindings":[
                    {"role":"roles/storage.objectViewer","members":["allUsers","user:a@example.invalid"]},
                    {"role":"roles/storage.objectCreator","members":["user:b@example.invalid"]}]}}),
            json!({"name":"first-bucket","location":"US","labels":{"a":"1","b":"2"},
                "softDeletePolicy":{"retentionDurationSeconds":5},
                "iamPolicy":{"bindings":[
                    {"role":"roles/storage.objectViewer","members":["user:a@example.invalid"]},
                    {"role":"roles/storage.objectCreator","members":["user:b@example.invalid"]}]}}),
            json!({"name":"first-bucket","location":"US","labels":{"a":"1","b":"2"},
                "softDeletePolicy":{"retentionDurationSeconds":5}}),
        ] {
            assert_ne!(digest(changed, None), base);
        }
        // Writing the default value is still writing the member.
        assert_ne!(
            digest(
                json!({"name":"first-bucket","storageClass":"STANDARD"}),
                None
            ),
            digest(json!({"name":"first-bucket"}), None)
        );
    }

    #[test]
    fn iam_policy_reports_each_invalid_part_at_its_own_key_without_echoing_values() {
        let policy = |policy: Value| {
            json!({"version":1,"buckets":[{"name":"example-bucket","iamPolicy":policy}]})
                .to_string()
        };
        let binding = |binding: Value| policy(json!({"bindings":[binding]}));
        for (document, key, fix) in [
            (policy(json!(null)), "buckets[0].iamPolicy", "policy object"),
            (policy(json!([])), "buckets[0].iamPolicy", "policy object"),
            (
                policy(json!({})),
                "buckets[0].iamPolicy.bindings",
                "Missing bindings",
            ),
            (
                policy(json!({"bindings":{}})),
                "buckets[0].iamPolicy.bindings",
                "array of bindings",
            ),
            (
                policy(json!({"bindings":[],"version":3})),
                "buckets[0].iamPolicy.version",
                "Unsupported",
            ),
            (
                policy(json!({"bindings":[],"etag":"CAE="})),
                "buckets[0].iamPolicy.etag",
                "Unsupported",
            ),
            (
                policy(json!({"bindings":[],"auditConfigs":[]})),
                "buckets[0].iamPolicy.auditConfigs",
                "Unsupported",
            ),
            (
                policy(json!({"bindings":[],"bindingz":[]})),
                "buckets[0].iamPolicy.bindingz",
                "use bindings",
            ),
            (
                binding(json!("roles/storage.objectViewer")),
                "buckets[0].iamPolicy.bindings[0]",
                "binding object",
            ),
            (
                binding(
                    json!({"role":"roles/storage.objectViewer","members":["allUsers"],"condition":{}}),
                ),
                "buckets[0].iamPolicy.bindings[0].condition",
                "Conditional",
            ),
            (
                binding(json!({"members":["allUsers"]})),
                "buckets[0].iamPolicy.bindings[0].role",
                "Missing role",
            ),
            (
                binding(json!({"role":"roles/storage.objectViewer"})),
                "buckets[0].iamPolicy.bindings[0].members",
                "Missing members",
            ),
            (
                binding(json!({"role":"roles/owner","members":["allUsers"]})),
                "buckets[0].iamPolicy.bindings[0].role",
                "Basic and custom roles",
            ),
            (
                binding(json!({"role":"roles/storage.hmacKeyAdmin","members":["allUsers"]})),
                "buckets[0].iamPolicy.bindings[0].role",
                "granted on a bucket",
            ),
            (
                binding(json!({"role":"secret-role","members":["allUsers"]})),
                "buckets[0].iamPolicy.bindings[0].role",
                "granted on a bucket",
            ),
            (
                binding(json!({"role":1,"members":["allUsers"]})),
                "buckets[0].iamPolicy.bindings[0].role",
                "granted on a bucket",
            ),
            (
                binding(json!({"role":"roles/storage.objectViewer","members":"allUsers"})),
                "buckets[0].iamPolicy.bindings[0].members",
                "array of members",
            ),
            (
                binding(
                    json!({"role":"roles/storage.objectViewer","members":["allUsers","secret-member"]}),
                ),
                "buckets[0].iamPolicy.bindings[0].members[1]",
                "Invalid member",
            ),
            (
                binding(json!({"role":"roles/storage.objectViewer","members":[1]})),
                "buckets[0].iamPolicy.bindings[0].members[0]",
                "Invalid member",
            ),
            (
                binding(
                    json!({"role":"roles/storage.objectViewer","members":["group:secret@example.invalid"]}),
                ),
                "buckets[0].iamPolicy.bindings[0].members[0]",
                "Groups, domains",
            ),
            (
                binding(
                    json!({"role":"roles/storage.objectViewer","members":vec!["allUsers"; 1501]}),
                ),
                "buckets[0].iamPolicy",
                "at most 1500 principals",
            ),
        ] {
            let errors = parsed(&document).unwrap_err();
            has(&errors, key, fix);
            assert!(!errors.to_string().contains("secret"), "{errors}");
        }
        // The occurrence limit counts every binding, as setIamPolicy does.
        let split = policy(json!({"bindings":[
            {"role":"roles/storage.objectViewer","members":vec!["allUsers"; 750]},
            {"role":"roles/storage.objectCreator","members":vec!["allUsers"; 751]}
        ]}));
        has(
            &parsed(&split).unwrap_err(),
            "buckets[0].iamPolicy",
            "at most 1500 principals",
        );
        let at_limit = policy(json!({"bindings":[
            {"role":"roles/storage.objectViewer","members":vec!["allUsers"; 750]},
            {"role":"roles/storage.objectCreator","members":vec!["allUsers"; 750]}
        ]}));
        assert!(parsed(&at_limit).is_ok());
    }

    #[test]
    fn repeated_members_at_every_depth_and_decoded_global_names_are_reported() {
        let errors = parsed(r#"{"version":1,"buckets":[{"name":"first-bucket","name":"second-bucket"},{"name":"first-bucket"}]}"#).unwrap_err();
        has(&errors, "buckets[1].name", "buckets[0].name");
        let document = r#"{"version":1,"version":1,"buckets":[
            {"name":"example-bucket","project":"one","project":"one","labels":{"env":"dev","env":"test"},
             "versioning":{"enabled":true,"enabled":false},"cors":[{"origin":[],"origin":[]}],
             "iamConfiguration":{"publicAccessPrevention":"inherited","publicAccessPrevention":"enforced"}},
            {"name":"ex\u0061mple-bucket","project":"two"}]}"#;
        let errors = parsed(document).unwrap_err();
        assert_eq!(errors.errors.len(), 7);
        for expected in [
            "version",
            "buckets[0].project",
            "buckets[0].labels.env",
            "buckets[0].versioning.enabled",
            "buckets[0].cors[0].origin",
            "buckets[0].iamConfiguration.publicAccessPrevention",
            "buckets[1].name",
        ] {
            assert!(errors.errors.iter().any(|error| error.key == expected));
        }
        assert!(
            errors
                .errors
                .last()
                .unwrap()
                .fix
                .contains("buckets[0].name")
        );
        let errors = parsed(r#"{"version":1,"buckets":[{"name":"example-bucket","lifecycle":{"x":{"a":1,"a":2}}}]}"#).unwrap_err();
        assert!(
            errors
                .errors
                .iter()
                .any(|error| error.key == "buckets[0].lifecycle.x.a")
        );
    }

    #[test]
    fn initialization_failure_reports_catalog_corruption() {
        for setting in [Setting::BucketsFile, Setting::Buckets] {
            assert_eq!(
                initialization_failure(&AdminError::Corrupt("invalid stored enum".into()), setting)
                    .to_string(),
                format!(
                    "{}: Cannot initialize buckets (catalog corrupt); inspect the native catalog and available disk space, then restart to retry create-missing.",
                    setting.as_str()
                )
            );
        }
    }

    #[test]
    fn a_full_store_names_only_the_running_backends_remedy() {
        use crate::cause::{IoCause, MemoryExhausted};
        let full = |budget: Option<MemoryBudget>| {
            let cause = match budget {
                None => IoCause::from(std::io::Error::from(std::io::ErrorKind::StorageFull)),
                Some(budget) => IoCause::from(MemoryExhausted::new(budget)),
            };
            initialization_failure(&AdminError::DiskFull(cause), Setting::Buckets).to_string()
        };
        let disk = full(None);
        assert!(
            disk.contains("free space in the data directory") && !disk.contains("memory_"),
            "{disk}"
        );
        let catalog = full(Some(MemoryBudget::Catalog));
        assert!(
            catalog.contains("memory_catalog_max_bytes") && !catalog.contains("data directory"),
            "{catalog}"
        );
        let blobs = full(Some(MemoryBudget::Blobs));
        assert!(
            blobs.contains("memory_max_bytes") && !blobs.contains("memory_catalog_max_bytes"),
            "{blobs}"
        );
    }

    #[test]
    fn shared_renderer_preserves_complete_sorted_escaped_batches() {
        let errors = parsed(r#"{"version":1,"buckets":[{"name":"example-bucket","z\n\"secret-field":1,"storageClas":"secret-value","name":"bad name","name":"also bad"}]}"#).unwrap_err();
        let mut output = Vec::new();
        errors.write(&mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(!text.contains("secret-value"));
        let batch: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(batch["event"], "diagnostics");
        assert_eq!(batch["level"], "error");
        let records = batch["diagnostics"].as_array().unwrap();
        assert_eq!(records.len(), errors.errors.len());
        assert!(
            records
                .iter()
                .all(|record| record["source"] == "initializer")
        );
        assert!(
            records
                .windows(2)
                .all(|pair| pair[0]["key"].as_str() <= pair[1]["key"].as_str())
        );
        let repeated: Vec<_> = records
            .iter()
            .filter(|record| record["key"] == "buckets[0].name")
            .collect();
        assert!(
            repeated[0]["fix"]
                .as_str()
                .unwrap()
                .contains("occurrence 2")
        );
        assert!(
            repeated[1]["fix"]
                .as_str()
                .unwrap()
                .contains("occurrence 3")
        );
        assert!(records.iter().any(|record| {
            record["key"]
                .as_str()
                .unwrap()
                .contains("\\n\\\"secret-field")
        }));
    }

    #[test]
    fn existing_api_acceptance_and_legacy_profile_remain_separate() {
        let permissive_api = br#"{"name":"example-bucket","unknown":true,"lifecycle":{"rule":[]},"iamConfiguration":{"uniformBucketLevelAccess":{"enabled":false}}}"#;
        assert!(
            parse_insert_with_profile(
                permissive_api,
                "local-project",
                fixture_time(),
                CompatProfile::Native,
                Location::US
            )
            .is_ok()
        );
        let document = format!(
            r#"{{"version":1,"buckets":[{}]}}"#,
            std::str::from_utf8(permissive_api).unwrap()
        );
        assert_eq!(keys(&document).len(), 3);
        let legacy = br#"{"name":"ab"}"#;
        assert!(
            parse_insert_with_profile(
                legacy,
                "local-project",
                fixture_time(),
                CompatProfile::FakeGcsServer,
                Location::US
            )
            .is_ok()
        );
        assert_eq!(
            keys(r#"{"version":1,"buckets":[{"name":"ab"}]}"#),
            ["buckets[0].name"]
        );
        for field in [
            "versioning",
            "labels",
            "name",
            "location",
            "storageClass",
            "defaultEventBasedHold",
        ] {
            let document =
                json!({"version":1,"buckets":[{"name":"example-bucket",field:null}]}).to_string();
            if field == "location" {
                assert_eq!(parsed(&document).unwrap()[0].location.as_str(), "US");
            } else {
                assert!(parsed(&document).is_err(), "{field}");
            }
        }
        // Cloud Storage reads a null iamConfiguration as "no setting" (recorded 2026-10-31).
        let document =
            json!({"version":1,"buckets":[{"name":"example-bucket","iamConfiguration":null}]})
                .to_string();
        assert!(parsed(&document).is_ok());
    }

    /// Only where the text comes from differs: an inline document yields the records and entry
    /// diagnostics that the same document in a file does.
    #[test]
    fn an_inline_document_loads_and_fails_like_the_same_file() {
        let directory = crate::test_support::TestDir::new();
        let path = directory.0.join("buckets.json");
        for document in [
            r#"{"version":1,"project":"file-project","buckets":[{"name":"first-bucket","labels":{"env":"dev"}},{"name":"second-bucket","project":"entry-project"}]}"#,
            r#"{"version":1,"buckets":[{"name":"Bad Name","storageClas":"secret-value"},{"name":"bad name"}]}"#,
            r#"{"version":2,"buckets":[]}"#,
            r#"{"version":1,"buckets":[{"name":"dup"},{"name":"dup"}],"buckets":[]}"#,
        ] {
            fs::write(&path, document).unwrap();
            let [from_file, inline] =
                [file(&path), DocumentSource::Inline(document.into())].map(|source| {
                    records(super::load(
                        &source,
                        "seed-project",
                        &fixed_clock(),
                        Location::US,
                        named(LIMIT),
                    ))
                });
            match (from_file, inline) {
                (Ok(from_file), Ok(inline)) => assert_eq!(from_file, inline, "{document}"),
                (Err(from_file), Err(inline)) => {
                    assert_eq!(from_file.errors, inline.errors, "{document}");
                    assert!(!inline.to_string().contains("secret-value"));
                }
                (from_file, inline) => panic!("{document}: {from_file:?} != {inline:?}"),
            }
        }
    }

    fn projects(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// The projects that the parse finds, with the seed project, are exactly those of the
    /// buckets the initializer then creates from the same parse: an entry's own project, and the
    /// document's only where some entry inherits it.
    #[test]
    fn a_parsed_document_names_the_projects_of_the_buckets_it_creates() {
        let directory = crate::test_support::TestDir::new();
        let path = directory.0.join("buckets.json");
        for (document, named_projects) in [
            (
                r#"{"version":1,"project":"doc-project","buckets":[{"name":"inherits"},{"name":"own","project":"entry-project"}]}"#,
                &["doc-project", "entry-project"][..],
            ),
            (
                r#"{"version":1,"project":"doc-project","buckets":[{"name":"own","project":"entry-project"}]}"#,
                &["entry-project"],
            ),
            (
                r#"{"version":1,"buckets":[{"name":"seeded"},{"name":"own","project":"entry-project"}]}"#,
                &["entry-project"],
            ),
            (r#"{"version":1,"project":"doc-project","buckets":[]}"#, &[]),
        ] {
            fs::write(&path, document).unwrap();
            for source in [file(&path), DocumentSource::Inline(document.into())] {
                let parsed = parse_document(&source, named(LIMIT)).unwrap();
                assert_eq!(parsed.projects(), &projects(named_projects), "{document}");
                let created: BTreeSet<_> = records(super::load(
                    &DocumentSource::Parsed(parsed.clone()),
                    "seed-project",
                    &fixed_clock(),
                    Location::US,
                    named(LIMIT),
                ))
                .unwrap()
                .into_iter()
                .map(|record| record.project)
                .collect();
                assert!(parsed.projects().is_subset(&created), "{document}");
                let with_seed = |mut set: BTreeSet<String>| {
                    set.insert("seed-project".to_owned());
                    set
                };
                assert_eq!(
                    with_seed(created),
                    with_seed(parsed.projects().clone()),
                    "{document}"
                );
            }
        }
    }

    /// The initializer validates the text that configuration read, so a file replaced after
    /// that read cannot give the initializer other buckets than the ones whose projects the
    /// built-in identities were given.
    #[test]
    fn a_parsed_document_is_validated_without_reading_the_file_again() {
        let directory = crate::test_support::TestDir::new();
        let path = directory.0.join("buckets.json");
        fs::write(
            &path,
            r#"{"version":1,"buckets":[{"name":"first-bucket"}]}"#,
        )
        .unwrap();
        let parsed = DocumentSource::Parsed(parse_document(&file(&path), named(LIMIT)).unwrap());
        fs::write(
            &path,
            r#"{"version":1,"buckets":[{"name":"replaced-bucket","project":"other-project"}]}"#,
        )
        .unwrap();
        let names = |source: &DocumentSource| {
            records(super::load(
                source,
                "seed-project",
                &fixed_clock(),
                Location::US,
                named(LIMIT),
            ))
            .unwrap()
            .into_iter()
            .map(|record| record.name)
            .collect::<Vec<_>>()
        };
        assert_eq!(names(&parsed), ["first-bucket"]);
        assert_eq!(names(&file(&path)), ["replaced-bucket"]);
        assert_eq!(parsed.form(), Form::File);
        assert!(!format!("{parsed:?}").contains("first-bucket"));
    }

    /// A document that cannot be read or parsed fails its parse with the initializer's own
    /// diagnostic, so failing there instead of in the initializer reports the same thing once.
    #[test]
    fn an_unparsable_document_fails_like_the_initializer() {
        let directory = crate::test_support::TestDir::new();
        let path = directory.0.join("buckets.json");
        let missing = file(&directory.0.join("missing.json"));
        fs::write(&path, r#"{"version":1,"buckets":["#).unwrap();
        for source in [
            file(&path),
            DocumentSource::Inline(r#"{"version":1,"#.into()),
            missing,
        ] {
            let Err(parse) = parse_document(&source, named(LIMIT)) else {
                panic!("{source:?} parsed");
            };
            let Err(load) = records(super::load(
                &source,
                "seed-project",
                &fixed_clock(),
                Location::US,
                named(LIMIT),
            )) else {
                panic!("{source:?} loaded");
            };
            assert_eq!(parse.errors, load.errors, "{source:?}");
            assert_eq!(parse.errors.len(), 1, "{source:?}");
        }
    }

    #[test]
    fn regular_files_relative_paths_symlinks_and_read_failures() {
        let directory = crate::test_support::TestDir::new();
        let root = &directory.0;
        let file = root.join("buckets.json");
        fs::write(&file, r#"{"version":1,"buckets":[]}"#).unwrap();
        assert!(
            load(&file, "seed-project", &fixed_clock(), Location::US)
                .unwrap()
                .is_empty()
        );
        assert!(load(root, "seed-project", &fixed_clock(), Location::US).is_err());
        assert!(
            load(
                &root.join("missing"),
                "seed-project",
                &fixed_clock(),
                Location::US
            )
            .is_err()
        );
        let relative = Path::new("Cargo.toml");
        assert_eq!(
            load(relative, "seed-project", &fixed_clock(), Location::US)
                .unwrap_err()
                .errors[0]
                .key,
            "buckets_file"
        );
        let relative_directory = crate::test_support::TestDir::new_in(Path::new("."));
        let relative = relative_directory.0.join("buckets.json");
        fs::write(&relative, r#"{"version":1,"buckets":[]}"#).unwrap();
        assert!(load(&relative, "seed-project", &fixed_clock(), Location::US).is_ok());
        fs::remove_file(relative).unwrap();
        fs::write(&file, vec![b' '; FILE_LIMIT + 1]).unwrap();
        assert!(
            load(&file, "seed-project", &fixed_clock(), Location::US)
                .unwrap_err()
                .errors[0]
                .fix
                .contains("32 MiB")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let link = root.join("link.json");
            fs::write(&file, r#"{"version":1,"buckets":[]}"#).unwrap();
            symlink(&file, &link).unwrap();
            assert!(load(&link, "seed-project", &fixed_clock(), Location::US).is_ok());
            fs::set_permissions(&file, fs::Permissions::from_mode(0o0)).unwrap();
            if std::fs::File::open(&file).is_err() {
                assert!(load(&file, "seed-project", &fixed_clock(), Location::US).is_err());
            } else {
                eprintln!(
                    "Unreadable-file assertion not applicable: this principal can open mode 000 files."
                );
            }
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
            let fifo = root.join("fifo");
            crate::test_support::fifo(&fifo);
            assert!(load(&fifo, "seed-project", &fixed_clock(), Location::US).is_err());
        }
    }
}

#[cfg(test)]
#[test]
fn error_text_and_sources() {
    let error = ResourceSizeError;
    assert_eq!(
        error.to_string(),
        "Encoded native resource exceeds 16 MiB; reduce it to at most 16,777,216 bytes after removing project."
    );
    assert!(std::error::Error::source(&error).is_none());
}
