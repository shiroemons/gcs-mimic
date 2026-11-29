//! The bounded diagnostics budget of a bucket initialization document: how many findings and
//! bytes each entry and group may keep, and the summary that stands for what was dropped.

use crate::diagnostics::{Diagnostic, DiagnosticSource, Diagnostics};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
};

pub(crate) const DIAGNOSTIC_LIMIT: usize = 256;
pub(crate) const DIAGNOSTIC_BYTES_LIMIT: usize = 64 * 1024;
pub(super) const ARRAY_DIAGNOSTIC_LIMIT: usize = 4;
pub(super) const ROOT_DIAGNOSTIC_LIMIT: usize = 16;
pub(super) const ROOT_BYTES_LIMIT: usize = 8 * 1024;
pub(super) const SUMMARY_BYTES_RESERVE: usize = 12 * 1024;
pub(super) const ENTRY_DIAGNOSTIC_LIMIT: usize = DIAGNOSTIC_LIMIT - ROOT_DIAGNOSTIC_LIMIT - 1;
pub(super) const ENTRY_BYTES_LIMIT: usize =
    DIAGNOSTIC_BYTES_LIMIT - ROOT_BYTES_LIMIT - SUMMARY_BYTES_RESERVE;
pub(super) const RECORD_BYTES_LIMIT: usize = 2 * 1024;
pub(super) const GROUP_LIMIT: usize = 1024;
pub(super) const SHORT_KEY_BYTES: usize = 256;
pub(super) const REASON_COUNT: usize = 8;
pub(super) const REASON_LABEL_BYTES: usize = "unsupported-field".len();
pub(super) const fn decimal_width(mut value: usize) -> usize {
    let mut width = 1;
    while value >= 10 {
        value /= 10;
        width += 1;
    }
    width
}
pub(super) const MAX_REASON_BYTES: usize =
    REASON_COUNT * (REASON_LABEL_BYTES + decimal_width(usize::MAX) + 3);
pub(super) const SUMMARY_TEXT_BYTES: usize = 512;
pub(super) const SUMMARY_ENVELOPE_BYTES: usize = 512;
pub(super) const MORE_RANGES_BYTES: usize =
    " and ".len() + decimal_width(usize::MAX) + " more ranges".len();
/// The bucket limit is configured, so no count of ranges can be proven to fit: `entry_ranges`
/// stops at this many bytes instead, which keeps the summary inside its reservation at any limit.
pub(super) const RANGE_BYTES_LIMIT: usize = SUMMARY_BYTES_RESERVE
    - SUMMARY_ENVELOPE_BYTES
    - SUMMARY_TEXT_BYTES
    - 3 * MAX_REASON_BYTES
    - MORE_RANGES_BYTES;
pub(super) const MAX_SUMMARY_RECORD_BYTES: usize =
    RANGE_BYTES_LIMIT + MORE_RANGES_BYTES + 3 * MAX_REASON_BYTES + SUMMARY_TEXT_BYTES;
const _: () = assert!(MAX_SUMMARY_RECORD_BYTES + SUMMARY_ENVELOPE_BYTES <= SUMMARY_BYTES_RESERVE);
/// Alternating failures make the most ranges, and all of them fit up to this many buckets, so only
/// a larger file ever shortens the list.
pub(super) const FULLY_LISTED_BUCKETS: usize = 1000;
const _: () = assert!(
    FULLY_LISTED_BUCKETS.div_ceil(2)
        * ("buckets[".len() + 2 * decimal_width(FULLY_LISTED_BUCKETS - 1) + "..], ".len())
        <= RANGE_BYTES_LIMIT
);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reason {
    Shape,
    Unknown,
    Unsupported,
    Repeated,
    Duplicate,
    Project,
    Native,
    Limit,
}

crate::choice::string_enum! {
    table
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub(super) enum RootKey {
        Version => "version",
        Project => "project",
        Buckets => "buckets",
        SeedProject => "seed_project",
    };
    parse_option(pub(super) parse)
}

#[derive(Clone, Copy)]
pub(super) struct RetentionLimit {
    pub(super) records: usize,
    pub(super) bytes: usize,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Priority {
    Extra,
    FirstKey,
    Structural,
}
impl Reason {
    fn label(self) -> &'static str {
        match self {
            Self::Shape => "structure",
            Self::Unknown => "unknown-field",
            Self::Unsupported => "unsupported-field",
            Self::Repeated => "repeated-member",
            Self::Duplicate => "duplicate-name",
            Self::Project => "project",
            Self::Native => "native-value",
            Self::Limit => "limit",
        }
    }
}

pub(super) struct Retained {
    pub(super) diagnostic: Diagnostic,
    pub(super) bytes: usize,
    pub(super) priority: Priority,
    pub(super) reason: Reason,
    pub(super) group: [u8; 32],
}

/// What the diagnostics say about a failing entry. Passing entries take no space, so a clean
/// file of any size costs nothing here, and a failing entry costs far less than parsing it did.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EntryReport {
    /// Failed, but only the summary mentions it so far.
    Counted,
    Detailed,
}

/// How many of `entries` a file with this limit gets to declare; the rest are not inspected.
pub(super) fn inspected_entries(bucket_limit: Option<NonZeroUsize>, entries: usize) -> usize {
    bucket_limit.map_or(entries, |limit| entries.min(limit.get()))
}

pub(super) struct Collected {
    bucket_limit: Option<NonZeroUsize>,
    root: Vec<Retained>,
    entries: Vec<Retained>,
    root_bytes: usize,
    entry_bytes: usize,
    total: usize,
    entry_reports: BTreeMap<usize, EntryReport>,
    root_seen: BTreeSet<(RootKey, Reason)>,
    root_unknown_seen: BTreeSet<[u8; 32]>,
    groups: BTreeMap<([u8; 32], Reason), u8>,
    reasons: BTreeMap<&'static str, usize>,
    first_reasons: BTreeMap<&'static str, usize>,
    root_reasons: BTreeMap<&'static str, usize>,
}

impl Collected {
    pub(super) fn new(bucket_limit: Option<NonZeroUsize>) -> Self {
        Self {
            bucket_limit,
            root: Vec::new(),
            entries: Vec::new(),
            root_bytes: 0,
            entry_bytes: 0,
            total: 0,
            entry_reports: BTreeMap::new(),
            root_seen: BTreeSet::new(),
            root_unknown_seen: BTreeSet::new(),
            groups: BTreeMap::new(),
            reasons: BTreeMap::new(),
            first_reasons: BTreeMap::new(),
            root_reasons: BTreeMap::new(),
        }
    }

    pub(super) fn count(&self) -> usize {
        self.total
    }
    pub(super) fn is_err(&self) -> bool {
        self.total != 0
    }

    pub(super) fn record(&mut self, reason: Reason, key: String, fix: impl Into<String>) {
        self.total += 1;
        *self.reasons.entry(reason.label()).or_default() += 1;
        let entry = key
            .strip_prefix("buckets[")
            .and_then(|suffix| suffix.split_once(']'))
            .and_then(|(index, _)| index.parse::<usize>().ok())
            .filter(|index| self.bucket_limit.is_none_or(|limit| *index < limit.get()));
        let root_key = RootKey::parse(&key);
        let group = (group_digest(&key), reason);
        let priority = if let Some(index) = entry {
            match self.entry_reports.get(&index) {
                None => {
                    self.entry_reports.insert(index, EntryReport::Counted);
                    *self.first_reasons.entry(reason.label()).or_default() += 1;
                    Priority::FirstKey
                }
                Some(EntryReport::Counted) => Priority::FirstKey,
                Some(EntryReport::Detailed) => Priority::Extra,
            }
        } else {
            *self.root_reasons.entry(reason.label()).or_default() += 1;
            if root_key.is_some_and(|root| !self.root_seen.contains(&(root, reason))) {
                Priority::Structural
            } else if reason == Reason::Unknown && !self.root_unknown_seen.contains(&group.0) {
                Priority::FirstKey
            } else {
                Priority::Extra
            }
        };
        if self
            .groups
            .get(&group)
            .is_some_and(|count| usize::from(*count) >= ARRAY_DIAGNOSTIC_LIMIT)
        {
            return;
        }
        if !self.groups.contains_key(&group)
            && self.groups.len() >= GROUP_LIMIT
            && priority == Priority::Extra
        {
            return;
        }
        let mut diagnostic = Diagnostic::new(DiagnosticSource::Initializer, key, fix);
        let mut bytes = if diagnostic.key.len() + diagnostic.fix.len() <= RECORD_BYTES_LIMIT {
            diagnostic_bytes(&diagnostic)
        } else {
            usize::MAX
        };
        if bytes > RECORD_BYTES_LIMIT {
            let end = diagnostic.key.floor_char_boundary(SHORT_KEY_BYTES);
            diagnostic.key.truncate(end);
            diagnostic.key.push_str("...");
            diagnostic.fix = format!(
                "Field path shortened because this diagnostic exceeded {RECORD_BYTES_LIMIT} bytes; remove or correct this field using the version-1 schema."
            );
            bytes = diagnostic_bytes(&diagnostic);
        }
        debug_assert!(bytes <= RECORD_BYTES_LIMIT);
        let retained = Retained {
            diagnostic,
            bytes,
            priority,
            reason,
            group: group.0,
        };
        let stored = if entry.is_some() {
            retain(
                &mut self.entries,
                &mut self.entry_bytes,
                retained,
                RetentionLimit {
                    records: ENTRY_DIAGNOSTIC_LIMIT,
                    bytes: ENTRY_BYTES_LIMIT,
                },
            )
        } else {
            retain(
                &mut self.root,
                &mut self.root_bytes,
                retained,
                RetentionLimit {
                    records: ROOT_DIAGNOSTIC_LIMIT,
                    bytes: ROOT_BYTES_LIMIT,
                },
            )
        };
        if stored {
            if let Some(index) = entry {
                self.entry_reports.insert(index, EntryReport::Detailed);
            } else {
                self.root_seen.clear();
                self.root_unknown_seen.clear();
                for record in &self.root {
                    if let Some(root) = RootKey::parse(&record.diagnostic.key) {
                        self.root_seen.insert((root, record.reason));
                    } else if record.reason == Reason::Unknown {
                        self.root_unknown_seen.insert(record.group);
                    }
                }
            }
            if self.groups.len() < GROUP_LIMIT || self.groups.contains_key(&group) {
                *self.groups.entry(group).or_default() += 1;
            }
        }
    }

    pub(super) fn finish(self) -> Diagnostics {
        let omitted = self.total - self.root.len() - self.entries.len();
        let summary = if omitted != 0 {
            let mut omitted_reasons = self.reasons;
            for record in self.root.iter().chain(&self.entries) {
                if let Some(count) = omitted_reasons.get_mut(record.reason.label()) {
                    *count -= 1;
                }
            }
            let summary = Diagnostic::new(
                DiagnosticSource::Initializer,
                "$",
                format!(
                    "Omitted {omitted} additional diagnostics (limits: {ARRAY_DIAGNOSTIC_LIMIT} details per normalized path/reason, {DIAGNOSTIC_LIMIT} records, {DIAGNOSTIC_BYTES_LIMIT} rendered bytes). Buckets without details: {}; first-error reasons: {}; omitted reasons: {}; root reasons: {}. Fix the reported fields and retry.",
                    entry_ranges(&self.entry_reports),
                    reason_counts(&self.first_reasons),
                    reason_counts(&omitted_reasons),
                    reason_counts(&self.root_reasons)
                ),
            );
            debug_assert!(diagnostic_bytes(&summary) <= MAX_SUMMARY_RECORD_BYTES);
            debug_assert!(
                diagnostic_bytes(&summary) + SUMMARY_ENVELOPE_BYTES <= SUMMARY_BYTES_RESERVE
            );
            Some(summary)
        } else {
            None
        };
        let mut errors: Vec<_> = self
            .root
            .into_iter()
            .chain(self.entries)
            .map(|record| record.diagnostic)
            .collect();
        if let Some(summary) = summary {
            errors.push(summary);
        }
        Diagnostics {
            info: Vec::new(),
            warnings: Vec::new(),
            errors,
        }
    }
}

pub(super) fn retain(
    records: &mut Vec<Retained>,
    bytes: &mut usize,
    candidate: Retained,
    limit: RetentionLimit,
) -> bool {
    if candidate.bytes > limit.bytes {
        return false;
    }
    let mut removed = Vec::new();
    let mut freed = 0;
    if candidate.priority != Priority::Extra {
        let mut eligible: Vec<_> = records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.priority < candidate.priority)
            .map(|(index, record)| (record.priority, index, record.bytes))
            .collect();
        eligible.sort_by_key(|(priority, index, _)| (*priority, std::cmp::Reverse(*index)));
        for (_, index, record_bytes) in eligible {
            if records.len() - removed.len() < limit.records
                && *bytes - freed + candidate.bytes <= limit.bytes
            {
                break;
            }
            removed.push(index);
            freed += record_bytes;
        }
    }
    if records.len() - removed.len() < limit.records
        && *bytes - freed + candidate.bytes <= limit.bytes
    {
        removed.sort_unstable_by(|left, right| right.cmp(left));
        for index in removed {
            *bytes -= records.remove(index).bytes;
        }
        *bytes += candidate.bytes;
        records.push(candidate);
        true
    } else {
        false
    }
}

pub(super) fn diagnostic_bytes(record: &Diagnostic) -> usize {
    serde_json::to_vec(record).map_or(usize::MAX, |bytes| bytes.len())
}

pub(super) fn group_digest(key: &str) -> [u8; 32] {
    let mut normalized = String::new();
    let mut chars = key.char_indices().peekable();
    let mut quoted = false;
    let mut escaped = false;
    while let Some((offset, character)) = chars.next() {
        if quoted {
            normalized.push(character);
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                quoted = false;
            }
            continue;
        }
        if character == '"' {
            quoted = true;
            normalized.push(character);
            continue;
        }
        if character == '['
            && chars.peek().is_some_and(|(_, c)| c.is_ascii_digit())
            && let Some(tail) = key.get(offset + 1..)
        {
            let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
            if tail.as_bytes().get(digits) == Some(&b']') {
                let end = offset + digits + 2;
                while chars.peek().is_some_and(|(index, _)| *index < end) {
                    chars.next();
                }
                if offset == "buckets".len() && key.starts_with("buckets[") {
                    if let Some(path) = key.get(offset..end) {
                        normalized.push_str(path);
                    }
                } else if end != key.len() {
                    normalized.push_str("[*]");
                }
                continue;
            }
        }
        normalized.push(character);
    }
    let mut bytes = [0; 32];
    bytes.copy_from_slice(
        ring::digest::digest(&ring::digest::SHA256, normalized.as_bytes()).as_ref(),
    );
    bytes
}

pub(super) fn reason_counts(counts: &BTreeMap<&str, usize>) -> String {
    debug_assert!(counts.len() <= REASON_COUNT);
    debug_assert!(
        counts
            .keys()
            .all(|reason| reason.len() <= REASON_LABEL_BYTES)
    );
    let counts: Vec<_> = counts
        .iter()
        .filter(|(_, count)| **count != 0)
        .map(|(reason, count)| format!("{reason}={count}"))
        .collect();
    if counts.is_empty() {
        "none".into()
    } else {
        counts.join(", ")
    }
}

/// Lists the failing entries without details, up to `RANGE_BYTES_LIMIT` and then only as a count.
pub(super) fn entry_ranges(reports: &BTreeMap<usize, EntryReport>) -> String {
    let mut text = String::new();
    let mut more = 0usize;
    let mut counted = reports
        .iter()
        .filter(|(_, report)| **report == EntryReport::Counted)
        .map(|(index, _)| *index)
        .peekable();
    while let Some(first) = counted.next() {
        let mut last = first;
        while let Some(next) = counted.next_if(|next| *next == last + 1) {
            last = next;
        }
        if more != 0 {
            more += 1;
            continue;
        }
        let range = if first == last {
            format!("buckets[{first}]")
        } else {
            format!("buckets[{first}..{last}]")
        };
        let separator = if text.is_empty() { "" } else { ", " };
        if text.len() + separator.len() + range.len() > RANGE_BYTES_LIMIT {
            more = 1;
            continue;
        }
        text.push_str(separator);
        text.push_str(&range);
    }
    match (text.is_empty(), more) {
        (true, _) => "none".into(),
        (false, 0) => text,
        (false, more) => format!("{text} and {more} more ranges"),
    }
}
