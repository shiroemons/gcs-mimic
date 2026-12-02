# gcs-mimic implementation rules

gcs-mimic is an independent Google Cloud Storage emulator written in Rust. It targets local development and integration tests: the version-pinned official SDKs must work against it, with fake-gcs-server-inspired ergonomics. Byte-for-byte parity with Cloud Storage and a complete fake-gcs-server superset are not goals; `docs/en/roadmap.md` ("Scope") defines the product profile.

## Scope and workflow

- Read `README.md`, `docs/en/design.md`, `docs/en/roadmap.md`, `docs/en/compatibility-policy.md`, `docs/en/dependency-policy.md`, `docs/en/getting-started-spec.md`, `compatibility/features.json`, and the requested feature's sources before editing.
- Implement one small end-to-end feature slice at a time. Follow the requested IDs; if none are supplied, choose the next unblocked slice from the roadmap and announce its concrete scope.
- Inspect existing code and preserve unrelated changes. Add the smallest required dependency, not an entire milestone by implication.
- Decide behavior by what the version-pinned official SDKs send and accept, then by current official Google documentation, the Discovery copies in googleapis repositories and googleapis protobuf definitions. fake-gcs-server and storage-testbench are comparison implementations, not authoritative specifications.
- Pin upstream source revisions, content digests, protocol versions and SDK versions. Reconcile `compatibility/gaps.json` before implementing affected features. Discovery presence alone does not establish GA availability.

## Latest stable dependencies

- Use the latest verified stable Rust, supported edition, and non-yanked non-prerelease releases of chosen libraries. Check official releases at bootstrap, slice start and before release; do not use remembered versions as the baseline.
- Adopt breaking major library updates through deliberate migrations. A normal `cargo update` within old manifest ranges is not proof that every direct dependency is current.
- Record the verified exact Rust toolchain, committed application and example lockfiles, and actual Docker digests. Reproducible pins must advance through tested updates.
- Detect security advisories immediately through GitHub Dependabot alerts, apart from the weekly schedule. Fix an alert on a release input without waiting for the weekly run; an alert confined to development-only manifests (SDK suites, scorecard probes, examples) joins the weekly refresh. The adoption rules below still apply to the fix. Inputs the dependency graph does not list, such as container images, toolchain pins, OS packages and checksum-pinned archives, rely on the weekly check.
- Implement weekly scheduled update detection for the actual dependency ecosystems, compiler and container inputs, plus the explicit checks at slice start and before release. A temporary upstream incompatibility or availability gap requires a recorded exception with evidence and a review deadline. The full check reports it as `DEFERRED`, never `CURRENT`, and fails once it lapses; `--scope release` never honors it, and it does not satisfy the freshness requirement. A check that stays red for a known deferral teaches everyone to ignore red, so the deferral is recorded instead of left failing.
- Adopt a pin only after its suite has run on it where the pin is used, including the development host: do not commit a toolchain or dependency version that the host cannot install and run yet, such as a release without an archive for the host's platform. A pin nobody can run locally is unverified, and it breaks the local suite for everyone until upstream catches up. Discovery adds no delay beyond the weekly schedule; adoption waits, under a recorded exception with a review date.
- Never bypass an installer's release-age gate (for example mise's `minimum_release_age`) or a similar supply-chain guard to adopt a release sooner. The owner set the delay on purpose so that a compromised or withdrawn release is caught before it runs here; wait for the gate, and record the exception meanwhile.
- Use pinned release CI plus a current-stable lane. Do not add a nightly requirement just to use an unstable update command. Follow `docs/en/dependency-policy.md`.

## Compatibility and evidence

- `compatibility/features.json` is the sole implementation-status source of truth. Generate the canonical English matrix from it. Optional Japanese companion views use the same status; never maintain two independent states.
- Track API operations, semantic behavior and project requirements separately. Track target fidelity, achieved fidelity, and implementation status separately.
- A route stub, a successful status code, accepted-but-ignored setting, permissive authentication, or metadata round trip is not full implementation.
- Before implementing a row, decompose its request fields, response fields, permission checks, side effects, error cases and feature interactions into acceptance cases. Record the exact supported subset.
- Mark `IMPLEMENTED` only after all scoped acceptance cases pass with recorded evidence. Keep incomplete work `PARTIAL`; keep Google infrastructure simulations labeled `LOCAL_SIMULATION` even when their local implementation is complete.
- Unknown fields must follow the relevant upstream contract. Do not reject every unknown field by policy, and do not return false success for recognized but unsupported semantics.
- Do not claim test execution or performance improvements without actual results. Never remove or weaken a negative test to get a green status.

## Core design

- Keep JSON, XML and gRPC adapters separate from shared object, bucket, authorization and state-transition logic.
- Use bounded streaming for all object bodies, copies, rewrites, composition and multipart parsing. Do not collect entire payloads or the whole object catalog in memory.
- Enforce generation and metageneration conditions atomically with the mutation. Reads and writes must observe the selected generation consistently.
- Use opaque blob IDs rather than filesystem paths derived from object names. Preserve raw encoded paths until protocol-specific decoding/canonicalization is complete.
- Default to disk-backed blobs plus a transactional metadata catalog. SQLite plus filesystem rename is not one atomic transaction: define a commit/recovery protocol and validate crash boundaries.
- Keep database transactions short. Bound concurrency, queues, database caches and blocking/CPU workers. An async function does not make blocking work harmless.
- Inject a clock and explicit maintenance scheduler for expiration, lifecycle, retention and propagation scenarios. Avoid polling loops when no work is due.
- Keep standard immutable-object semantics separate from Rapid appendable-object state machines.

## Rust implementation guardrails

Run `just check` before pushing; it runs `cargo xtask lint` and workspace Clippy on the host and again for every other release target through `scripts/check-cross.sh`, and any new finding in production code fails it. A host run of `cargo xtask lint` or `cargo clippy` alone is not the gate: code behind another platform's `cfg` is compiled only for that target, so a finding there passes on the host and fails CI. Look at the last CI run on the branch before pushing onto it, and fix a red run first rather than stacking commits on it. Ratcheted rules must match the shared or selected-target `xtask/lint-baseline*.txt` counts on the pinned compiler; current-stable Clippy count decreases warn instead of failing. Silence a finding only with a written reason; the checks and exception syntax are in `docs/en/development.md` ("Production lint gate"). A change that fixes a ratcheted finding lowers its baseline row in the same commit, and the change that deletes a rule's last row makes that rule zero tolerance. A change to the rule set updates the Rules table in `docs/en/development.md` in the same change; an `xtask` test fails when a gate rule has no row there. Each rule states why.

- No `unwrap()` in production; `expect()` only for a proven invariant, under `#[expect(clippy::expect_used, reason = "...")]`. A panic reachable from a request drops the connection or crashes a task.
- Silence lints with `#[expect(lint, reason = "...")]`, never `#[allow]`. An expectation fails once its lint stops firing, so a stale exception cannot outlive its reason.
- Isolate panics per connection and background task. One faulty request must not stop the listener or deny service to other clients.
- Spawn tasks and OS threads only through `src/task.rs` (`spawn_supervised`, `spawn_thread`, `catch_job` per worker job); Clippy's `disallowed-methods` rejects direct spawns. A dropped `JoinHandle` or a dead thread hides the panic or error.
- Acquire standard-library locks through `src/sync.rs`. Recover when the guarded state remains usable or fail visibly through health checks and errors. A poisoned mutex otherwise turns one panic into a silent permanent outage.
- Return typed errors that keep the cause as `source()`: no new `Result<_, String>`, bare-`String` failure variants such as `Backend(String)`, or `map_err(|e| Variant(e.to_string()))`. Stringified errors lose the cause chain; a variant naming rejected client input, such as `InvalidTopic(String)`, may keep its message.
- Drop a cause with `map_err(|_| ..)` only when it carries nothing a caller or operator can use: rejected client input that the new error names, a startup diagnostic that tells the operator which setting to fix, a poisoned lock, a closed channel or semaphore, or an elapsed timeout. An I/O, database, decode or serialization failure keeps its cause as `source()`, even when it maps to a fixed status. Clippy's `map_err_ignore` cannot tell these apart, so review enforces this rule.
- Keep a concrete error type in the error enum that carries it; do not wrap it in `io::Error::other` or `Box<dyn Error>` and recover it with `downcast_ref` (`text::downcast`). Startup `Diagnostics` in particular never travel inside an `io::Error` (`text::diagnostics_in_io_error`). A panic payload is the exception and takes a reasoned suppression.
- Keep the JSON, XML and gRPC adapters from naming each other (`text::adapter_dependency`), and keep every module from naming a module in a higher layer of the module layer table in `docs/en/design.md` (`text::layer_dependency`). When shared logic (bucket-name validation, page tokens, etags, the common error) lives in an adapter or a higher layer, move it to a neutral lower module in the same change. A new module in `src/lib.rs` gets a layer in `xtask/src/lint/layers.rs` and that table, or the gate fails. Adapters that depend on each other cannot be reasoned about or replaced separately, and an upward reference ties a lower module to everything above it.
- `json!(value)` with a non-literal argument expands to `to_value(&value).unwrap()`. Build the `Value` with `Value::from`, or with `serde_json::to_value` and a typed error (`text::json_macro_value`).
- Map storage errors through the one `fn unavailable` in `src/storage/failure.rs` or a `From` conversion. Per-module copies drift apart in status codes and messages.
- Before adding a helper, search for an existing one (for example, `rg` the module's support files). When a helper, `From` conversion, macro or shared type replaces a repeated pattern, migrate existing occurrences in the same change. Agents imitate surrounding code, so leaving the old pattern invites new copies.
- Keep functions within 120 lines (`clippy.toml`), group request context in a struct such as `service::context::RequestCtx`, and never silence `clippy::too_many_arguments`. Giant handlers and long parameter lists hid untestable, inconsistent behavior; a linear protocol or a single dispatch `match` may exceed the threshold under a reasoned `#[expect(clippy::too_many_lines)]`.
- Mirror the module tree in the file tree; no `#[path]`. Diverging trees make code hard to find and privacy hard to reason about.
- Default to `pub(crate)` and compile test-only helpers under the tests' `cfg`. Every `pub` item is API surface that blocks refactoring.
- Make a `bool` parameter a two-variant enum when it names a mode at call sites, and carry the enum end to end. A literal `true` hides its meaning; a helper forwarding a stored or wire boolean may keep it under a reasoned `#[expect(clippy::fn_params_excessive_bools)]`.
- Use `prepare_cached` with static SQL on request paths: Clippy rejects rusqlite's `Connection::execute`, `query_row`, `query_one` and `prepare`, and `text::format_sql` rejects built SQL. Re-preparing per request wastes CPU and built SQL invites injection. Use `sql::exec(&WriteTx)` in a write transaction and `sql::exec_on_writer(&mut Connection)` for standalone writes, so a read closure cannot call either. Code that no API request reaches, directly or through a wakeup it triggers (open, migration, startup, background-only workers), keeps disallowed methods under a reasoned `#[expect(clippy::disallowed_methods)]`; the maintenance sweep is not such code, because resumable, rewrite and derived requests wake it.
- Run blocking I/O and CPU-heavy work only on the bounded blocking pools. Blocking an async worker stalls every connection it serves.
- Stream object bodies with bounded buffers. Unbounded buffering makes memory grow with request size.
- Feed producer-driven bodies through `crate::service::chunk_body`, never `http_body_util::Channel` (its dependency feature is disabled). `Channel` can drop the last queued frame when the sender drops mid-poll, truncating a response.
- Await the last write and check its result before syncing a file. A buffered writer must drain its tail first, including a `tokio::fs::File` whose final write completes in the background. A sync alone can miss its error and publish a short file as durable.
- Test each changed durable write path for a failed write and a failed flush or sync, and each new publish, rename or fsync step for a crash and a `Fault::PowerLoss` snapshot followed by restart and recovery, through the seam in `src/storage/catalog/fault.rs` (`StagedFile::make_durable`, `objects::sync_dir`). Ordinary tests never hit these failures; the failed-tail-write bug surfaced only through a flaky test. A `Fault::Snapshot` crash keeps unsynced bytes like a process abort, so only a power-loss snapshot makes a missing fsync fail. The model covers only seamed steps: renames, unlinks and new-file entries made outside the seam (such as the restore-to-staging renames in recovery) are not modeled, and a truncation counts only where it calls `fault::truncated`.

## Idiomatic Rust

Write the code an experienced Rust engineer would approve in review, following the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/). Passing Clippy is the minimum: it catches few of the rules below, so reread new code against them before finishing. Follow the surrounding module's conventions except where they break a rule here, because imitation is how a weak pattern spreads. Each rule states why.

- Encode invariants in types: parse input once at the boundary into enums and newtypes, with `FromStr` or `TryFrom`, rather than passing `String`s, sentinel values or `Option`s that must be set together. A state the type cannot represent needs no runtime check and no test.
- Borrow by default: accept `&str`, `&[T]` and `&Path`, return owned values, and clone only where ownership is required. An owned parameter that a function only reads forces every caller to give up or copy its value.
- Keep the success path flat with `?`, `let else` and `let` chains, and bind the value of an `if` or `match` instead of assigning a `mut` across branches. Name a helper function instead of calling a closure where it is written (`(|| { .. })()`, `text::immediately_invoked_closure`). Nesting, late assignment and anonymous blocks hide which path does the work.
- Use an iterator adapter when it names the intent (`any`, `find`, `filter_map`, `collect`), and a plain `for` over the collection when the body mutates or has side effects. Separate finding from changing: keep multi-line closures out of `for` headers, and join two collections through a lookup rather than nested loops. Both hide what the loop is for.
- Implement standard traits (`From`, `TryFrom`, `FromStr`, `Display`, `Default`, `IntoIterator`) instead of ad-hoc conversion functions, and name methods by the guidelines' `as_`, `to_` and `into_` cost conventions, without a `get_` prefix. Callers then get the conversions for free and the name states the cost.
- Match exhaustively, without a `_` arm, on an enum whose new variants must each be handled. The compiler then lists every site to update. `cargo xtask lint` rejects `clippy::wildcard_enum_match_arm`: a wildcard that should absorb new variants, or one on a foreign or `#[non_exhaustive]` enum, takes `#[expect(clippy::wildcard_enum_match_arm, reason = "...")]` on the statement or function that holds the `match`.

## Access and URLs

- Public URL construction never changes IAM or ACL permissions. `allAuthenticatedUsers` is not anonymous public access.
- Explicitly separate `permissive` and `strict` authentication profiles. Strict mode uses local test principals and rejects unsupported authentication behavior instead of bypassing it.
- Model IAM, ACLs, default ACLs, uniform bucket-level access and public access prevention together. Valid signed URLs remain usable under public access prevention when the signer has the required permission.
- Signed URLs use XML-compatible endpoints. Sign the final externally visible host, path, query and required headers; do not rewrite the host after signing in strict mode.
- JSON and XML CORS behavior differs. CORS is not authorization.
- Distinguish listener address, advertised API endpoint, public object endpoint, trusted proxy configuration and allowed hosts. Keep emulator-only helper/admin routes outside Google API namespaces.

## Verification and resource use

- Use hermetic wire-contract tests and version-pinned official SDK tests. Prioritize Go and Ruby/Rails Active Storage, then Node.js, Python and Rust; expand to other SDKs according to the ledger.
- Exercise positive, negative, boundary, concurrency, recovery and resource cases that are relevant to the slice. Do not create redundant tests for cosmetic changes.
- Never send requests to Cloud Storage, the metadata server or any other Google API endpoint from tests, tools, scripts or an agent session, and never record, commit or reuse their answers. Section 17 of the Google Cloud General Service Terms (posted 2026-11-24) forbids storing information obtained from those endpoints for more than 30 days and using it to develop a similar product; see `docs/en/development.md` ("No live Cloud Storage contact"). Do not ask for, accept or use Google Cloud credentials in this repository.
- gcs-mimic targets local-development scale (up to about a thousand objects per bucket); delivery speed takes priority over benchmarking. Do not build benchmark harnesses, repeated-sample baselines or regression gates for ordinary slices. Measure only when a slice's purpose is performance, with one short run at that scale, and record the result as a fact rather than a gate.
- When measuring resources, keep process RSS and cgroup memory separate and compare only equivalent profiles and workloads. Bounded streaming and memory that does not grow with object count remain design requirements enforced by code and review.
- Do not weaken checksums, authorization, synchronization or durability to improve a benchmark without an explicit documented profile and tradeoff.
- Save time by running independent work in parallel or concurrently, including pre-push checks: dependency freshness, lint, documentation checks and image builds can run while tests do. Check serially what is hard to run together or to diagnose, such as test binaries with wall-clock deadlines on a system disk.

## Language and delivery

- English is primary for code, identifiers, comments, commit messages, issue/PR text, logs, CLI help and canonical documentation.
- Implementation prompts and communication with the project owner are Japanese. English remains primary for repository documentation. Requested Japanese user documentation lives in `docs/ja`; maintain the same feature IDs, status and supported scope as English. Generate both feature matrices from the same ledger. Japanese notes under `planning/notes-ja` are historical planning material, not the user guide or a second status source.
- Use focused English Conventional Commits, for example `feat(objects): enforce generation preconditions` and `docs: explain signed URL endpoints`.
- Update documentation in the change that makes it false. Before finishing a change that moves, renames or removes a module, type, function, setting or rule, search `README.md`, `docs/en`, `docs/ja`, `compatibility` and the SDK READMEs for its old name and path and for prose that describes the old ownership, and correct what states it as current. Leave dated evidence and research notes as written. A page that is checked only when someone asks whether it is current has already drifted.
- Never add a test to a dated verification record that the recorded run did not execute. When a test moves or is renamed, rename its ID in the ledger; when a change adds or splits tests, record a new verification with the run that executed them. A record that claims more than its run proved makes every other record less trustworthy.
- At the end of a slice, report changed feature IDs, verified behavior, commands/results, limitations, ledger updates and the next slice.
- Follow session authorization for commits, pushes, PRs and releases. These project rules do not by themselves authorize publishing a package or creating billable cloud resources.
