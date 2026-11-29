# Verification: internal Rust hardening before 1.0.0

This records the checks run for [DESIGN-105](../slices/rust-hardening.md), on
macOS arm64 with Rust 1.100.0 from `rust-toolchain.toml`. Paths are relative to
the repository root. Each slice adds the suites that cover it; the final source
section is filled in once, on the integrated source.

## Safety nets

What changed:

- Error goldens. One file per adapter pins every answer:
  - `src/json/error/golden_tests/responses.txt`: 243 cases, 661 renderings.
    Each rendering has the status, the headers in the order sent and the
    exact body bytes.
  - `src/xml/error_mapping/golden_tests/responses.txt`: 219 cases, 811
    renderings, with the same detail.
  - `src/grpc/v2/status/golden_tests/statuses.txt`: 211 cases, 799
    renderings. Each has the code, the message and the details.
  - The case lists match every variant without a wildcard, so a new variant
    fails until it has a case.
  - `GCSM_UPDATE_GOLDENS=1` rewrites a file that differs and still fails the
    run.
  - The fake-gcs-server bucket route is rendered through the function the
    route itself answers with.
- Persisted-format goldens pin these through the code that writes them:
  - the stored JSON and gRPC completion text;
  - the upload replay completion document;
  - the replay fingerprints for a custom time and a copy;
  - the default bucket record;
  - the bucket an import publishes.
- Layer and adapter rules:
  - `text::adapter_dependency` finds nothing.
  - `text::layer_dependency` starts at 108 references in 58 files, ratcheted
    in `xtask/lint-baseline.txt`.

| Check | Command | Result |
| --- | --- | --- |
| Workspace suite on the integrated source | `cargo test --locked --workspace --no-fail-fast` | 3859 passed, 0 failed, 1 ignored in 17 test binaries; the library's 2443 and `xtask`'s 193 passed |
| Golden stability | `cargo test --locked --lib -- golden_tests:: grpc::v2::stored::tests::completion_text`, five runs in a row | 15 passed in each run |
| Layer baseline | `cargo xtask lint --baseline`, then `git diff -- xtask/` | No difference from the committed baseline |
| Production lint gate | `cargo xtask lint` | 0 new production violations; 108 ratcheted findings |
| Clippy | `cargo clippy --locked --all-targets` | No warnings |

The goldens pin today's behavior, including answers that look wrong; the
design lists them under [Behavior decisions](../slices/rust-hardening.md#behavior-decisions).
Protobuf maps encode in `HashMap` order. So the gRPC completion golden uses a
single metadata entry, and the gRPC golden re-encodes `ErrorInfo` details in
key order after checking that they decode to the same value. The protobuf crate
slice removes the need for both.

## Writer-thread I/O

What changed:

- The XML part and multipart completion paths sync their staging entry on the
  blocking pool before the job that commits the row, instead of inside that
  job.
- A source batch that fails part way returns the pins it already made, and the
  request unlinks them on the blocking pool.
- A reply whose caller was cancelled is dropped on the blocking pool of the
  caller's runtime.
- The read pool takes an idle reader in its own statement, so the idle list is
  not locked while a new reader thread starts.
- In test builds, every durability seam that can run synchronously records its
  caller when it runs on a catalog executor thread, and `Catalog::close()`
  fails when its data directory recorded one outside the exclusive reclaim
  allowance that reset and reseed hold.

| Check | Command | Result |
| --- | --- | --- |
| XML tests, with the two new sync steps in the multipart failed-step, crash and power-loss loops | `cargo test --locked --lib -- storage::catalog::xml_multipart xml` | 130 passed |
| Executor tests | `cargo test --locked --lib -- storage::catalog::executor` | 4 passed |
| Assertion and source-batch tests | `cargo test --locked --lib -- storage::catalog::tests::close_fails_naming storage::catalog::tests::a_job_under storage::catalog::tests::the_allowance_ends storage::catalog::derived:: storage::resumable_http_tests::csek grpc::v2::update_copy::object_keys` | 51 passed |
| Workspace suite, every library test that closes a catalog checking the assertion | `cargo test --locked --workspace --no-fail-fast` | 3842 passed, 0 failed, 1 ignored in 17 test binaries; the library's own 2434 passed |
| Production lint gate | `cargo xtask lint` | 0 new production violations, 0 ratcheted findings |
| Clippy | `cargo clippy --locked --all-targets` | No warnings |

The targeted runs came first; the workspace suite, Clippy and the lint gate ran
on the committed source.

The first library run with the assertion failed three tests, all at
`src/storage/catalog/blob_backend.rs` `remove_pin`: a compose or copy whose
later source failed dropped the pins of the earlier sources inside the writer
job. That run is why the source batch now returns its pins.

Limits:

- Asynchronous seams, such as `StagedFile`, are not recorded: an executor job is
  a synchronous closure and cannot await them.
- Integration tests link the library built without `cfg(test)`, so only the
  library's unit tests check the assertion.

## Writer settings

What changed

- The disk catalog writer keeps prepared statement plans across changes in bound values.
- The writer documents why `wal_autocheckpoint = 256` triggers a passive checkpoint sooner,
  reducing the work a committing request can inherit. A long read can still hold the WAL open.
- The persistence design records the writer's in-memory temporary store and names
  `CATALOG_SCHEMA_VERSION` as the schema version source.

| Check | Command | Result |
| --- | --- | --- |
| Workspace suite on the first-phase source, 2026-11-26 | `cargo test --locked --workspace --no-fail-fast` | 3,860 passed, 0 failed, 1 ignored, and no compiler warnings across 14 test binaries and two doctest crates. The library passed 2,444 and `xtask` passed 193 unit tests. The error and persisted-format goldens passed. |

Limits

- The ignored test requires an explicitly started local Pub/Sub emulator. A sandboxed
  loopback probe returned `Operation not permitted` before the workspace suite and
  `just check` ran with loopback access.
- Prepared write transactions and the reader statement cache increase belong to later
  slices. The suite verifies behavior. Query-planning performance was unmeasured.

## Lint quick wins

What changed

- The production gate checks `clippy::significant_drop_in_scrutinee`,
  `clippy::or_fun_call` and `clippy::return_and_then`.
- Workspace lints deny `clippy::ignore_without_reason` and `cargo::unused_dependencies`.
- Drop guards that callers must keep alive are marked `#[must_use]`.
- Gate tests keep the Rules table in sync with the production rules and workspace lint levels.

| Check | Command | Result |
| --- | --- | --- |
| Shared checks on the first-phase source, 2026-11-26 | `just check` | Passed, including all 14 test binaries and doctests (3,860 passed, 0 failed, 1 ignored). |
| Host and release-target Clippy within the shared checks | `just check` | No warnings on `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` or `x86_64-unknown-linux-musl`. The host production gate found 0 new violations and 108 ratcheted findings. Each cross-target gate found 0 new Clippy violations and 0 ratcheted findings. |
| Rules table and workspace lint levels | `cargo test --locked --workspace --no-fail-fast` | Both `xtask` tests passed within the workspace suite. |

Limits

- `large_futures`, the additional `disallowed-methods` rules and parser property tests
  belong to later slices. The layer gate still has a per-file ratchet.

## Small fixes

What changed

- HTTP/1 returns 431 for a request head still incomplete at its read buffer threshold.
  The 40 KiB test pins the rejection and the design explains the possible overshoot.
  The `MAX_QUERY_BYTES` comment records its use by Storage v1 gRPC.
- The shared diagnostic helper defers building disabled debug events for connections,
  task cancellations, authorization denials and catalog reader fallback.
- The public contract review links to the catalog upgrade guide for schema history.

| Check | Command | Result |
| --- | --- | --- |
| Formatting | `cargo fmt --check` | Passed. |
| Header rejection and diagnostic threshold | `cargo test --locked --workspace --no-fail-fast` | Both tests passed within the workspace suite. |
| Ledger and generated matrices | `cargo xtask compatibility check` | Passed for 611 feature rows, 401 parameter locations and 357 schema fields. |
| Changed prose | `npx --yes markdownlint-cli2 AGENTS.md docs/en/design.md docs/en/development.md docs/en/evidence/rust-hardening.md docs/en/native-binary.md docs/en/public-contract-review.md docs/en/slices/rust-hardening.md docs/en/slices/xml-put-object.md docs/ja/development.md` | Nine files, zero issues. |
| Generated views | `npx --yes markdownlint-cli2 --config docs/generated-views.markdownlint-cli2.jsonc docs/en/feature-matrix.md docs/ja/feature-matrix.md` | Two files, zero issues. |
| Documentation checks | `bash scripts/check-docs.sh` | Passed, including four CLI help tests, the environment namespace, generated matrices and release documentation checks. |

Limits

- The HTTP/1 test covers rejection at 40 KiB. Hyper checks the 16 KiB threshold while
  the request head is incomplete, so a read that completes it can exceed the threshold.

## HTTP/1 read buffer at 64 KiB

On 2026-11-26, `cargo test --locked --lib -- server::protocol_tests::http1_enforces_the_request_head_buffer_limit`
passed one test on the 64 KiB source. The HTTP/1 service accepted a request carrying
a 40 KiB header value with status 200 and rejected a 160 KiB value with status 431.

## Error model and wire goldens, 2026-11-27

The workspace run at `328b3069f` passed 4,179 tests with
`cargo test --locked --workspace --no-fail-fast`. The one ignored test
requires an explicitly started local Pub/Sub emulator. The JSON, XML and
Storage v2 error fixtures, stored completion bytes, replay fingerprints and
bucket defaults passed with no changes to their expected bytes.

The error tests check the concrete causes of storage and adapter failures,
the text that the CLI and import journal expose, and the documented cases
where callers can print and inspect the same cause. The verification entry
for this run lists the test IDs observed in its output.

With the source-format lint using reasoned suppressions, a separate workspace
run passed 4,184 tests, with the same Pub/Sub case ignored. The gate counted
four TLS suppressions and zero new violations. Tests confirmed that changing
a source-printing format to transparent makes its suppression stale. The CLI
save and bucket-name errors exposed the same concrete causes they formatted,
and gRPC conversion preserved the underlying storage source.

## Public facade, 2026-11-28

`just check` passed on the source that keeps every library module private
except `app` and `testing`. Its Rust lane passed 4,189 tests with the same
Pub/Sub case ignored. The production gate counted zero new violations, 70
ratcheted findings and nine reasoned suppressions on the host, and zero new
Clippy violations for `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and
`x86_64-unknown-linux-musl`. The ledger check validated 611 feature rows.

The library-surface test confirmed that `src/lib.rs` declares only `app` and
`testing` as public. The compose parsing tests passed from their new place in
the library, and the source tree predicates passed in their own library test
beside the import test they came from. `DurationError::Number` reported its
own text with the `ParseIntError` as its source.

An earlier `just check` on the same source failed one test,
`obj_http_trickled_resource_body_renews_body_inactivity`, with a 503 after the
500 ms request deadline, while 4,184 others passed. The test passed five runs
alone and a run of its whole `it_protocol` binary, and the repeated
`just check` passed it.

## Foundation moves, 2026-11-28

`just check` passed on the source that parses RFC 3339 text in `time_format`
instead of `import::codec`. Its Rust lane passed 4,191 tests with the same
Pub/Sub case ignored. The production gate counted zero new violations, 69
ratcheted findings and nine reasoned suppressions on the host, after the
`src/object.rs` layer finding left the baseline, and zero new Clippy
violations for the three other targets. The ledger check validated 611
feature rows.

The parser's tests passed from `time_format`. The import codec tests that
parse bucket, retention and custom times passed with import's own timestamp
failures as codec error kinds, and the platform range failure kept its text
and cause. Two new codec tests confirmed that the Go zero time still reads as
unset and that names still escape as Go's `PathEscape` does. A Clippy probe
added to the parser module and then removed confirmed that the module rejects
`unwrap` and `expect`.

## Model value types, 2026-11-28

`just check` passed on the source that moves `CompatProfile` to `profile`,
`TrustedCaller` to `auth`, the DNS name and reserved path checks to `url`, and
`AdminGrant` with its `Origin` to `bucket`, and that checks project IDs with the
`auth` validators instead of a JSON wrapper. Its Rust lane passed
4,191 tests with the same Pub/Sub case ignored. The production gate counted
zero new violations, 57 ratcheted findings and nine reasoned suppressions on
the host, after twelve layer findings in `bucket`, `bucket::name`,
`bucket::resource`, `auth::built_in`, `auth::policy_input`, `url` and
`storage::catalog::policies` left the baseline, and zero new Clippy
violations for the three other targets. The ledger check validated 611
feature rows.

The moved `validate_dns_name` and `reserved_path` bodies were identical to
the originals. The `InvalidDnsName` text test passed from `url`, and the
project identifier test passed from the policy input test module. The
`storage::admin` compile-fail doctests passed. A probe that removed the
reasoned exception on the one function that mints administrative grants made
`cargo xtask lint` report its `AdminGrant::new` call as a disallowed method,
so the `clippy.toml` entry resolves the crate-local path.

## JSON-owned rules, 2026-11-28

`just check` passed on the source that moves `Projection` to `acl`, the
derived component count to `object::derived`, and the virtual-host
authority helpers to `config::domains`, and that converts bucket
initialization entries through `bucket::resource::parse_insert` instead of
the JSON body parser. Its Rust lane passed 4,192 tests with the same Pub/Sub
case ignored; the new test is the `object::derived` component count test.
The production gate counted zero new violations, 45 ratcheted findings and
nine reasoned suppressions on the host, after twelve layer findings in
`storage::catalog::resumable`, its options, `storage::catalog::rewrite`,
`bucket_init`, `config::draft`, `config::runtime` and
`notification::event` left the baseline, and zero new Clippy violations for
the three other targets. The ledger check validated 611 feature rows.

The moved bodies of `bucket_for_authority`, `split_virtual_host`,
`virtual_host_api_authority` and `request_authority` were identical to the
originals. The initializer tests and the XML authentication suite passed
with the conversion and the authority helpers in their new places. No test
reaches the defensive size branch in `bucket_init::records()`, so its
equivalence with the former `serde_json::to_vec` measurement rests on the
entry's field types and on `preserve_order`.

## Notification renderer, 2026-11-28

`just check` passed on the source in which `notification::event` renders a
`JSON_API_V1` payload through `notification::JsonApiObject`, which the JSON
adapter implements for `ObjectRecord` with the former `noAcl` rendering and
empty endpoint, and encodes it with the foundation `base64::encode`. Its Rust
lane passed 4,192 tests with the same Pub/Sub case ignored; no test was added,
because the payload is unchanged. The payload field order test in
`json::object_tests` and the notification outbox tests, which build their
expected data through `json::object_resource` and `json::base64`, passed
through the trait. The production gate counted zero new violations, 43
ratcheted findings and nine reasoned suppressions on the host, after the two
`notification::event` layer findings left the baseline, and zero new Clippy
violations for the three other targets. The ledger check validated 611
feature rows.

## `auth` split and `HmacKeys`, 2026-11-28

`just check` passed on the source in which `auth::signature` looks up HMAC
keys through `HmacKeys`, which `Catalog` implements, and `config::auth` reads
the identity document, holds both forms to 16 MiB and names the setting in
`IdentityError`, so `Auth::load` parses bytes and `RegistryError` holds only
what parsing rejects. `AuthProfile<D>` and `Verification` live in
`auth::profile`, and `src/auth/mod.rs` is split into `permission`, `choices`,
`error`, `identity`, `registry`, `authenticate` and `auth/tests.rs`, whose
re-exports are listed except the permission constants that a macro defines.
A sorted-line comparison of the former `mod.rs` with
the split files showed only module docs, declarations, re-exports, imports
and one rewrapped signature. Its Rust lane passed 4,193 tests with the same
Pub/Sub case ignored, one more than before: `config::auth::error_text_and_sources`
checks the text and source of each `IdentityError` variant, which
`auth::error_text_and_sources` and the `RegistryError` text test no longer
cover. `config::auth::tests::registry_file_read_is_bounded`, moved from
`auth::tests`, passed with its assertions unchanged. The invalid registry
documents still fail in `auth` without echoing tokens, and the configuration
load test names the setting for document, entry, syntax, public key and
project failures. The production gate counted zero new violations, 39
ratcheted findings and nine reasoned suppressions on the host, after the
layer findings of `src/auth/mod.rs` and `src/auth/signature/{policy,streaming,verify}.rs`
left the baseline, and zero new Clippy violations for the three other
targets. The ledger check validated 611 feature rows.

## `service`, part one, 2026-11-28

`just check` passed on the source in which the request pieces that the JSON,
XML and gRPC adapters share live in `service` instead of `server`:

- range and transcoding negotiation in `service::media`;
- the request and response bodies in `service::body`, with `chunk_body` and
  `object_body`;
- request activity and catalog waits in `service::activity`;
- `State` and its work pools in `service::state`, with the XML CORS warnings in
  `service::cors_warnings` and the gRPC read handles in `service::read_handles`;
- the bucket, ACL and retention access checks in `service::access`;
- the request context in `service::context`;
- upload driving, `stream_upload` and `await_session_upload` in
  `service::upload_drive`;
- the copy engine in `service::copy`.

`AclAccess` moved to the `acl` model, where `AclKind::permission` selects the
IAM permission of an ACL read or write for the JSON handlers, the
`projection=full` renderers, the upload replay snapshot and the shared checks.
A review compared each moved body with the original and found no behavior
change.

Its Rust lane passed 4,193 tests with the same Pub/Sub case ignored; no test
was added or removed. The tests moved with the code they cover:

- The tests of `server::deadline_claim_tests` now live in
  `service::activity::tests` and `server::deadline_tests`.
- The body, CORS warning, read-handle and work-pool tests live in the modules
  that own those types.
- The range tests moved from `json::object_tests` to `service::media::tests`,
  and the copy tests to `service::copy::tests`.

Three tests changed their setup only:

- `ObjectActivity` keeps its fields private, so the inactivity-limit test
  builds its request stages through the test-only `ObjectActivity::in_stage`.
- A batch part test starts its object deadline through `start_object`.
- The four `await_session_upload` tests in
  `service::upload_drive::session_wait_tests` start their request deadline
  through `TimeLimit::deadline` on the paused clock.

Their assertions are unchanged. JSON-OBJECTS-003, JSON-OBJECTS-005,
RPC-STORAGE-016, BEHAVIOR-OBJECT-014, BEHAVIOR-OBJECT-016,
BEHAVIOR-OBJECT-023, BEHAVIOR-RPC-004, DESIGN-100, DESIGN-105 and AUDIT-010
record this run for the moved and changed tests they list.

The production gate counted zero new violations, 7 ratcheted findings and
nine reasoned suppressions on the host. The 32 layer findings of the gRPC and
XML adapters on `server` left the baseline. The cross-target checks counted
zero new Clippy violations for the three other targets. The ledger check
validated 611 feature rows.

## `service`, part two, 2026-11-28

`just check` passed on the source in which the resumable engine that the JSON
and XML session URIs share lives in `service` instead of `server`:

- the engine (`create_session`, `transfer`, chunk planning, the 308 reply and
  the session write) in `service::resumable`, with the session URI's
  `Content-Range` parsing and `final_options` in
  `service::resumable::session_headers`;
- the object request header rules that the engine applies to every session
  request (`single`, `unsigned`, `upload_content_type`,
  `validate_keyed_object_headers`, `EtagConditions` and
  `validate_read_condition_headers`) in `service::object_headers`;
- the destination and source customer-key readers in `csek::request_key` and
  `csek::source_key`, which the JSON and XML handlers call instead of their
  own copies.

The stored JSON completion stays with the JSON API behind traits that the
engine defines. The JSON adapter implements `StoredCompletion` for
`ObjectRecord`. The JSON session handler implements `CompletionAnswer` for
`ResumableOptions`; its `AnswerView` rebases stored links, adds the full
projection's ACL and applies the field selection. XML session URIs answer
through the same view as before. `SessionUri` replaces the optional object
name that told the two session URIs apart. A review compared each moved body
with the original and found no behavior change.

Its Rust lane passed 4,193 tests with the same Pub/Sub case ignored; no test
was added or removed. Three tests moved with the code they cover:

- `json_completion_keeps_the_text_stored_in_sqlite` moved with the completion
  renderer from `server::resumable::tests` to `service::resumable::tests`.
- `a_non_text_first_resumable_header_wins_over_repetition` moved with `single`
  to `service::object_headers::tests`.
- `final_metadata_errors_follow_the_request_header_order` moved with
  `final_options` to `service::resumable::session_headers::tests`.

Two tests changed:

- `a_session_opened_through_one_host_completes_through_another` also cancels
  the completed session through another address and checks the links of the
  stored resource that the refusal answers with. Passing `Links::ThisRequest`
  on that path made it fail; that change was reverted.
- `json::error::golden_tests::every_error_keeps_its_json_response` calls
  `final_options` at its new path; its golden output is unchanged.

DESIGN-057, UX-003 and DESIGN-105 record this run for the moved and changed
tests they list.

The production gate counted zero new violations, 6 ratcheted findings and
nine reasoned suppressions on the host. The layer finding of
`xml/resumable.rs` on `server` left the baseline. The cross-target checks
counted zero new Clippy violations for the three other targets. The ledger
check validated 611 feature rows.

## gRPC listener, 2026-11-28

`just check` passed on the source in which the gRPC listener's HTTP/2
connection driver lives in `server::grpc_listener` instead of `grpc`:
`serve_connection`, `Transport`, the connection phases, stream tracking, the
response body guard, the HTTP/2 builder, the shutdown grace and the client
advice. `grpc` keeps `StorageRouter`, which the driver hands each call. A line
diff against `main` found the moved code identical except for four visibility
changes: `serve_connection` is visible only to `server`, and `StorageRouter`,
its `new` and its `route` are crate-visible for the driver.

Its Rust lane passed 4,193 tests with the same Pub/Sub case ignored; no test
was added or removed, and no test body changed. 33 tests moved from
`grpc::tests` to `server::grpc_listener::tests`: the 26 connection tests, the
3 TLS transport tests under `transport` and the 4 call metadata tests under
`call_metadata`. The Storage memory tests and
`upload_chunks_split_message_data_at_channel_chunk_size` stay in
`grpc::tests`. `a_panicking_read_resets_its_http2_stream` calls the stream
reset helper at its new path.

BEHAVIOR-RPC-001, BEHAVIOR-RPC-005 and DESIGN-104 record this run for the 25
moved tests they list.

The production gate counted zero new violations, 5 ratcheted findings and
nine reasoned suppressions on the host. The layer finding of `grpc/mod.rs` on
`server` left the baseline, and the test-clock row of the connection tests
moved to `src/server/grpc_listener/tests.rs` with the same count of 5. The
cross-target checks counted zero new Clippy violations for the three other
targets. The ledger check validated 611 feature rows.

## XML read, 2026-11-28

`just check` passed on the source in which the XML object GET, HEAD and
DELETE live in `xml::read` instead of `server::xml_read`. The read pieces that
the JSON and XML reads share moved to `service` first: `server::gzip` to
`service::gzip`, `body_read_ahead` and the two `Content-Range` writers to
`service::media`, and the `object_body` wrapper to `service::object_body`.
Their bodies are unchanged; the gzip items became crate-visible.

Its Rust lane passed 4,193 tests with the same Pub/Sub case ignored; no test
was added or removed, and no assertion changed. The four gzip tests moved with
their module from `server::gzip::tests` to `service::gzip::tests`. The two
routed read tests, `xml_read_validators_wrap_routed_public_and_virtual_host_responses`
and `encrypted_head_validators_do_not_bypass_data_key_checks`, create objects
through the JSON API and read them through `server::routing`, so they stay in
the transport as `server::xml_read_tests`; they import what they use instead
of the adapter's glob.

BEHAVIOR-OBJECT-017, EXT-XML-012 and EXT-XML-017 record this run for the moved
tests they list.

The production gate counted zero new violations, 5 ratcheted findings and nine
reasoned suppressions on the host; the `text::io_error_other` exception of the
gzip error moved with its file. The cross-target checks counted zero new Clippy
violations for the three other targets. The ledger check validated 611 feature
rows.

## JSON handlers, 2026-11-28

`just check` passed on the source in which the JSON API operation handlers live
in `json::handler` instead of `server`: `acl`, `buckets`, `notifications`,
`objects` with its submodules, `project_resources`, `resumable` and `rewrite`,
the route parser as `json::handler::route` with its table of refused routes,
the per-route dispatch of `server::routing`, and the request checks and
resource responses that `src/server.rs` held for them. `server::routing` hands
a parsed JSON route to `json::handler::respond`. `ProtocolUpload` and
`session_path_prefix` moved to `json::resumable`, and `has_body` to
`service::body`. Their bodies are unchanged; `JsonRoute`, `json_response`,
`refuse_authenticated` and `ALLOWED_RESOURCES_VARY` became crate-visible.

Its Rust lane passed 4,193 tests with the same Pub/Sub case ignored; no test
was added or removed, and no assertion changed. The handler tests moved with
their modules, and the unsupported-route test reads the pinned Discovery
inventory through one more `..`. The unit tests of `has_body`,
`require_empty_body` and `not_modified_response` moved from
`server::protocol_tests` to `service::body::tests` and `json::handler::tests`.
The ACL projection tests still send requests through `server::routing`, which
became crate-visible for its test-only driver.

No ledger test ID changed. BEHAVIOR-COMMON-005 records this run for the moved
ACL test it lists.

The production gate counted zero new violations, 5 ratcheted findings and nine
reasoned suppressions on the host, and the test-clock baseline did not change.
The cross-target checks counted zero new Clippy violations for the three other
targets. The ledger check validated 611 feature rows.

## `server.rs` split, 2026-11-28

`just check` passed on the source in which `src/server.rs` keeps only the
module declarations, the public re-exports and `Shared`. The accept loop, the
HTTP/1 connection, the deadline policy, the slot reclaim and the probes moved
into `server::accept`, `server::connection`, `server::deadline`,
`server::slots` and `server::probe`, and `unknown_route` into
`server::routing`. Their bodies are unchanged; items that a sibling module or
a test now reaches became `pub(super)`. The management, batch and ingress
modules import the service items and `RESOURCE_BODY_LIMIT` from `service` and
`bounded_body` instead of through `server`.

Its Rust lane passed 4,193 tests with the same Pub/Sub case ignored; no test
was added or removed, and no assertion changed. `server::deadline_tests`,
`server::drain_tests`, `server::reclaim_tests` and
`server::upload_frame_tests` became the `tests` modules of `deadline`,
`accept`, `slots` and `connection`, and only their imports changed.

No ledger test ID changed, because the ledger names these tests without a
module path. BEHAVIOR-RPC-005 and AUDIT-010 record this run for the moved
tests they list.

The production gate counted zero new violations, 5 ratcheted findings and nine
reasoned suppressions on the host. The test-clock baseline row of the drain
tests moved to `src/server/accept/tests.rs` with the same count. The
cross-target checks counted zero new Clippy violations for the three other
targets. The ledger check validated 611 feature rows.

## Config documents, 2026-11-28

`just check` passed on the source in which the read and parse of the buckets
document live in the settings layer. `ParsedDocument`, `parse_document`, the
file read, the parse as one JSON value and the document limits moved from
`bucket_init` to `config::buckets_document`, and the `buckets` shorthand
moved to `config::buckets_document::shorthand`. Their bodies are unchanged;
the limits and helpers that `bucket_init` and its tests reach became
`pub(crate)`.

Its Rust lane passed 4,194 tests with the same Pub/Sub case ignored. The one
added test, `lint::ratchet::tests::the_layer_rules_take_no_baseline_row`,
checks that a baseline row for either layer rule fails to load and that
`--baseline` records none. The shorthand tests moved with their file, and no
assertion changed.

No ledger test ID changed, because the ledger names the shorthand tests
without a module path. DESIGN-062 records this run for them. With its last
five findings gone, `text::layer_dependency` graduated to zero tolerance:
`RATCHETED_TEXT_RULES` is empty and `xtask/lint-baseline.txt` holds only its
header. DESIGN-105-LAYERS passes on this run.

The production gate counted zero new violations, zero ratcheted findings and
nine reasoned suppressions on the host. The test-clock baseline did not
change. The cross-target checks counted zero new Clippy violations and zero
ratcheted findings for the three other targets. The ledger check validated
611 feature rows.

## `fsutil` per OS, 2026-11-28

`just check` passed on the source in which `src/fsutil.rs` keeps the shared
types and the functions that pick a platform's module with `cfg_select!`:
`open_directory`, `stat_identity`, `uncached_identity`, `sync_ordered`,
`clone_into`, `read_at`, `read_cached_at` and `read_source_metadata`.
`fsutil::unix` took the errno reset, `NodeId`, the descriptor-relative open,
the exclusive rename with its link fallback and the xattr read.
`fsutil::linux` took `statx`, the `FICLONE` clone and `preadv2`.
`fsutil::apple` took `F_BARRIERFSYNC` and the macOS `fclonefileat` clone.
`fsutil::windows` took the directory handle, the file identity and
`MoveFileExW`. The bodies are unchanged apart from paths and visibility.

Its Rust lane passed 4,194 tests with the same Pub/Sub case ignored; no test
was added or removed, and no assertion changed. The rename fallback and xattr
errno tests moved to `fsutil::unix::tests`, and the lookup tests call the
parent's `uncached_identity`. The host runs the macOS code; the Linux and
Windows modules were compiled and linted for their targets by
`scripts/check-cross.sh`, whose tests run on those platforms only in CI.

No ledger test ID changed, because the ledger names these tests without a
module path. DESIGN-072 records this run for the moved xattr errno test and
the lookup test whose call changed.

The production gate counted zero new violations, zero ratcheted findings and
nine reasoned suppressions on the host. The test-clock baseline did not
change. The cross-target checks counted zero new Clippy violations and zero
ratcheted findings for Windows MSVC, Linux GNU and Linux musl. The ledger
check validated 611 feature rows.

## Protobuf crate, 2026-11-28

`just check` passed on the source in which `src/grpc/generated` is the
`grpc-generated` workspace crate. A hand-written `Cargo.toml` and `lib.rs` sit
next to the generated files, and the crate depends only on `prost`,
`prost-types`, `tonic` and `tonic-prost`. `grpc-codegen` generates every
protobuf map as a `BTreeMap`. Its Rust lane passed 4,196 tests with the same
Pub/Sub case ignored, two more than the previous run:

- `grpc::v2::stored::tests::completions_decode_alike_whatever_order_their_metadata_was_written_in`
  decodes the populated completion text with its two metadata entries
  swapped, as an earlier release could have stored it, and gets the same
  object.
- `lint::layers::tests::naming_the_generated_protobuf_crate_names_the_grpc_adapter`
  shows that `text::adapter_dependency` and `text::layer_dependency` count a
  use of `grpc_generated` as naming `grpc`. A JSON or storage file that names
  the crate is reported, while the gRPC adapter and the transport may name it.

The completion golden now pins the populated record with both of its metadata
entries. The Storage v2 status golden now pins the detail bytes the server
sends, ten of them with several `ErrorInfo` metadata entries. Regenerating
that golden changed only its header line, so those bytes equal the key-order
encoding the test used to build by re-encoding each detail. Three runs of the
completion test encoded the populated record to the same text.

`bash scripts/test-grpc-codegen.sh` passed: its fixture accepts matching
output and the hand-written crate files, and rejects a changed protobuf
source, a stale generated file and a leftover one.
`CARGO_BUILD_JOBS=4 bash scripts/check-grpc-codegen.sh` passed with protoc
36.2 on the host: the 24 pinned digests matched, and the regenerated Rust
equaled the committed files. DESIGN-096 records both runs. DESIGN-105 records
the `just check` run for the two added tests and the two goldens that changed.
It lists the completion test under `DESIGN-105-PROTOCOL` and the lint test
under `DESIGN-105-LAYERS`.

The production gate counted zero new violations, zero ratcheted findings and
nine reasoned suppressions on the host. The test-clock baseline did not
change. The cross-target checks counted zero new Clippy violations and zero
ratcheted findings for Windows MSVC, Linux GNU and Linux musl. The ledger
check validated 611 feature rows.

One build measurement was taken on an Apple M4 Pro with 14 logical CPUs, with
Rust 1.100.0, while no other build or test ran. Each side used a detached
worktree and an empty target directory, and ran `cargo build --locked
--offline` once. It then inserted a comment line at the top of
`src/grpc/v2/convert.rs` and built once more. These are single runs, recorded
as facts rather than as a baseline.

| Build | `main` before the change (2411dfb1d) | This change |
| --- | --- | --- |
| Clean dev build, wall clock | 44.06 s | 46.19 s |
| Clean dev build, user CPU | 211.18 s | 225.10 s |
| Incremental build after the edit, wall clock | 4.66 s | 4.00 s |
| Incremental build after the edit, user CPU | 4.10 s | 3.55 s |

The incremental build recompiled only `gcs-mimic` on both sides. On this
change that crate no longer contains the generated code.

## Test layout, 2026-11-29

`just check` passed on the source in which a module's tests live in
`foo/tests.rs`, or in files under `foo/tests/`, declared by
`#[cfg(test)] mod tests;`. The 44 `*_tests.rs` files and 7 `*_tests/`
directories moved under the `tests` module of the module they sat beside:

- `foo/bar_tests.rs` became `foo/tests/bar.rs`, declared from `foo/tests.rs`,
  and the files of `foo/bar_tests/` moved to `foo/tests/bar/`, golden data
  included.
- The ACL snapshot, blob-store durability and XML error golden tests, the only
  tests of their modules, became `acl/tests.rs`, `blob_backend/tests.rs` and
  `error_mapping/tests.rs`. `appendable/tests/owner_tests.rs` became
  `appendable/tests/owner.rs`.
- Eleven inline `mod tests { .. }` blocks that gained children moved
  unchanged into `foo/tests.rs` first, in a commit of their own.

Only paths and visibility changed in the moved code. Each `super::` chain in a
moved file gained one step, and the signing fixtures one `../`. The golden
paths, and the test names that three tests pass with `--exact` to the child
process they start, name the new modules; each name is in the test list.
`json::tests`, `error::tests` and `storage::failure::tests` are `pub(crate)`
so that other modules reach the shared fixtures, and the catalog fixture
`bucket` is `pub(in crate::storage)`. Under `storage::catalog::tests::memory`,
the `appendable` and `resumable` tests now shadow the catalog modules of those
names, so the appendable test names `catalog::appendable` and
`catalog::resumable` by path. The three error goldens changed only their
header lines, which name the test that writes them and the command that
rewrites them. The `.gitattributes` pattern that checks them out with LF now
matches `src/**/tests/**/*.txt`. Under the old `golden_tests/` pattern, a
checkout with `core.autocrlf=true` converted all three to CRLF, and the
Windows portability job failed on them; with the new one, none has a
carriage return.

The library listed 2,861 tests before both commits and after each. After the
move, every name was the old one with its module path mapped, and the 477
moved tests passed. Its Rust lane passed 4,234 tests with the same Pub/Sub
case ignored, two more than the previous run:

- `lint::test_layout::tests::names_where_test_files_and_directories_go`
  checks where a `*_tests.rs` file and a `*_tests/` directory go, beside a
  module and at any depth inside a `tests/` directory, and that the test
  layout, a file named like `contests.rs` and data files are not reported.
- `lint::test_layout::tests::reports_each_test_file_and_directory_in_the_tree`
  builds a small tree in a temporary directory and gets exactly its two
  `*_tests/` directories and one `*_tests.rs` file back, in path order.

`layout::test_files` runs in `cargo xtask lint`. With an empty
`src/storage/stray_tests/` directory in place, the gate failed and named
`src/storage/tests/stray/`. The check and `production_file` share one walk
of the source tree and one test of whether a path lies in a `tests/`
directory, and the ratchet and layout tests share one temporary root. The
gate no longer reads a `*_tests` name as test code.

The ledger renamed the IDs of the moved tests in 318 lines: rows, acceptance
cases and earlier verification records. The commands of earlier runs stay as
they were run. DESIGN-105 records this run for the two added tests and the
Rules table test, under `DESIGN-105-LINTS`. The slice plans, the Japanese
gRPC object I/O page, the gap ledger and the public contract review name the
new paths; dated evidence keeps the old ones.

The check covers only `*_tests` files and directories. Ten test-only modules
declared under other names outside a `tests/` directory, such as
`grpc/v2/update_copy/request_refusals.rs`, and 46 inline `tests` modules
over 200 lines stay in place; the slice plan lists them.

The production gate counted zero new violations, zero ratcheted findings and
nine reasoned suppressions on the host. The test-clock baseline rows of the
two resumable test files moved with the same counts. The cross-target checks
counted zero new Clippy violations and zero ratcheted findings for Windows
MSVC, Linux GNU and Linux musl. The ledger check validated 611 feature rows.

## Final source, 2026-11-29

This is the final verification on the integrated source. The Catalog round
trips, Body I/O, Types and Catalog structure phases have no section of their
own. This run is their evidence: it links their tests to the acceptance cases
and runs them on the final source.

What changed:

- **A flaky test.**
  `storage::tests::resumable_lifecycle::scheduler_retries_failed_cleanup_and_clears_its_error_after_repair`
  ran a maintenance pass by hand while the scheduler, woken by the clock, ran
  its own. When the scheduler's pass held the expired session, the pass run by
  hand skipped it as busy and succeeded. With 16 copies of the test binary
  running at once, it failed 9 times in 1,280 runs. It had failed five CI
  runs since 2026-11-28, four of them on `main`, the last at `1cc24ac45`.
  The test now waits for the scheduler to record the failed cleanup, and
  it passed 1,280 runs under the same load.
  `cleanup_failure_is_visible_durable_and_retryable_without_losing_the_slot`
  still covers a failing pass run by hand.
- **The consolidation table.** Three of its rules still had a second
  implementation:
  - Each adapter wrote the 1,000-entry listing cap as a literal or a constant
    of its own: the JSON object, bucket and HMAC key listings, the XML object,
    multipart and bucket listings, and the gRPC page size. Each now reads
    `page_token::MAX_PAGE`.
    The catalog's own read limits and the gRPC refusal text that names 1000
    keep their values.
  - The uniform-access bucket ACL refusal had two names for one text.
    `json::buckets::UNIFORM_ACCESS_UPDATE_BUCKET_ACL` is now the only one.
  - The legacy gRPC object hid the hashes of an encrypted object with a check
    of its own. It now asks `StoredHashes::keyless`. The legacy API refuses
    encryption parameters, so the answer is the same.
- **The ledger.** The ten pending cases link the tests of the finished slices
  and pass. The row gains 175 test IDs, a `just check` record for them and a
  `just check-sdk` record for its Go tests. Acceptance is `COMPLETE`. The row
  stays `PARTIAL` because its dependencies, DESIGN-070 and DESIGN-098, are not
  implemented.
  - The errors case now states what the error model section requires of
    `ApiError`: private fields in the JSON adapter, and no name in domain code
    or in the XML and gRPC adapters. The HTTP transport in `src/server` and
    the `testing` facade still name it.
  - The bare ID `error_text_and_sources` named the binary's test, which moved
    to `app::error_text_and_sources` with the public facade. The case, the row
    and the 2026-11-27 record use the new name.

| Case | Linked tests show | Not covered |
| --- | --- | --- |
| `DESIGN-105-GOLDENS` | The 12 error, persisted-format and bucket-default goldens pass on the final source. | — |
| `DESIGN-105-READ-ROUTING` | `assert_point_read` runs each moved read three ways: on the pool, behind an exclusive reservation, and on a reader with no catalog, which falls back to the writer. It checks the job counts of each way, and that no pooled read answered `SQLITE_READONLY`. Each check sees the committed write. `Catalog::close` repeats the read-only check in every library test that closes a catalog. | — |
| `DESIGN-105-ROUND-TRIPS` | Tests pin the counts after the change for every counted row: XML part and completion, maintenance, reclamation, bucket creation and notification configuration, delete and upload authority, the ACL projections, rewrite, admin batch cleanup, the outbox poll, the moved point reads and the lifecycle page. | The writer settings, `get_ref` and read cache rows change CPU, allocations or `close(2)` calls, not job counts; `a_catalog_write_releases_the_cached_descriptors` checks that the stale files close off the catalog thread. The counts before the change are the design's measurements, which no test reruns. |
| `DESIGN-105-BODY-IO` | Each durable path has a failed write, a failed sync, a crash snapshot and a power-loss snapshot: the single-request upload behind `put_object_prechecked`, the resumable write, the XML part and assembly, the derived advance, compose and the single-source copy. Stalled uploads leave blocking workers free, and a cancelled copy stops at its next buffer. The multipart parser streams large media with a bounded carry between frames. | JSON media and multipart, XML PUT and POST, and gRPC writes all reach `put_object_prechecked`, and gRPC resumable writes reach `write_resumable_session`. Only the JSON media upload is snapshotted, and gRPC has no fault test of its own. No test counts blocking-pool jobs per copy. |
| `DESIGN-105-PROTOCOL` | Multipart and batch framing, `ReadObject` message sizes, cancellation, ranges and checksums, and the smaller items: the gRPC resumable tail, the query parsed once, signed URLs over the raw query, ACL subjects only for `projection=full`, the diagnostics level check, the XML writer, the JWT cache, gRPC intake hashing, the HTTP/1 head limit and the 64 KiB read buffer. | Allocation-only items have no test: boxing the `ReadObject` body once, the gRPC resumable tail reservation, and trying a read already at hand. |
| `DESIGN-105-ERRORS` | The three goldens and the gRPC domain tests map every variant. The `error_text_and_sources` tests pin each error's text and source, joining a chain writes adjacent equal messages once, and `text::error_displays_source` refuses a format that prints its source. `text::io_error_other` and the suppression tests cover the remaining exceptions. The layer rules keep domain code and the XML and gRPC adapters from naming `ApiError`. | The transport and the `testing` facade name `ApiError`, as the case states. |
| `DESIGN-105-TYPES` | `Generation`, `Metageneration`, `CustomTime`, stored completions, bucket and object keys, session identifiers and configuration assembly and diagnostics, with the persisted-format goldens. | Both `BucketKey` constructors keep the name as given, so they agree by construction; no test compares them. |
| `DESIGN-105-RULES` | Each of the 17 rows has one implementation, and a test covers it. | The table's own exceptions stay: each adapter keeps its token messages, XML copy refuses any idempotency token, and `xtask` keeps its own date code. |
| `DESIGN-105-LINTS` | The Rules table test, the workspace deny test, the `text::io_error_other` and test layout tests, and 19 property tests of the listed parsers. `clippy.toml` lists `serde_json::Map::remove`, `Map::remove_entry`, `Mutex::lock`, `RwLock::read` and `RwLock::write` under `disallowed-methods`. | No test reads `clippy.toml`. |
| `DESIGN-105-LIFECYCLE` | The catalog installs its authentication profile and parent policy at open. Close and shutdown wait for tracked work and start none, and a panicking task still releases its shutdown token. | The catalog has no setter for its options, and no test asserts that they cannot change after open. |

| Check | Command | Result |
| --- | --- | --- |
| Shared checks | `just check` | Passed in 372 s at `f39d451e0`, with this section uncommitted. The production gate counted 0 new violations, 0 ratcheted findings and 9 reasoned suppressions on the host, and 0 new Clippy violations and 0 ratcheted findings for Windows MSVC, Linux GNU and Linux musl. All 15 test binaries and the doctests passed, including 2,861 library tests |
| SDK suites | `just check-sdk` | Passed in 43 s: Go (96 top-level tests; `TestV2RSASignedTransfers` needs HTTPS and is skipped), Ruby 4.0.10, Node.js current and 8, Python 3.15.2, PHP 8.5.13, Java, .NET 10 and 11, and the official Rust SDK with `arrow-object-store` |
| Scorecard | `bash sdk-scorecard/run.sh gcs-mimic` | 100/100, core 100/100, in 517 s on a clean tree at `f39d451e0`: Go 66/66, Ruby 57/57, Node.js 59/59, PHP 60/60, Python 63/63, Java 79/79, .NET 72/72, Rust 54/54 and C++ 61/61, with 10 cases n/a |
| Flaky test | the library test binary with `--exact`, 16 loops at once | 9 failures in 1,280 runs before the fix; 0 in 1,280 after it |
| Linked test IDs | `cargo test --locked --workspace -- --list` | Every linked ID names one listed test |
| Ledger and matrices | `cargo xtask compatibility check`, `cargo xtask compatibility render` and `cargo test --locked -p xtask` | Passed, 611 feature rows; the matrices did not change |

`cargo xtask dependencies check` was not run.
