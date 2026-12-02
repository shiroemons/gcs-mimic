# Google Cloud Storage emulator design

<!-- markdownlint-configure-file {"MD013": false} -->

## Product goal

Build a resource-efficient Cloud Storage emulator for local development and CI. Ship a Rust binary and Docker image with familiar fixture loading and endpoint configuration. Expand compatibility incrementally while keeping a precise, evidence-backed progress ledger.

P0 implements the bounded HTTP/1 runtime, configuration, Clock, Docker/Compose and ledger/freshness tooling. P1 adds persistent JSON bucket/object operations with checksums and atomic conditions. P2 implements explicit permissive/strict profiles, registered local principals, additive project/bucket roles, bucket IAM policies and public/signed URL helpers. Path-style and opt-in virtual-host XML GET/HEAD/PUT supports bearer and V4 RSA query authentication, bounded uploads, declared integrity checks and atomic conditions; GET/HEAD supports two response overrides. PAP preserves public bindings while suppressing their authorization, without blocking explicit signer grants. Its parent policy fixture remains LOCAL_SIMULATION. The [combined evidence](evidence/signed-urls.md) records integrated behavior, SDK adaptations and native/container journeys. JSON ACL storage, inheritance and UBLA transitions have scoped contracts; object READER/OWNER ACL entries grant selected-generation reads ([ACL permission effects](slices/acl-permission-effects.md)), and other ACL permission effects remain pending. Signing formats and provider edges remain scoped separately. Provider duplicate-query, override validation, signature error and optional payload parity keep DESIGN-035/037/044 and broad XML/auth rows PARTIAL under their named gaps. The JSON resumable engine retains its [evidence and limits](evidence/resumable-upload.md). No comparative performance result is claimed. `compatibility/features.json` is authoritative. The project, CLI and repository name is **gcs-mimic**: **A lightweight Google Cloud Storage emulator in Rust.**

The target is the publicly observable protocol behavior that the official SDKs rely on. A single local process cannot reproduce Google's physical regional redundancy, production durability/SLA, billing system, identity issuance, managed ML inference, or network placement. Represent those boundaries explicitly and provide useful local simulations or optional integrations. Do not count a simulated billing charge as a reproduced billing service.

fake-gcs-server users migrate through documented configuration mapping and
explicit data conversion; becoming a complete superset of fake-gcs-server is
not a goal ([roadmap](roadmap.md#goal)). The
[migration guide](fake-gcs-server-migration.md#migration-scope) names the
supported workflows and their limits. Google strict behavior and permissive
source behavior need separate profiles and evidence. The existing permissive
auth mode is not a complete fake-gcs-server profile.

Directory synchronization was removed: SQLite and opaque blobs are the only
persistent state, and `seed_dir` is read-only input that is replayed at startup
and again while the server runs, never written to ([seed contract](slices/seed.md)). The
[filesystem investigation](fake-gcs-server-storage.md) records the original
source behavior, rather than a second implementation-status source.

The 0.8.0 migration additions use the same authorization, conditions,
generation allocation, bounded workers and durable publication paths. RAM uses
connection-local SQLite and a leased chunk budget, not temporary disk storage;
its body and database-page limits are separate from process RSS. Local Pub/Sub
uses a bounded transactional outbox and an explicit local emulator endpoint.
The Go facade starts a Rust process; `NoListener` uses a private Unix HTTP
socket. These boundaries and the full acceptance map are recorded in
[migration integration](evidence/migration-integration.md). They do not establish
full replacement; 0.7.0 and earlier images do not include them.

P0-P7 group coverage; the [roadmap](roadmap.md) orders the work. Complete a
bounded useful scope before expanding it, retaining broader PARTIAL rows and
all existing evidence.

## Compatibility surfaces

Cover the JSON REST, XML and Storage v2 gRPC surfaces that the official SDKs use. The [roadmap's scope](roadmap.md#scope) lists the surfaces left out, such as Storage Control v2, FeatureConfigs, Storage Intelligence, Storage Insights, Storage Batch Operations and the Cloud Storage MCP server; their ledger rows are `NOT_APPLICABLE`. Keep separate rows for different transports even when they share domain logic. Operation counts are inventory counts, not a count of independent product features.

Method names alone are insufficient. Compatibility includes required and optional parameters, field masks, defaults, errors, response headers, ACL/IAM permissions, pagination, state transitions, consistency, timing and interactions. The inventory is a dated public-contract baseline. Expand acceptance cases when a feature is selected, and refresh sources before implementing fast-moving or preview features.

Reference sources: [JSON API](https://docs.cloud.google.com/storage/docs/json_api/v1), [XML API](https://docs.cloud.google.com/storage/docs/xml-api/reference-methods), [Storage v2 RPC](https://docs.cloud.google.com/storage/docs/reference/rpc/google.storage.v2), [Storage Control v2](https://docs.cloud.google.com/storage/docs/reference/rpc/google.storage.control.v2).

## Implemented foundation and extension boundaries

One application crate contains `config`, `clock`, `auth`, `url`, `server`, `bucket`, `object`, `json`, `xml`, `grpc` and `storage`. `main` owns startup/shutdown and offline `url public` / `url sign` helpers. JSON parsing/rendering remains separate from shared records/catalog. The server routes bucket CRUD/IAM, object media/multipart/resumable/list/get/update/delete and probes; unknown routes return 404 without reading bodies. XML serves path-style and configured bucket-host GET/HEAD/PUT using shared permissions, generation selection and publication. Virtual hosts route only XML before reserved namespaces; signing retains the original object-only path. Read overrides apply after selected-record response construction without metadata mutation. `auth::signature` owns bounded RSA query verification; `xml::put` reuses the two-slot streaming bridge and withholds EOF until optional SHA256 validation succeeds. The server registry contains public keys only. The optional gRPC listener (h2c or TLS) serves scoped Storage v2 bucket CRUD/updates/IAM/retention locking, object metadata/media/list/delete/restore, resumable writes, rewrite/compose/move and bidirectional ranged reads through shared state and authorization. CancelResumableWrite discards shared resumable sessions. Rapid appendable objects use a separate state machine (`storage::appendable`, adapter `grpc::v2::append`): unfinalized generations live in their own table and data files until finalization publishes them through shared publication; see `docs/en/slices/grpc-v2-rapid-append.md`. Unsupported fields and unknown RPCs return ErrorInfo-bearing UNIMPLEMENTED. An independent legacy Storage v1 adapter serves the reference emulator's twelve inventoried RPCs on that listener through the same catalog, publication and strict permissions; unsupported v1 methods return the same immediate rejection. This retired protocol is a limited migration profile, not Google GA/EXACT fidelity. `xtask` owns ledger validation/rendering and online freshness checks; existing `serde_json` handles bounded JSON inputs.

Storage v2 bucket/object updates construct shared `BucketMetadataUpdate` and
`ObjectMetadataUpdate` values directly from protobuf fields. JSON adapters parse
their own wire inputs and delegate domain validation to the same shared layer;
lifecycle uses one typed rule representation for gRPC conversion and validation.
Logic that more than one adapter needs lives outside the JSON adapter: percent-decoding
and per-target form-query caching (`percent::RequestUri`), listing page tokens
(`page_token`), stored-time rendering (`time_format`),
Gregorian calendar arithmetic (`time_format::civil`),
entity tags (`etag`), bounded request bodies (`bounded_body`), bucket names and CORS
(`bucket::name`, `bucket::cors`), testable IAM permissions (`auth::testable`) and digest
decoding (`hashing::decode_hash`), bucket creation from resource members
(`bucket::resource`), media and upload headers (`object::media_headers`,
`object::upload_headers`) and the streaming multipart parser (`multipart`). Bucket creation
returns `service::ServiceError`. Each adapter maps rejected input, project, catalog and time
errors directly. Bucket setting parsers that read no catalog state (the `bucket::resource`
members, lifecycle, Autoclass, CORS, storage class, location, public access prevention and
retention conversions) return `bucket::InvalidMetadata`, which converts to the
`CatalogError` variant of the same wording, so either answers alike on every protocol. Admin and filesystem import build native defaults with `BucketRecord::default_for`,
which exposes only the project and timestamp failures those callers can encounter.
Upload headers, stored media headers, bounded request bodies and multipart framing also
preserve their typed errors through the protocol mappings. A resumable writer keeps its
storage error until the upload driver chooses between a body abort and a producer failure.
Shared object reads, resumable uploads and authorization return domain or service errors.
The JSON adapter selects an HTTP response and Cloud Storage reason. The XML adapter
selects its own code and document in `src/xml/error_mapping.rs`, and the gRPC adapter
selects a status and details in `src/grpc/v2/status.rs`. JSON handlers render their
errors through `json::JsonErrorResponse`. JSON request paths use `ApiError` in `src/json/error.rs`, which
owns the HTTP status, reason, location and response form.

The library's modules form the layers below, from the lowest to the highest. A module may
name modules in its own layer and in lower layers, and the three adapters may not name each
other. `cargo xtask lint` takes the modules a production file names from `crate::` and
`$crate::` paths, the top-level members of `use crate::{..}` groups and `super::` or `self::`
paths resolved from the file's module path, so a re-export counts where it is written. A use
of the generated protobuf crate, `grpc_generated`, counts as naming `grpc`, which re-exports
it as `grpc::generated`. `text::adapter_dependency` rejects one adapter naming another, and `text::layer_dependency`
rejects a reference to a higher layer. Both are zero tolerance: no production file breaks
either, and neither takes a baseline row. The table lists exactly the modules that
`src/lib.rs` declares outside `#[cfg(test)]`: the gate fails when a declared module has no
layer or a layer names an undeclared one, and an `xtask` test keeps this copy equal to the
table in `xtask/src/lint/layers.rs`. The command line lives in the library as `app`, the highest
layer; the binary, `src/main.rs`, is a separate crate that only sets the allocator and
paging policy and calls `app::main`, so it is not checked.

| Layer | Modules |
| --- | --- |
| foundation | `base64`, `hex`, `percent`, `decimal`, `cause`, `choice`, `clock`, `hashing`, `serde_util`, `error`, `task`, `diagnostics`, `fsutil`, `bounded_body`, `bounded_file`, `time_limit`, `memory_limit`, `fd_limit`, `net`, `match_glob`, `source_tree`, `mime`, `http_conditions`, `http_header`, `sync` |
| model | `project`, `acl`, `bucket`, `object`, `metadata_error`, `etag`, `csek`, `auth`, `url`, `notification`, `time_format`, `profile`, `input` |
| settings | `config`, `config_input`, `tls` |
| storage | `storage`, `import`, `seed`, `bucket_init` |
| service | `page_token`, `multipart`, `service` |
| adapters (isolated) | `json`, `xml`, `grpc` |
| transport | `server` |
| application | `app`, `testing` |

The foundation module `cause` owns backend and I/O causes, memory budgets and
the links used to classify nested errors. Model and storage errors can expose
those causes without importing each other's error implementations.

| Boundary | Contract for subsequent slices |
| --- | --- |
| JSON adapter | Own JSON API parsing/errors/headers and media/upload routes; preserve raw URI until protocol decoding. |
| XML adapter | Own path/virtual-host canonicalization, XML errors, CORS and signed request parsing. |
| gRPC adapter | Own separately pinned Storage v2 and retired legacy v1 protobufs, bounded stream framing, metadata and shared status conversion on the optional gRPC listener (h2c or TLS); independent adapters reuse the catalog and authorization. Legacy v1 is a limited migration profile, not Google GA/EXACT fidelity. |
| Shared services | Own authorization, generations, atomic preconditions and state transitions; transport types do not enter persistence. |
| Metadata catalog | Own indexed transactions, short atomic condition checks and reference publication; no transaction across body transfer. |
| Blob storage | Own opaque blob IDs, bounded staging streams and durable immutable publication/deletion. Logical object names never become filesystem paths. |
| Clock | Inject business wall time through `Clock::now`; production uses `SystemClock`, tests supply deterministic time. Socket/drain deadlines use Tokio monotonic time independently. |

The bucket/object catalog is concrete; no generic persistence trait is frozen for future work. Recovery gates readiness. The transport-independent `auth` module resolves strict-mode callers and evaluates permissions from a pinned role snapshot; the JSON adapter maps routes to permissions and renders 401/403 errors. Catalog transactions recheck the observed bucket owner, effective project/bucket grants and overwrite-delete permission against the policy current in that transaction. Bucket insert/list remain project scoped. Whole bucket/object CRUD rows retain their existing limitations. Existing SPEC-001/002/003/004/006/007 gaps do not add bucket CRUD semantics. SPEC-008..013 record object condition precedence, direct-200 downloads, checksum/header/MIME choices and retry-token deviations; they remain open for their affected features.

Input precedence and startup diagnostics operate on `ConfigDraft`.
`Config::try_from` assembles the validated report into private listener, storage,
endpoint and limit settings. TLS validation selects a paired identity or the
development identity before startup loads the certificate and key.

The server caps connections (default 1024), shutdown drain (5 seconds), async workers (2)
and blocking workers (8). HTTP/1 allows at most 64 headers and returns 431 if the request
head is still incomplete when the read buffer reaches 64 KiB. A head that completes in the
same read can reach about 128 KiB. Incoming body frames stay below 128 KiB, and each
of the two upload channel slots forwards up to 64 KiB from a frame.
A single upload can retain two queued frames and the frame being read, each below
128 KiB, for less than 384 KiB of transport frame data.
Startup raises the soft `RLIMIT_NOFILE` to three descriptors per connection plus 64; when
the platform refuses that, it warns and starts anyway. With `grpc_listen`, the raise also aims at
two descriptors for every stream of every connection (`max_connections` times
`max_grpc_streams` times 2), because each stream can hold a source file and a staged file. Falling
short of that part stays silent: macOS refuses more than about 10240, so a warning would fire
whenever gRPC is on.
Each server limits signature verification to half its blocking pool (at least
one slot); bounded streaming chunk signatures are checked inline.
Once every connection slot is taken, the accept loop holds one client until a slot frees and
leaves later clients in the kernel backlog, requested at 1024 and lowered by macOS to
`kern.ipc.somaxconn`, 128 by default. Accepted TCP sockets enable
TCP keep-alive (30 seconds idle, then four probes 15 seconds apart), so an idle connection to a
peer that vanishes without a FIN releases its slot after 90 seconds on every platform, even with
every timeout disabled. A socket with unacknowledged data falls under the kernel's retransmission
limit instead.
Connections stay open between requests
for `keep_alive_timeout_ms` (see below). Every JSON document shares one limit of 16 MiB
(`bounded_body::RESOURCE_BODY_LIMIT`): request bodies, gzip bodies once expanded, multipart metadata
parts, XML bucket metadata, initialization entries and import metadata. Cloud Storage documents
no size for these, so it is a memory guard that real data does not reach, not a contract. Probes
and bodiless bucket methods reject bodies.
Object media has a configurable `max_object_bytes` cap: 5 TiB by default, validated
from 1 byte through 5 TiB via CLI/environment/JSON configuration. Known Content-Length
overflow is rejected before reading; producer and storage also bound unknown-length streams.

JSON multipart removes MIME framing in the adapter before shared bounded staging
and atomic publication. Metadata and optional final checksum JSON each have the 16 MiB
cap; part header blocks and delimiter suffixes have 8 KiB caps, and preamble/epilogue
each have a 4 KiB cap. Publication waits for complete framing, checksums and transport
EOF. Media/multipart invocation tokens use bounded persistent response replay,
bound separately to the authentication profile and principal; see the
[SDK upload contract](slices/sdk-upload-replay.md). Other token-bearing methods
retain their separately documented retry limits.
The [multipart contract](slices/json-object-multipart.md) records precise accounting,
advisory ordering and local choices under SPEC-013/SPEC-016.

Uploads have no separate admission cap: `max_connections` bounds API connections
and excess connections wait. Header validation and the known Content-Length cap
check precede upload tracking. Shutdown closes tracking admission and waits for
the active count to reach zero through notification after publication or cleanup.
Each upload uses two channel slots with chunks of at most 64 KiB. The receiver
updates MD5/CRC32C before filling a disk buffer of up to 64 KiB. A second buffer
of the same size lets one blocking write overlap the next batch.
One blocking job drains the last batch and syncs the file. HTTP downloads and gRPC `ReadObject`
pull frames from the open generation when the connection can send them.
Neither a database transaction nor a blocking worker is held waiting for body input.
Catalog admission keeps 32 slots with one executing SQLite job, and a call past them waits its
turn instead of failing. Nothing in the catalog times out: a handler bounds the wait with its
own deadline, a dropped caller gives up its place without using a slot, and closing the catalog
fails the waiters at once. HTTP/1.1 connections stay
open between requests. Each request's deadlines start when it is dispatched and end when its
last response byte is written, so idle time between requests is never charged to a request.

Each connection phase has its own limit, because Cloud Storage documents no seconds for any of
them and asks for "reasonably long" upload timeouts (see
[timeouts](sources.md#timeouts-and-limits-behind-the-local-defaults)). The values are local
choices that a slow client should not reach. Every timeout setting accepts 0 to disable it and
has no upper bound.

| Setting | Default | What it bounds |
| --- | --- | --- |
| `header_read_timeout_ms` | 30000 | A request head on a new connection, or once a next request has started; warns when it stalls. Also the gRPC handshake and the HTTP/2 ping wait. |
| `body_inactivity_timeout_ms` | 0 (disabled) | Silence while a request body on any route or a response body is in flight, and silence on an open gRPC stream. Each progressing chunk renews it. For an HTTP request body only the time the server waits for the next chunk counts: its own work on a chunk, such as a write that waits for the disk, is the handler's time. Every JSON document may reach 16 MiB, so no request body counts as one that arrives at once. |
| `request_timeout_ms` | 180000 | The handler's time before its response starts; each request body chunk it takes starts the count again. Time spent waiting for request body bytes never counts against it. |
| `keep_alive_timeout_ms` | 120000 | Idle time between requests on one connection, longer than the Go SDK's 90-second idle pool; the connection then closes without a warning or lingering. Also idle gRPC connections. |
| `object_request_timeout_ms` | 0 (disabled) | A whole object upload or media request from dispatch; never renews on chunks. Accepting 5 TiB objects rules out a fixed bound on a transfer. |
| `catalog_wait_timeout_ms` | 120000 | Each upload advisory or post-EOF catalog wait, the wait for a busy session, and the wait of a reset, reseed, publication or management call for its turn. It bounds waiting only: a reseed may then take as long as its tree needs. |

`connection_timeout_ms`, the alias that set the header, body inactivity and request limits to
one value until 0.20.0, stops startup and names those three settings. `request_timeout_ms` is
longer than the catalog wait, so a waiting request reports that wait's own failure.

An idle connection holds its `max_connections` slot until a client waits for one. Then the
connection that turned idle first closes, and only that one: closing an idle connection races
with a pooled client reusing it, and a POST that loses that race fails. A connection whose next
request has started passes the wake on, and with nobody idle the wake goes to the next
connection to turn idle. With `max_connections` of 1, a connection therefore closes after a
response when another client waits. Catalog waits suspend the request deadlines while they
last, and each ends on every path out of the waiting code.

An idle gRPC connection joins the same line, logs `grpc_idle_reclaimed` at debug when its turn
comes, and sends GOAWAY. A new gRPC connection joins only after its first stream ends or after a
grace of up to five seconds, because with more clients than slots each connection would otherwise
lose its slot before its first call. A stream the peer opened before reading the GOAWAY keeps an
open stream's limits, so a reclaim cannot cut a call that HTTP/2 accepted. A peer that stays silent
holds the slot for at most the lesser of `header_read_timeout_ms` and five seconds, because every
later client waits behind the one being served. When a stream did race the GOAWAY, the waiting
client waits for another connection to end, which `keep_alive_timeout_ms` bounds; it does not fail.

A deadline that expires before the handler answers cancels the handler without
publication and answers with a retryable status that Cloud Storage documents. The
connection picks the reply when the deadline expires, from the limit that expired, because
the route alone cannot tell a silent client from a slow server. A request body silent past
`body_inactivity_timeout_ms` receives JSON 408 `uploadBrokenConnection` or XML 400
`RequestTimeout`, the XML API's code for a socket not written to in time. An object upload
(`/upload/...` and XML PUT/POST with a body) past `object_request_timeout_ms` receives 408
`uploadBrokenConnection` in both APIs. Any other expiry, such as a handler with no response
ready within `request_timeout_ms`, receives 503 `backendError`. Once a response head has been sent, expiry
can only truncate the body, as for a media download after its headers.
The catalog wait is capped by any remaining `object_request_timeout_ms` budget; expiry returns
503 `backendError`, whose message advises the setting that ended the wait. Timeout settings use CLI > environment > JSON > default precedence.
Writing a reply that closes its connection, such as a timeout reply or an error response to a
request that carried a body, and closing stay bounded at five seconds even with every setting
disabled; such a connection never waits in the idle line. `shutdown_timeout_ms` of 0 waits for unfinished requests without a limit.
A deadline response closes its connection, as does a rejection that leaves the request
body unread; every error response to a request that carried a body sends
`Connection: close`, so pooled clients do not reuse a connection that is closing.
When a connection closes, the server sends FIN and discards further client
input until the client closes or pauses for one second, for at most 30 seconds (nginx's
default `lingering_time`), or until shutdown. Closing with unread input would reset the
connection and could discard an early rejection; a client that keeps sending can hold
its connection slot for that lingering time.
Shutdown has its independent drain deadline. Compose additionally
sets 512 MiB memory, one CPU, 64 PIDs and 4096 file descriptors, because a thousand
transfers in flight measured about 230 MiB. The
[local ARM64 resource evidence](evidence/dist-resource-measurement.md) measures idle
and 1 GiB media/resumable transfers for source bb8dd5c under the earlier 128 MiB and 1024 descriptor limits
with HTTP, permissive/native defaults and swap disabled. This does not verify all
Compose settings, other platforms, parallel transfers or a published release image.
Resumable expiry uses one next-deadline scheduler, with no
timer when idle; failed cleanup has a bounded retry delay. Background tasks are
spawned through `src/task.rs`, which logs every panic. A panic in the scheduler
restarts it with exponential backoff (100 ms doubling to 30 s), and
`/_internal/ready` reports not ready until the replacement starts; unlike a
poisoned catalog, this gap does not revoke readiness for good.

Startup validates config, supplied TLS files and registers signals, then opens/recovers the catalog before bind/readiness. Lock, schema, corruption or path failures stop startup with a diagnostic and no ready event. Shutdown marks not-ready, drops the listener and drains; deadline expiry aborts connections and returns an error. Every server exit path then closes the catalog before returning, including after connection cancellation. Catalog close waits for running catalog work, so the network drain deadline does not bound filesystem/SQLite shutdown. The process reports stopped only after successful catalog release. Initial seed import completes before bind/readiness; resumable expiry uses the injected clock and one explicit deadline scheduler before readiness; other lifecycle scheduling remains future work.

The default `scheme=auto` listener serves TLS or plain HTTP on one port, as each
connection's first byte selects ([design](slices/single-port-scheme.md)); `scheme=https`
is HTTPS-only. Both use a built-in development certificate/key that an optional
supplied PEM pair replaces. A single supplied path fails. Explicit
`scheme=http` retains local HTTP-only operation. The `tls` module loads bounded
PEM inputs before CLI recovery/bind, while Tokio Rustls wraps the same HTTP/1.1
handler with TLS 1.2/1.3. Handshakes occupy the existing connection slots and have
an independent finite deadline and shutdown notification. Probe clients require
the built-in CA by default or an explicit replacement CA and verify DNS/IP SANs.
`tls ca` exports only the public development CA, without configuration or network
access. The embedded server key is deliberately public; CA signing keys are not
distributed. Advertised API URLs and public URL helper
bases remain independent of the listener; forwarded headers never set them.
The separate gRPC listener uses HTTP/2, in plaintext (h2c) or over TLS with ALPN `h2` and the
same identity, as `grpc_scheme` selects; see [gRPC over TLS](slices/grpc-tls.md). The HTTP
listeners keep ALPN `http/1.1` only. HTTP/3 remains outside the transport scope. See the
[TLS contract](slices/local-tls.md) for trust boundaries and reference behavior.

The [CORS adapters](slices/cors.md) wrap actual responses without granting API
permissions. JSON uses fixed defaults, including errors and streaming/resumable
responses; XML uses the first matching stored bucket rule. Schema 12 adds a
bounded JSON CORS column transactionally. Existing bucket condition/authorization
transactions own updates; preflight reads configuration without requiring object
permission. Origin parsing accepts custom schemes and opaque `null` independently
of listener schemes. Matching normalizes documented default ports and preserves
custom scheme/port boundaries. Responses vary by Origin, with method/header
variation on preflight. [Mobile research](slices/cors-mobile-origins.md) separates
local handling from real Google/iOS verification. See the [final evidence](evidence/cors.md).

## Implemented bucket catalog and recovery

Server startup passes the selected backing and fixed `CatalogOptions` to `RecoveredCatalog::recover`. It can explicitly close the recovered storage if shutdown interrupts recovery. Otherwise `finish` reconciles authentication, checks the import journal and installs parent public access prevention before starting the executor. Embedded callers can perform both steps with `Catalog::open_with_options`. The embedded `Catalog::open` creates the data directory and acquires an exclusive OS lock on
`catalog.lock`; the lock file is never unlinked. A read-only preflight connection checks
existing version, integrity and schema before the operational read-write connection opens.
When no WAL exists, the locked main file is opened through an escaped immutable URI to
avoid creating WAL/SHM sidecars on rejection; an existing WAL uses ordinary read-only mode
so committed frames remain visible. Immutable preflight does not consider a hot rollback
`-journal`: gcs-mimic never creates one in WAL mode, but a foreign DELETE-mode catalog could.
The preflight closes before the operational writer opens with the
[settings below](#persistence-and-concurrency). Migrations are described in their slice contracts.
Schema version 7 stored buckets, live objects, unique opaque blob references, pending blob deletions,
seed initialization, bucket IAM policies and persistent object/policy revision
high-water marks. It retains the bucket `(project, name)`
index; object keys use `(bucket, name)` with indexed blob lookup. Valid v1 catalogs
contain no objects and first migrate to v3 transactionally. A separate atomic v3-to-v4
migration adds content encoding/disposition/language, cache control and custom metadata;
both metadata reads and bounded object lists select these columns. PATCH merges and PUT
replaces the supported fields under atomic generation/metageneration conditions without
changing the blob or generation. The v4-to-v5 migration records seed initialization;
v5-to-v6 atomically adds one bounded default IAM policy per existing bucket and a
persistent policy revision allocator. The v6-to-v7 migration adds indexed
resumable sessions, durable offsets, fixed deadlines and completion snapshots.
Unreleased v2 catalogs
are rejected before journal-mode changes because deleted generation history is unavailable.
New/empty version 0 catalogs are initialized transactionally; future versions,
nonempty unversioned catalogs, failed quick_check or incompatible versioned DDL
(columns, constraints, collations and indexes) prevent readiness. Version, emptiness
and existing-schema checks precede any persistent journal-mode change, so rejected
foreign catalogs retain their bytes and mode. An operation that panics fails only
its own request: any open transaction is rolled back and the connection stays in
service. If that rollback cannot be confirmed, the connection is poisoned, which
permanently revokes readiness; subsequent catalog operations return unavailable
until a later call confirms the rollback.

Each operation waits for one of 32 admission slots, then awaits one execution
permit before queuing its job on a dedicated catalog thread that owns no other work.
The slots bound the jobs left to run at shutdown, and close fails the waiters at once.
A reset, reseed or seed commit owns that permit while it runs, so a SQL job simply waits its turn
and needs no lease. Work that spans several jobs, such as an upload body or a session writer, holds
a read lease that the exclusive job drains. While it drains, new work of that kind lines up behind
its reservation, so a stream of uploads cannot keep it out, while reads and work already under way
continue. Everything queued then runs against the state the job left instead of answering 503.

Advisory upload checks queue on the writer before the body is accepted. With the disk backend,
object and bucket point reads (including soft-deleted versions), bucket pages, bucket IAM policy
and permission lookups, resumable and rewrite session lookups, HMAC key reads, notification
configuration reads and outbox polls, XML multipart listings and completion part reads, ACL reads,
live and versioned object lists, and gRPC reads of finalized or appendable generations use up to
eight read-only WAL connections.
Rewrite admission reads the destination grant and conditions and both buckets' placement in
one snapshot. Registration and final publication recheck destination authority. An intermediate
checkpoint checks the source, token and deadline. The guarded continuation lookup still detects
a bucket recreation before copying begins.
An object list reads its page and bucket metageneration in one snapshot. A soft-deleted object
list stays on the writer to purge expired generations. A full JSON projection checks ACL visibility
and reads the grants for the whole page or single resource in one additional snapshot. A bucket
deleted after listing keeps its place in the response and loses its ACL fields. An authorized
object read likewise omits ACL fields if its bucket disappears before projection.

Each reader has its own thread, takes an admission slot and holds an activity lease while it runs.
A snapshot is at least as new as every commit that finished before the read began, so clients
still read their own writes. Once an exclusive job has reserved the gate, reads take the serialized
path behind it. A reader's snapshot can select a blob that reclamation or appendable finalization
unlinks before the open. A transient reader failure, including an attempted write, retries on the
serialized path, whose answer stands. A RAM catalog exists only inside the writer's connection
and always reads there.

Repeated reads of live objects with permissive access answer from memory on the async worker,
without a thread hop or SQL. Every write runs through one function, which clears this cache after
a job changed any row and before its caller can learn the outcome, so a read that starts after a
write finished always misses and sees it. A pooled read notes the cache's revision before its
snapshot and its answer is dropped if a write finished since. Strict-mode authorization runs on
every request, and objects under a customer-supplied key never enter. The cache holds no object
bytes: an entry keeps its immutable generation open, and `preadv2` with `RWF_NOWAIT` reads what the
page cache holds, which the kernel guarantees cannot wait for storage. Anything else falls back to
a blocking read. A full cache admits nothing further until the next write instead of evicting,
because a sweep over more objects than fit defeats a recency policy entirely. Invalidation swaps
out the map before the write replies. A supervised blocking job releases its file descriptors.
Live and retired entries share the descriptor limit, and shutdown drains them before unlocking.

HTTP, gRPC `ReadObject` and `BidiReadObject` share a frame reader. HTTP reads up to 256 KiB, or
1 MiB while more than that remains. `ReadObject` reads up to 256 KiB per message, and
`BidiReadObject` reads one such frame of one range each time it is polled. Dropping the response
releases its reader and cancels a queued read. A positional read already executing in the OS releases
its descriptor when that call returns.
File content I/O, publication/removal and gzip decoding stay on the
runtime's bounded blocking pool, so a saturated pool cannot hold the execution permit
while catalog work waits for a pool thread. A serialized metadata job may pin an
immutable inode while selecting its source, so a concurrent purge cannot remove that
source before publication. Pin hard links and in-transaction descriptor opens stay
on the catalog thread because catalog serialization orders them before reclamation.
These short namespace operations perform no content copying or synchronization.
No other catalog job, on the writer or a reader, syncs, unlinks or publishes a file:
what a commit needs to be durable, such as the staging directory entry of an XML
part or assembled upload, is synced on the blocking pool before its job is queued.
A source batch that fails part way returns the pins it already made, and a reply
whose caller was cancelled is dropped on the blocking pool, so neither unlinks a
pin on the catalog thread. Reset and reseed are the exception: they reclaim
journaled blobs inside their exclusive job, which already holds every other request
back. In test builds, closing a catalog fails when one of its jobs reached a
durability step outside that exception.
File-worker jobs cannot nest another file-worker job; a typed error rejects the
attempt before it acquires another permit.
A queued job runs to completion even if its caller is cancelled, and a
panicking job fails only its own call. Closing the catalog runs the last job, which
closes the connection and releases the directory lock before close returns; the
thread then exits. Inserts enforce globally unique local names in SQL; delete checks
metageneration and removes the record in one immediate transaction. GET renders
the exact selected record after its checks. Bucket listing uses indexed keyset bounds,
the projection-specific item cap and a 256 KiB expanded-metadata charge budget.
It inspects at most one further SQLite row without decoding its metadata, then
continues after the last returned name. A record larger than the budget occupies
one page by itself, preserving accepted settings and forward progress. The
[CORS resource contract](slices/bucket-xml-cors.md#bounded-bucket-list-pages)
defines retained-page admission charges, singleton capacity estimates and
additional transient allocations in the single catalog lane. These estimates
do not establish a 32-connection process-memory guarantee.
Labels and time values are persisted; names never become filesystem paths.

SQLite performs committed-WAL recovery while the directory lock is held. Tests cover
process exit without drop after a committed write, immediate close/reopen, schema/corruption
rejection and a second server process failing to acquire the directory. The connection
is dropped before explicitly unlocking the lock file. Closing a file alone can leave
the lock held by an unrelated child between fork and exec. Catalog jobs explicitly
release captured ownership before publishing completion. `Catalog::close()` cancels
catalog waiters and stops admission across all clones. It waits for tracked uploads,
administrative work, notification attempts and reclamation, closes the reader pool,
then drains the writer, closes SQLite and releases
the directory even when old handles remain alive. Repeated close/drop of old handles
cannot unlock a reopened catalog. Without explicit close, the last handle or running
job still owns the resources until its synchronous drop. See the
[lock-release evidence](evidence/bucket-lock-release.md). Object publication/recovery is
implemented as described below, with actual process-crash tests at selected boundaries.
Power-loss durability and every individual instruction window remain unverified.

An explicit `api_base_url` (`--api-base-url` / `GCS_MIMIC_API_BASE_URL` / JSON) or runtime
`externalUrl` fixes `selfLink`. Without one, each request renders links from its own Host and
the scheme of its connection, because one address cannot reach the server from both the host and
a peer container. A Host that selects an XML virtual bucket renders the configured domain under
it, with the same port, and never the bucket label. An invalid or missing Host falls
back to the base resolved once from the actual bound listener with wildcard IPs replaced by
loopback. Ready reports that fixed base as the effective `api_base_url`. Forwarded headers never
influence links. No public URL or permissions follow
from this setting. See the [slice contract](slices/json-bucket-crud.md) for local
projectNumber, projection and unsupported-semantics deviations.

### Bucket IAM policies

`bucket_policies` stores one row per bucket, with bindings bounded where they are
encoded, whichever API writes them, to 1,600 principal occurrences (the documented 1,500 plus
one full ACL of 100) and 1 MiB. Past either is a client error, and a column check keeps 1 MiB
behind that encoder. Each row also holds
a catalog-wide monotonically allocated revision encoded as an opaque base64 etag.
Creation commits the bucket and its default policy together. Deletion removes
both in one transaction; the allocator survives deletion, so recreation cannot
reuse an etag. Policy PUT checks the supplied etag and updates the bindings and
revision in one immediate transaction; a mismatch returns 412 without mutation.
Unconditional requests may omit the etag. Successful updates leave bucket
metageneration unchanged.

Strict bucket operations use the union of project grants and matching bucket
bindings from the pinned predefined-role snapshot. Policy grants are evaluated
inside the same transaction as metadata selection, listing, blob open, mutation
or upload publication. This prevents an earlier advisory check from authorizing
an operation after revocation. A reader whose immutable blob is already open
may finish. Bucket insert/list remain project scoped. Get/set IAM require their
own permissions, including when those permissions come from a bucket binding.

Defaults use the documented non-UBLA convenience bindings: project owners and
editors receive legacy bucket owner, and project viewers receive legacy bucket
reader. The local identity registry models no basic project roles, so convenience
sets have no local members. Public allUsers and registered-only allAuthenticatedUsers principals are supported.
Conditions, ACLs and hierarchy above the local project remain excluded. The [bucket IAM contract](slices/bucket-iam.md)
defines fields, errors, limits, acceptance functions and verification.

## Planned storage architecture

| Component | Proposed responsibility |
| --- | --- |
| CLI/configuration | Listener, persistence, advertised URLs, auth profile, resource caps, fixture import |
| JSON adapter | JSON/media/upload/batch paths, request parsing, response envelopes |
| XML adapter | Path-style/virtual-host routes, headers, XML errors, signed requests, multipart sessions |
| gRPC adapter | Version-pinned protobuf, stream framing, metadata and status details |
| Shared service layer | Bucket/object generations, atomic preconditions, authorization, visibility, lifecycle |
| Metadata catalog | Indexed resource state, upload sessions, IAM/ACLs, operations and scheduling state |
| Blob store | Streaming temporary and immutable blob files with bounded buffers |
| Optional adapters | Local Pub/Sub, inventory exports, caches, analytics/ML fixtures and MCP |

Start with one application crate and clear modules. Split crates only where actual boundaries make it useful. The generated protobuf code is such a boundary: the `grpc-generated` workspace crate in `src/grpc/generated` holds it, so a change to the server does not recompile it. It belongs to the gRPC adapter, which re-exports it as `grpc::generated`, and the layer rules count any use of it as naming `grpc`. The implementation uses Tokio, Hyper, Serde, Rustls (tokio-rustls), SQLite (rusqlite) and tonic/prost for gRPC. Verify and adopt the latest stable Rust and latest non-yanked stable releases of chosen dependencies at bootstrap. Track updates weekly, including intentional major-version migrations, and record exact toolchain/lockfile/image inputs for reproducibility. Follow the [dependency policy](dependency-policy.md). These library choices are not benchmark conclusions.

Store object data on disk by default. Keep a bounded in-memory backend only for small tests, with an explicit byte limit. Catalog entries should be indexed by bucket/name/generation, with keyset pagination instead of loading and sorting every object. Use bounded caches and queues so catalog growth does not imply unbounded resident memory.

Tokio's file operations may use blocking workers; merely using async functions does not cap thread growth. Bound CPU and blocking work explicitly. SQLite WAL allows readers alongside a writer, but still has one writer at a time. Keep writes short and avoid holding a transaction during a transfer. Use one process per data directory and an exclusive process lock. [Tokio](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html), [SQLite WAL](https://www.sqlite.org/wal.html).

### Storage selection and foreign data

The recommended durable model is SQLite metadata plus opaque immutable files.
Indexed paging and atomic metadata conditions fit a transactional catalog;
bounded body streams avoid database transactions held for an entire transfer.
SQLite BLOBs, embedded transactional key/value stores, filesystem metadata and
memory each have tradeoffs documented in `docs/en/storage-backends.md`.
No equivalent-workload benchmark is claimed. The bounded process-local
[memory backend](slices/memory-backend.md) is an optional small-test profile;
its separately budgeted blobs and SQLite pages do not bound total RSS.

Keep foreign-format readers outside catalog internals and protocol handlers.
Seed trees, persistent xattr/sidecar roots and live memory exports are different
inputs. They should yield typed records and bounded streams into the shared
import path, preserving source names, identities and metadata. Do not require
the runtime to adopt a foreign directory layout.

Import into a separate destination, report unsupported state before cutover,
and retain the original source. A coherent backup must include the catalog
snapshot and its referenced blobs, protected from mutation/reclamation while
copying. SQLite's backup API alone does not back up external bodies.

## Persistence and concurrency

One operational writer connection owns `catalog.sqlite3`. It uses WAL with synchronous FULL,
a 2 MiB page cache, a 256-statement cache, disabled mmap and in-memory temporary storage.
Like the read connections, it keeps query plans when bound values change (SQLite QPSG).
The commit that crosses the 256-page auto-checkpoint threshold runs a passive checkpoint
before it returns. This keeps each checkpoint and the reused WAL file smaller at the cost of
more frequent checkpoints. A long read can hold the WAL past the threshold.
The schema version is `CATALOG_SCHEMA_VERSION` in `src/storage/catalog.rs`.
Operational write guards reuse prepared `BEGIN IMMEDIATE` or `BEGIN DEFERRED`,
`COMMIT` and `ROLLBACK` statements. Standalone writes keep their autocommit
boundary. Read jobs receive a shared connection reference.

Use generated, opaque blob identifiers. Object names such as Unicode strings, repeated slashes, encoded `%2F`, dot segments and trailing delimiters are logical keys, not native filesystem paths.

The implemented ordinary-object write stages under a random 128-bit opaque ID on the
data filesystem. It streams and hashes the entire body within the configured cap,
validates declared hashes and syncs the file. It creates/syncs the blob shard's parent,
renames the staged file into that shard without replacing an existing entry and syncs
the shard. Only then does it queue its commit. The next holder of the catalog writer
publishes every queued single-request upload in one short immediate SQL transaction,
each under its own savepoint, so one WAL sync makes the whole batch durable; nothing
waits for a batch to fill. Under its savepoint each upload checks bucket existence and
all conditions, advances the persistent generation high-water mark, replaces the live
reference and journals any old blob for deletion. An upload's error or panic rolls back
only its savepoint, and every upload is answered only after the commit. When an upload's
error makes SQLite roll back the whole transaction, as an I/O, full-disk or out-of-memory
error may, nothing was committed: each upload of that batch is published again, in queue
order, in its own transaction, so an upload fails only if its own transaction does. A
transient failure need not recur, so the one that rolled the batch back is first logged as an
`upload_batch_retried` warning with its SQLite extended result code. If one of these
commits fails, the uploads committed before it stay published and those not yet tried fail
with it. A failed batch commit may have published everything, so it is not retried and
fails each upload in it; a transaction that cannot start fails them too. An upload whose
commit is still queued is withdrawn
before it reports a failure, so it cannot publish after its cleanup.
File publication and SQL commit are separate operations.
An ambiguous commit error is followed by a reference check before cleanup; committed
live data must not be removed as though the write had failed.

Object delete authorizes against the bucket in its immediate transaction, purges expired
soft-deleted rows and retires the selected generation under a savepoint. A refused delete can
still commit the preceding purge. A rollback of the whole transaction restores both. After successful commit,
overwrite/delete return success even if reclamation fails; the diagnostic is logged and the
journal retains deferred work for startup. Reclamation checks
for live references in a catalog job, unlinks/syncs on the blocking pool, then removes
the journal entry in another catalog job. Failed upload cleanup also logs deferred work
and preserves the publication result, including its original client error.
Only unreferenced IDs enter the deletion journal. If a damaged journal references a live
blob, runtime reclamation keeps it and reports the conflict while reclaiming other IDs
in bounded batches. Startup drains the other batches before reporting that conflict;
a failed startup retry blocks readiness until repaired and names the blob ID.
Soft-delete expiry journals exactly the IDs deleted by its bounded transaction. The
maintenance scheduler runs it: each pass removes every row past its hard delete time across
buckets and soft-deleted bucket versions, one batch per catalog turn, then sleeps until the next
hard delete time without polling. A committed soft delete wakes it. Three consecutive failed
passes take readiness down until a pass succeeds. New buckets have no soft delete policy by
default; see [SDK soft delete](slices/sdk-soft-delete-restore.md).

Restoring a soft-deleted generation pins its immutable bytes during selection, publishes
the pin on the blocking pool, then rechecks source retention, authorization and conditions
in a short immediate transaction before inserting the restored generation. A supervised
operation owns its upload slot and pin through cleanup after disconnect; close waits for
it to settle. Ambiguous commits are probed before reclaiming the pin.

An already opened file descriptor continues to serve its selected immutable generation
after overwrite/delete on the tested Unix platforms. The Windows distribution
profile uses file flushes and same-volume write-through publication, without a
Unix directory-fsync equivalent or a power-loss namespace guarantee; see the
[native platform contract](binary-distribution.md#persistence-and-shutdown).
Windows unlink behavior remains outside the verified native resumable scope;
the resumable evidence records its tested host and recovery boundaries.

Single-request recovery holds the exclusive directory lock before bind/readiness. It removes abandoned staging,
replays deletion entries and validates live references in pages of 128. Directory
iterators plus indexed single-ID checks remove orphan blobs without collecting the
object catalog. Missing/truncated/non-file referenced data prevents readiness. Actual
SIGKILL tests cover incomplete staging, a renamed blob blocked before catalog commit,
and restart after successful commit. Fixtures cover pending deletion, orphan cleanup,
multi-page recovery and missing/truncated live data. Abort and modeled power-loss
snapshots cover reclamation's unlink, directory-sync and journal-removal boundaries,
and restore's pin/publication/commit boundaries. Deletion-journal insertion and actual
host power loss remain unverified. See the
[integration evidence](evidence/object-media.md). This is a local recovery
protocol, not an atomic SQLite/filesystem transaction or a production durability claim.
Persistent resumable sessions now use reference-aware staging recovery before
orphan scans, as specified in the session contract below.

The [regression evidence](evidence/object-media.md)
covers explicit body-completion markers, commit waiting beyond inactivity, both storage
race outcomes and advisory bucket/condition checks before staging. The authoritative checks
remain inside the publication transaction. After header and known-size validation, upload
admission is immediate (excess requests return 503), followed by one advisory bucket/condition
check (404/412), body validation (413/400), and authoritative publication checks. Concurrent
state changes after the advisory check can change the final 404/412 outcome. Channel closure
without confirmed EOF aborts
the upload. The advisory check suspends body inactivity, which restarts before streaming.
After EOF, body inactivity is suspended while storage completes; complete bodies
may still commit after disconnect or shutdown. SQLite lock waiting keeps its five-second
busy timeout. The post-EOF response wait is bounded by the catalog timeout and remaining
request budget, including queued writes, fsync, rename, directory sync and commit/reclaim.
After a post-EOF timeout, the mutation outcome is unknown: the commit may still complete.
Clients should re-read state or retry with generation/metageneration preconditions; success
is returned only after the storage result confirms the commit. Background filesystem work
and shutdown catalog close still have no execution bound; timing out the response does not
cancel a running filesystem/SQLite operation or release its ownership early. Early responses use
a write half-close followed by at most 256 KiB of discarded input for at most 100 ms.
Recovery ignores `.DS_Store` and `._*` OS metadata; other invalid entries fail startup with
their path in the diagnostic. These checks do not establish power-loss durability or
cross-platform socket behavior.

Make generation/metageneration compare-and-swap part of the committing mutation. Two concurrent `ifGenerationMatch=0` creates must not both succeed. Ordinary uploads must not expose partial objects. Rapid appendable objects have different visibility and single-writer handoff rules, so model them separately. [Preconditions](https://docs.cloud.google.com/storage/docs/request-preconditions), [Rapid Bucket](https://docs.cloud.google.com/storage/docs/rapid/rapid-bucket).

Inject a deterministic clock from the beginning. Lifecycle evaluation, retention expiry, soft deletion, upload expiry, signed URL validity, UBLA locking and optional propagation delays should be testable without sleeping. Use explicit maintenance ticks or scheduled deadlines, not busy polling.

## Resumable session engine contract

This section describes the implemented [JSON resumable contract](slices/resumable-upload.md).
Its acceptance cases and pinned official sources define the boundary;
[final evidence](evidence/resumable-upload.md) records executed checks and limits,
and feature status remains in the ledger. XML uploads, signed initiation, gRPC, browser CORS
and invocation-token response replay are outside this slice.

The JSON adapter must parse initiation metadata and ranges, render the session
headers and distinguish POST initiation from PUT/SDK POST writes by `upload_id`.
The shared session engine must own offsets, serialization, authorization context
and terminal transitions, using the existing bounded blob/catalog mechanisms.
Sessions bind one bucket incarnation and logical object name; later request
queries cannot retarget them or relax persisted preconditions. Their opaque,
unguessable capability URI authorizes writes, status and cancellation without
re-authenticating the delegate. Never log the URI or token.

One session may have at most one active writer. A competing request waits for it up to
`catalog_wait_timeout_ms` (0 waits without a limit), because a client that gave up on a stalled
chunk retries while the old handler is still unwinding; past that it receives local retryable
503. An XML multipart upload differs: each part number has its own writer, so different numbers
write side by side, and completion waits for the whole upload within the same budget. An abort
waits only for a completion or another abort; parts in flight fail at their commit, which rechecks
the upload in the same transaction. Under its whole-upload lease, completion validates the requested
part rows once and assembles their immutable blobs in manifest order.
Maintenance and session trimming skip a held writer instead of waiting. Repeated/overlapping writes
must discard the acknowledged prefix with bounded buffers and append only the
unseen tail. Persisted bytes remain immutable. A chunk checkpoint requires
complete transport EOF, file sync and a short offset transaction, which also
saves the running CRC32C and MD5 of the persisted bytes; interruption
or a disappearing producer must not acknowledge a partial request. Status must
report the durable offset after truncating any uncommitted tail, and every 308
after data carries those digests in `x-goog-running-hash` and `x-range-md5`, as
Cloud Storage's did.

Finalization must validate complete length and whole-object hashes before
publication. Its transaction must re-evaluate the initiating identity's current
bucket/project grants, require overwrite-delete permission for a live destination,
check bucket incarnation and all four generation/metageneration conditions,
allocate one generation, set metageneration to 1, publish metadata, record the
completed-session resource and journal a replaced blob. Creation/update times
come from completion-time `Clock::now()`. GET/list must expose no partial new
object; failures preserve the old object. Completed status/repeated final
requests must return the original bounded resource snapshot until the original
deadline, without allocating another generation even after a later overwrite.
This session state is separate from invocation-token response replay.

### Catalog, admission and staging

The contract requires a transactional migration from the validated catalog to
an indexed persistent session table. Store the random capability ID, opaque
staging/blob ID, bucket incarnation/owner, logical name, initiating authorization
context, bounded metadata/checksums/conditions, optional total, committed offset,
the running digest of the persisted bytes (schema 56; NULL for sessions staged
earlier, which report no digests), creation/deadline timestamps, state and
bounded completion resource. Index
deadlines and blob references; exclude session fields from ordinary object lists.
Validate schema and session invariants before readiness, rejecting future or
corrupt schemas read-only. No body transfer may hold a SQL transaction.

Active sessions are unlimited by default, because expiry reclaims their disk;
`max_resumable_sessions` sets a limit for those who want one, and past it initiation
returns 503 `backendError` without files or object changes. Opening a catalog never
fails on a session count. Completed and cancelled records do not count against the
limit; initiation trims them oldest-first toward the 4096 most recent, at most 256
per initiation, in the same transaction, keeping cancelled records whose cleanup is
still journaled. Records it cannot trim yet carry over to a later initiation, so
this bookkeeping never fails a new session. Temporary triggers keep exact session
counts, so admission does not scan the table.
Share the HTTP connection limit with other uploads, 32 catalog admission slots
and one executing SQLite job. Session creation, reads and checkpoints wait for
catalog admission; finalization already waits for the execution slot. HTTP waits
use the existing catalog timeout and remaining request budget. Each admitted
body has two channel slots of up to 64 KiB each and bounded hash/parser state.
Disk staging holds up to two more 64 KiB buffers, one being filled and one
owned by a blocking write. Streaming keeps these bounds independent of object size.
Apply `max_object_bytes` to declared total, offsets and streamed bytes using
checked arithmetic, including unknown-length requests. Retained staging can use
session-count times the object cap plus connection-bounded in-progress tails and live
blobs; this is a disk bound, not a free-space reservation. Disk-full/write/sync
failures must remain explicit.

### Checkpoints and crash recovery

SQLite commit and filesystem rename remain separate operations. Under the
exclusive data-directory lock, the required protocol is:

1. Create and durably record an opaque staging file on the data volume before
   inserting the session. A crash leaving an unreferenced file creates an orphan.
2. Append beyond the committed offset, sync after complete request EOF, then
   commit the offset/total and the running digest in one statement. Before that
   commit, a crash may leave a tail to truncate, which the digest never covers;
   afterward, all acknowledged bytes and their digest must survive restart.
3. Read the staged file back by bounded disk reads and compare its length and
   CRC32C with the checkpointed running digest. Only a match stores the
   checkpointed MD5 and CRC32C, so they describe the published bytes without
   hashing them with MD5 twice; a mismatch fails the request as unavailable,
   publishes nothing and keeps the session open. A session staged before
   schema 56 has no running digest, and its file is digested in full. Sync
   and publish the file under its recorded immutable blob ID using the existing
   same-filesystem rename/directory-sync protocol, then commit Object state and
   the COMPLETE resource snapshot together with conditions and deletion journal.
4. Before Object commit, an ACTIVE session with missing staging but its recorded
   immutable blob present must recover that blob to staging. The durable offset,
   metadata and total remain authoritative. Resolve an ambiguous SQL commit by
   session/object reference lookup before moving or deleting bytes.
5. After commit, preserve live references and the completion snapshot. Never
   reclaim committed data as abandoned staging; replaced blobs use the existing
   deletion journal, and failed reclamation cannot undo publication.

Startup must page session/blob references, retain active unexpired staging,
truncate excess tails, restore precommit renames and reclaim unreferenced or
expired files. Missing/truncated acknowledged prefixes must block readiness
with a diagnostic instead of resetting offsets. Recovery must avoid collecting
the catalog or reading whole bodies. Selected restart/process-crash barriers
are acceptance requirements; individual fsync windows, host power loss and
all-platform durability remain separate unverified boundaries.

### Cancellation and expiry scheduling

DELETE of an incomplete session must serialize with append/finalize so exactly
one terminal transition wins. JSON cancellation returns 499 and changes no live
object; deleting a completed session must not delete its object. Invalid terminal
sessions return local 410 before their original deadline, then 404 at or after
it; unknown sessions return 404.

The persisted deadline is initiation time plus 604800 seconds, never renewed by
activity. Requests must reject a session at `Clock::now() >= deadline` even if
physical cleanup is pending. An explicit maintenance entry point and one
next-deadline scheduler must expire indexed bounded batches, reclaim staging
and terminal records, and retry journaled unlink failures visibly. Wake when an
earlier deadline is inserted or shutdown begins; sleep until due work, with no
periodic polling and no timer when no work exists. Startup must run due cleanup
before readiness and rearm the next deadline. Tests advance the injected clock
and invoke maintenance without waiting a week.
Each pass probes the persisted deadlines and cleanup journals in one read snapshot.
It runs due sweeps, checks the lifecycle schedule, and drains any blob deletions
journaled during the pass. Independent sweeps continue after a failure. The
earliest remaining deadline arms the injected clock. When a sweep encounters a
busy session or upload, it marks that key under the writer registry lock. Its
last holder wakes maintenance to retry it. The notification publisher has its
own outbox reader and wake signal.
Session cleanup keeps its writer lease and upload slot through blocking unlink/sync
and catalog journal removal, including after the requesting future is dropped.

## Access and URL contract

The [PAP contract](slices/public-access-prevention.md) persists configured
`inherited`/`enforced` state in schema 13. Effective enforcement combines that
state with the startup registry's bounded project fixture. Shared catalog
transactions suppress both public principal sets for reads, writes, derived
transfers and publication, while preserving stored policy bindings/etag and
explicit bearer/signer grants. Disabling effective enforcement reactivates those
bindings. Parent policy is LOCAL_SIMULATION. The [ACL contract](slices/json-acl.md)
separately covers stored entries, default inheritance, UBLA hiding/restoration
and PAP rejection of public entries. Object READER/OWNER entries grant
selected-generation reads ([ACL permission effects](slices/acl-permission-effects.md));
other ACL grant effects, organization APIs and propagation/cache effects remain
outside this scope (SPEC-PAP-EDGES).

The [virtual-host contract](slices/xml-virtual-host.md) defaults off and requires
configured DNS suffixes, client DNS and a supplied matching SAN certificate for
HTTPS. The raw Host/port and object-only path remain signature-bound. Dotted
bucket hosts are a declared local extension (SPEC-XML-VIRTUAL-HOST).
The [response override contract](slices/xml-response-overrides.md) supports only
Content-Type and Content-Disposition through literal `url sign --query` options.
Duplicate-name provider parity and local validation/anonymous/HEAD extensions
remain SPEC-SIGNING-EDGES and SPEC-XML-RESPONSE-OVERRIDES. Other signing formats,
proxy-derived origins, exact signature errors and optional digest provider rules
remain pending; they are not completed by these integrations.

| Mechanism | Expected local behavior |
| --- | --- |
| Public URL helper | Construct a correctly encoded address; never change permissions |
| Anonymous object access | Evaluate effective `allUsers` grants and public access prevention |
| Authenticated access | Resolve local principals, role permissions, ACLs and applicable conditions |
| `allAuthenticatedUsers` | Require an authenticated principal; it is not anonymous public access |
| Fine-grained ACLs | Evaluate bucket/object/default ACL behavior and predefined ACL options |
| Uniform bucket-level access | Disable ACL paths and enforce transition/locking rules |
| Public access prevention | Override public grants while preserving otherwise valid signed access |
| Signed URLs | Validate V4 RSA/HMAC, expiration, method, raw canonical resource, query and signed headers; legacy V2 RSA/HMAC supports a scoped subset (DESIGN-040) |
| POST policies | Validate policy conditions, length range, form fields and signature separately from signed URLs |
| Resumable session URI | Treat as a bearer capability with its own state and expiry; do not log it in full |

Public URLs normally address an XML-compatible path such as `http://localhost:4443/bucket/key`. JSON `mediaLink` and `selfLink` are resource links, not permission grants. A signing helper is a local tool or SDK example; Cloud Storage has no general storage-server `generateSignedUrl` endpoint. Remote IAM Credentials `signBlob` belongs to a separate service. [Public data](https://docs.cloud.google.com/storage/docs/access-public-data), [Signed URLs](https://docs.cloud.google.com/storage/docs/access-control/signed-urls).

V4 includes the host in the signed request. Sign the actual browser-facing emulator hostname from the start. Replacing the hostname after signing is incompatible with strict validation. Separate binding (`0.0.0.0:4443`), peer connectivity (`http://gcs:4443` inside Compose), API advertised URLs, and the browser/public endpoint (`http://localhost:4443`). [Canonical requests](https://docs.cloud.google.com/storage/docs/authentication/canonical-requests).

The resumable contract requires absolute `Location` values. An explicit `api_base_url`
(`--api-base-url` / `GCS_MIMIC_API_BASE_URL` / JSON) or runtime `externalUrl` fixes them,
preserving a normalized proxy prefix; the proxy must strip that prefix before forwarding.
Without one, each request derives them from the authority it addressed and the scheme of its
connection, so the host and a Compose peer reach one server through their own addresses. The
authority comes from an absolute request target or else from Host. It must be exactly a host
and an optional connectable port. A Host that selects an XML virtual bucket
(`bucket.storage.example:4443`) uses the configured domain with the same port and the scheme of
the connection (`storage.example:4443`), and never the bucket label, because that name reached
this server where a loopback address may not reach it from a peer. A setup whose DNS resolves only
the bucket names needs the explicit base. An invalid or missing Host falls back to the base
resolved once from the actual bound listener with wildcard IPs replaced by loopback.

A Host value only renders links, so it can never decide trust: the management Host guard reads
endpoint state that holds no request-derived value. A client controls the links it gets back
and nothing else. `Forwarded` and `X-Forwarded-*` stay ignored because no proxy is trusted, so
a reverse proxy that rewrites Host needs the explicit base. Public-object URL configuration does
not choose this capability endpoint or grant permissions.
An address check does not establish CORS support. The
allowed-authority proposal in the [onboarding contract](getting-started-spec.md) is
not implemented: request authorities need no allowlist because they grant nothing. The
[guide](getting-started.md#resume-and-finalize-an-upload-from-the-host) supplies
the host/peer/address acceptance commands.

Use an explicit `permissive` profile for easy smoke tests and `strict` for permission/signature conformance. Strict mode can use local credentials and a local principal map; it must not silently contact Google to mint tokens. Passing permissive tests does not establish strict compatibility.

Implemented so far: `auth_mode` selects `permissive` (default) or `strict`; strict mode loads a bounded JSON identity registry once at startup, resolves `Authorization: Bearer` tokens, rejects invalid or unsupported credentials with JSON 401 `authError` or XML 400 `InvalidAuthentication`, and authorizes JSON routes and path-style XML reads through effective project and scoped bucket bindings from a pinned predefined-role snapshot. Authentication precedes route syntax validation; advisory authorization precedes body reads, conditions and existence checks, and the catalog transaction repeats authorization against the current policy. Permissive mode applies the same policy validation, persistence and etag rules without permission checks. `allUsers` includes anonymous callers; `allAuthenticatedUsers` requires a registered local identity. Anonymous denials remain JSON 401 `required` or XML 401 `AuthenticationRequired`; registered permission denials are 403. `gcs-mimic url public` is a pure URL builder for the served XML endpoint and rejects reserved namespace collisions. See the [strict authentication contract](slices/strict-auth.md) and [bucket IAM contract](slices/bucket-iam.md).

JSON CORS follows its documented defaults; XML CORS follows bucket configuration. The opt-in [CORS fallback](slices/cors-fallback.md) for migration covers only buckets without stored rules; server-wide rules are not configurable. A CORS response never authorizes an object read. Website index/not-found behavior is endpoint-dependent and must not be added to every object-download route. Authenticated browser download UX, DNS, TLS certificates, load balancers and CDN are distinct integration boundaries. [CORS](https://docs.cloud.google.com/storage/docs/cross-origin), [Request endpoints](https://docs.cloud.google.com/storage/docs/request-endpoints), [Website metadata](https://docs.cloud.google.com/storage/docs/xml-api/put-bucket-metadata).

## Developer experience

Aim for one command or one Compose service, a default development port of
4443, HTTP/optional HTTPS, environment variables plus CLI flags, fixture import,
persisted volumes, health/readiness, structured logs, graceful shutdown and
clear error messages.

Provide migration examples for fake-gcs-server's data-directory and endpoint
patterns, using native options where their role matches. Identical option names
and suffixes are not required. Keep server-wide options separate from per-bucket
API settings. The bucket initialization file creates missing buckets
only; restart preserves existing settings and later API changes. See the
[option mapping and configuration contract](fake-gcs-server-migration.md#startup-options-and-current-equivalents).
Seed input, durable storage and Compose host-port publication remain distinct.
The source README's permissive signed URL behavior belongs to the fake-gcs-server profile,
separate from strict validation.

Docker targets are `linux/amd64` and `linux/arm64`, supporting both standard CI hosts and Apple Silicon development. Use a multi-stage build, a non-root runtime, explicit writable data/temp mounts, and bounded optional tmpfs. A read-only root must not break SQLite WAL or temporary uploads. Keep seeding input distinct from durable storage so reboots do not silently reimport or overwrite data. Provide native binary installation after the core workflow works.

The implementation prompts and conversation with the project owner are Japanese. Code, comments, commits, issues, PRs, canonical docs and CLI are English. Japanese planning notes are separate companion material outside the project template; optional translated views retain identical feature IDs and status.

## Verification strategy

Build a contract corpus at the wire level, not only unit tests of the internal service. Test correct operations and errors, omitted vs null vs empty fields, string-encoded 64-bit JSON values, path encoding, checksums, partial responses, cross-feature restrictions and retry behavior. Keep tests aligned with referenced contracts rather than with whatever the implementation currently does.

Prioritize Go and Ruby/Rails Active Storage. Verify Ruby SDK usage and browser direct uploads, public and private delivery, signed upload/download, and object deletion; include Node.js, Python and official Rust next. Java, .NET and PHP suites also run; add C++, gcloud and FUSE according to the scope and transport. Record exact versions and endpoint settings. Do not assume one `STORAGE_EMULATOR_HOST` value configures all SDKs or their URL signers.

Do not send requests to Cloud Storage or any other Google API endpoint from tests, tools or coding agents, and do not record or commit answers from it. Section 17 (Google Cloud Platform Access Tools) of the Google Cloud General Service Terms, posted on 2026-11-24, restricts storing information obtained from those endpoints for more than 30 days and using it to develop a similar product. Resolve unclear behavior from Google documentation, the googleapis protos, the Discovery document copies in Google's open-source client repositories, and what the official SDKs send and expect. fake-gcs-server and storage-testbench help find differences, but neither replaces Google documentation. Offline CI remains the default and blocks unintended outbound network access.

## Performance plan

Rust is a means to control resource use, not proof of lower CPU or memory consumption. Start with bounded-memory invariants, then measure equivalent scenarios against a pinned fake-gcs-server image.

Provisional engineering targets, not results: idle process RSS at or below 64 MiB for the disk-backed core; peak process RSS at or below 256 MiB for 16 concurrent 1 GiB streamed transfers in a defined environment; an idle CPU average below 1% of one core over 60 seconds. Calibrate these after the first working slice and report full profiles separately. The workload generator's memory and CPU must not be included in server measurements.

Measure 0 B, 1 KiB, 1 MiB, 64 MiB and 1 GiB objects; concurrency 1/8/16; 1k/100k metadata entries; upload/download/list/range/resumable/rewrite/compose and signature verification. Capture process RSS, cgroup memory including page cache, CPU-seconds/GiB, requests/sec, throughput, p50/p95/p99, errors, temporary disk high-water mark and recovery time. Maximum-size contract tests need not allocate the maximum production object size in routine CI.

Keep backend, TLS, authorization, checksums, durability, CPU/memory limits, architecture and cache state equal in comparisons. Never advertise a latency number without its workload and environment. Optimize demonstrated bottlenecks, not language stereotypes.
