# Official Go SDK tests

`grpc_foundation_test.go` uses `STORAGE_EMULATOR_HOST_GRPC` and ordinary
`storage.NewGRPCClient(ctx)` to verify immediate non-retryable UNIMPLEMENTED for
an appendable Writer that would replace a live object, through Close, and
unknown service/method ErrorInfo. Strict
authentication checks call CancelResumableWrite with an absent upload_id.
`scripts/sdk-go.sh` starts separate gRPC listeners for permissive and strict
profiles under the default `grpc_scheme=auto`, so each serves h2c and gRPC over
TLS on one port; HTTP/HTTPS ports remain separate. Wire tests directly pin
grpc-go v1.85.0 and protobuf v1.36.12 in the existing module graph. Storage v2
supports scoped bucket CRUD/updates/IAM/retention locking, object metadata/media/
listing/deletion/restore, streaming and resumable writes, rewrite/compose/move and
bidirectional ranged reads and CancelResumableWrite. `grpc_appendable_test.go`
covers `Writer.Append`, reads while appending, takeover, `FinalizeOnClose` and
single-writer handoff; see the
[Rapid append contract](../../docs/en/slices/grpc-v2-rapid-append.md).
Unsupported fields retain UNIMPLEMENTED; see the
[foundation contract](../../docs/en/slices/grpc-v2-foundation.md).

`grpc_tls_test.go` reaches the same listeners over TLS the way an application
reaches Cloud Storage: `storage.NewGRPCClient` with `option.WithEndpoint`,
`grpc.WithTransportCredentials(credentials.NewTLS(...))` trusting
`GCSM_GRPC_CA_CERT`, and `GOOGLE_CLOUD_DISABLE_DIRECT_PATH=true`, without
`STORAGE_EMULATOR_HOST_GRPC`, which the SDK turns into a plaintext channel that
drops credentials. It writes, reads, lists, runs a bidi read and an appendable
write; strict mode authenticates through a static token source, which shows that
official call credentials flow over TLS, and an anonymous client gets
UNAUTHENTICATED; trusting an unrelated CA fails the handshake.
`scripts/sdk-go.sh` sets `GCSM_GRPC_TLS_ENDPOINT`,
`GCSM_STRICT_GRPC_TLS_ENDPOINT` and `GCSM_GRPC_CA_CERT`: the supplied CA when
the HTTPS profile names custom certificate files, otherwise the exported
development CA. Without them the tests skip. See
[gRPC over TLS](../../docs/en/slices/grpc-tls.md).

`grpc_v1_test.go` uses the already pinned
`google.golang.org/genproto/googleapis/storage/v1` raw client against the same
h2c listener. Its three tests exercise the twelve reference-emulator RPCs,
JSON interoperability, metadata read/modify/write, label replacement, strict
permissions, checksum/offset/finish rejection and immediate ErrorInfo-bearing
UNIMPLEMENTED for all other v1 methods. Legacy v1 is a limited migration
profile, not Google GA/EXACT fidelity; see the
[legacy contract](../../docs/en/slices/grpc-v1-legacy.md).

`grpc_buckets_test.go` verifies ordinary bucket CRUD and paging, JSON visibility,
routing/read masks, default metadata and strict/public authorization against the
[bucket contract](../../docs/en/slices/grpc-v2-buckets.md).

`grpc_bidi_read_test.go` uses `storage.WithGRPCBidiReads()` with ordinary
NewMultiRangeDownloader, Add, Wait and Close, including 600 ranges with input
backpressure. Wire tests verify later requests, CRC32C, signed offsets/EOF,
non-retryable per-message limits, and handle reconnection after overwrite.
Strict cases reuse shared authorization; JSON prepares fixtures. See the
[bidi read contract](../../docs/en/slices/grpc-v2-bidi-read.md) for handle lifetime,
unsupported fields and the pinned SDK's large-batch reconnect limitation.

`grpc_update_copy_test.go` uses ordinary Storage v2 bucket/object Update, IAM,
retention locking, Copier, Composer, Move and soft-deleted-generation Restore.
JSON prepares resources and verifies the resulting metadata and bytes. Strict
tests use the same registered local principals and permission decisions as JSON.
Independent UBLA/PAP updates preserve the unspecified setting. Unsupported masks
fail immediately with UNIMPLEMENTED. See the [update/copy contract](../../docs/en/slices/grpc-v2-update-copy.md).

`grpc_object_io_test.go` verifies ordinary Storage v2 Writer with its default
chunk size (5-byte and 5-MiB payloads), readers, ranges, metadata, deletion and
prefix/delimiter/paged iteration. JSON and gRPC read each other's objects.
A Writer with `ForceEmptyContentType`, over JSON and over a one-shot and a
resumable gRPC write, stores no content type, as the pinned SDK's own
integration test expects; both transports report it empty and a JSON media read
serves `application/octet-stream`. Strict tests exercise admin/viewer/anonymous
callers. Wire tests use the SDK's registered pinned protobuf descriptors to
verify WriteObject, resumable offsets, QueryWriteStatus, CancelResumableWrite,
CRC32C/MD5 rejection and negative-offset reads without copying the schema or
adding dependencies. Deletion checks share JSON holds, retention and
soft-delete behavior. See the [object I/O contract](../../docs/en/slices/grpc-v2-object-io.md).

`cross_protocol_objects_test.go` writes objects through raw JSON, raw XML and the
Storage v2 Writer and observes them through the other transports and legacy v1:
generations, metadata, hashes, bytes, listings, metageneration bumps, generation
preconditions, deletion, noncurrent versions and strict viewer/creator/anonymous
decisions. See the [cross-protocol contract](../../docs/en/slices/cross-protocol-objects.md).

`TestObjectSoftDeleteRestore` configures BucketAttrs.SoftDeletePolicy, deletes an
object, lists Query.SoftDeleted, gets Generation(g).SoftDeleted().Attrs, restores
with default RestoreOptions, and verifies bytes with a 30-second context. The
original retained generation stays readable as metadata; a conflicting live
condition returns 412. See the [soft-delete contract](../../docs/en/slices/sdk-soft-delete-restore.md).

`TestBucketRetentionPolicy` uses ordinary BucketAttrs, Update, Attrs and
LockRetentionPolicy with a 30-second context. It verifies expiration metadata,
retained-delete denial, unlocked clearing and locked shortening denial. It locks
only an empty emulator bucket; clock advancement is covered by Rust wire tests.
See the [retention contract](../../docs/en/slices/sdk-retention-policy.md).

<!-- markdownlint-configure-file {"MD013": false} -->

This module pins Go 1.27.4, `cloud.google.com/go/storage` v1.71.1 and
`google.golang.org/api` v0.317.0, verified on 2026-11-27. `go.sum` records module
checksums; `go.mod` records the resolved graph. Go 1.21 or newer can download the
pinned toolchain with `GOTOOLCHAIN=auto`. The `go 1.27.0` directive selects the
language baseline and `toolchain go1.27.4` pins the verified stable patch release.
Using the same patch in both directives causes Go to remove the toolchain pin.

Run endpoint validation and compile the integration test without a server:

```sh
cd sdk-tests/go
GOTOOLCHAIN=auto go vet ./...
GOTOOLCHAIN=auto go test -run XXX ./...
GOTOOLCHAIN=auto go test -v ./...
```

Integration tests skip with an explicit message when `GCSM_ENDPOINT` is
unset. `-run XXX` compiles every package without running tests. To build and start
an isolated server, run from the repository root:

```sh
bash scripts/sdk-go.sh
```

To select tests, pass a Go `-run` regular expression with
`GCSM_GO_TEST_RUN`. Vet still checks all packages. For example, the bucket
suite can run independently:

```sh
GCSM_GO_TEST_RUN='TestEmulatorEndpoint|TestBucketLifecycle' bash scripts/sdk-go.sh
```

The runner requires Bash, Rust, Go and jq. It builds with the pinned Rust toolchain
and starts three isolated servers, each with its own loopback port and data directory:
a permissive server for `GCSM_ENDPOINT`, a strict server
(`--auth-mode strict --identity-file config/identities.json`) for
`GCSM_STRICT_ENDPOINT`, and a local-development strict server for the Go
suite only. For each server it checks the bound port in the ready
JSON log (the strict servers must also report `"auth_mode":"strict"`), probes
`/_internal/ready`, then runs vet and uncached verbose tests. The server must
support `serve --listen IP:PORT --data-dir PATH` and the strict options. Flags
configure every server: each starts without the exported `GCS_MIMIC_*`
variables and `PUBSUB_EMULATOR_HOST` (`scripts/server-env.sh`), so
settings exported for another setup, such as the strict local recipe, do not
reach it. A trap
stops every server, propagates a server failure status, reports every failure log
and deletes only this run's temporary directory.

The local-development server starts the way the
[strict local recipe](../../examples/strict-local/README.md) does: only
`--test-signer enabled` and `--trusted-listen 127.0.0.1:0`, with no identity
document, `--trusted-principal` or `--signed-host-port`, and no fixed API base
URL, so links follow each request's Host. The built-in
`trusted-app@gcs-mimic.invalid` then acts for requests without credentials on the
trusted listener with `roles/storage.admin`, and `test-signer@gcs-mimic.invalid`
holds `roles/storage.objectUser`, both on the default seed project
`local-project`; `signed_host_port` defaults to `lenient` for the test signer's
own signatures. The runner reads the trusted address from the ready event, which
must also report no identities, the built-in principal, the enabled signer and
`signed_host_port` `lenient` with `signed_host_port_signers` `test-signer`, and passes
`GCSM_LOCAL_STRICT_ENDPOINT` and `GCSM_TRUSTED_ENDPOINT` to `go test`
only; the tests skip without them:

- `TestBuiltInSignerURLsPassUnderLenientHostPort` signs with the key that
  `gcs-mimic test-signer credentials` prints (`GCSM_BINARY`) and the
  unmodified `storage.SignedURL` for the server's host:port. GET and PUT with a
  signed Content-Type succeed and record the signer as owner; a tampered query, a
  changed Content-Type and a method change fail with 403
  `SignatureDoesNotMatch`. Its `ExactServerNamesTheSetting` subtest sends the same
  kind of URL to the default exact strict server, which rejects it with the message
  that names `signed_host_port=lenient`.
- `TestTrustedListenerServesTheEmulatorHostClient` sets `STORAGE_EMULATOR_HOST` to
  the trusted listener and sends no credentials. It creates a bucket whose policy
  grants nothing to `allUsers`, uploads, reads with the SDK's default XML media
  reads, lists and deletes as the trusted principal, and finishes a three-chunk
  resumable upload whose Location stays on the trusted listener. JSON metadata,
  JSON media and XML reads of the same object without credentials on the main
  listener answer 401.

For an already running emulator:

```sh
GCSM_ENDPOINT=http://127.0.0.1:4443 go test -count=1 -v ./...
```

## HTTPS with an explicit development CA

`TestV2RSASignedTransfers` verifies unchanged V2 RSA GET/PUT URLs, signed Content-Type/MD5,
body integrity and signer permissions. Go Storage 1.70.0's V2 signer always emits
HTTPS even with `Insecure: true`, so this test explicitly skips HTTP runs; use
`GCSM_SDK_SCHEME=https just check-sdk` from the repository root.

The same suite supports HTTPS with explicit CA trust and normal certificate and
hostname verification. To start isolated HTTPS servers with the built-in local
development certificate, the runner exports its CA into a temporary file and
passes it to the Go clients and health probes:

```sh
GCSM_SDK_SCHEME=https bash scripts/sdk-go.sh
```

The runner starts its servers with the clients' scheme and a fixed
`--api-base-url`. To run either scheme's clients against servers started as a
default installation runs, which serve HTTP and HTTPS on one port and derive
links from each request, also set `GCSM_SDK_SERVER_SCHEME=auto`:

```sh
GCSM_SDK_SERVER_SCHEME=auto GCSM_SDK_SCHEME=https bash scripts/sdk-go.sh --with-ruby
```

The runner starts its servers in the native profile. `GCSM_SDK_COMPAT_PROFILE`
selects `fake-gcs-server` instead for every server of the run, and cases whose
expectation differs by profile read the same variable. `GCS_MIMIC_COMPAT_PROFILE`
is refused, because the runner removes server settings from each server's
environment and it would reach only the tests:

```sh
GCSM_SDK_COMPAT_PROFILE=fake-gcs-server bash scripts/sdk-go.sh
```

To use supplied development certificates instead (the server certificate must
include the `127.0.0.1` IP SAN), provide both paths and the CA:

```sh
GCSM_SDK_SCHEME=https \
  GCS_MIMIC_TLS_CERT="$cert_dir/server.pem" \
  GCS_MIMIC_TLS_KEY="$cert_dir/server.key" \
  GCSM_CA_CERT="$cert_dir/ca.pem" bash scripts/sdk-go.sh
```

For an existing server using the built-in development certificate, export its
CA before running `go test` from `sdk-tests/go`:

```sh
cert_dir=$(mktemp -d)
cargo run --locked -- tls ca > "$cert_dir/ca.pem"
cd sdk-tests/go
GCSM_ENDPOINT=https://127.0.0.1:4443 \
  GCSM_CA_CERT="$cert_dir/ca.pem" go test -count=1 -v ./...
rm -r "$cert_dir"
```

For a custom certificate, point `GCSM_CA_CERT` at its CA. The configured CA replaces the
system root pool for these isolated tests; without it, Go's normal system trust
applies. `TestHTTPSCertificateTrust` independently checks trusted/untrusted TLS
and rejects missing or malformed CA files without an emulator. HTTPS integration
reuses the existing bucket, streamed object and resumable workflow cases.

Only loopback IPs and `localhost` are accepted by default. For a dedicated emulator
in a container network, opt in to its exact hostname using
`GCSM_ALLOWED_HOSTS=gcs` (comma-separated hostnames, without ports). Never
allow a real Cloud Storage endpoint. The suite creates randomly named buckets
under unique test projects and deletes them and their objects, including cleanup
on test failure; use an isolated emulator.

The test sets the documented `STORAGE_EMULATOR_HOST` to the validated origin.
Storage v1.70.0 accepts a full origin or a host:port value and adds `/storage/v1/`.
`storage.NewClient` selects HTTP, `storage.WithJSONReads` selects JSON reads, and
`option.WithoutAuthentication` prevents credential discovery. Client metrics are
disabled. The HTTP transport disables proxies, rejects other request origins,
pins `localhost` dialing to loopback, and refuses redirects, preventing fallback
to Google or the metadata server. Each request and the whole test have deadlines.

Compose coverage: `TestObjectCompose` uses ObjectHandle.ComposerFrom with ordered,
repeated and generation-pinned sources, source/destination conditions, destination
metadata, componentCount/CRC32C without MD5, self-source append and hard deletion.
`TestObjectComposeStrictPermissions` verifies admin success and read-only/create-only
denial. The JSON composite guide's ignored destination CRC32C rule is tested
explicitly; the conflicting SDK/RPC wording remains a provider question in the
[compose contract](../../docs/en/slices/object-compose.md). Run just these cases:

```sh
GCSM_GO_TEST_RUN='^TestObjectCompose' bash scripts/sdk-go.sh
```

Bucket coverage: create with project, get identity/metageneration/creation time,
project-scoped listing with a small page size, prefix filtering across four
explicit one-item pages, duplicate create as `googleapi.Error` 409, delete,
get-after-delete as `storage.ErrBucketNotExist`, and missing delete as
`googleapi.Error` 404. SDK version and transport appear in verbose test output.

Bucket PATCH coverage: `TestBucketMetadataUpdate` uses high-level
`BucketHandle.Update` and `BucketAttrsToUpdate` to add/merge labels, remove
individual keys (including delete-only and absent-key updates), change the
default storage class and enable/disable versioning and default event-based
holds. Both metageneration match and not-match have successful and 412 cases;
failures preserve metadata. Every successful response must advance
metageneration, change ETag, keep update time non-decreasing, preserve identity/creation time/location,
and agree with a subsequent `Attrs` call. The strict companion grants
`roles/storage.legacyBucketReader` to a bucket-only principal, verifies readable
Attrs and denied Update (403), then verifies admin Update and unchanged object
bytes. The [PATCH comparison evidence](../../docs/en/evidence/bucket-metadata-patch-comparison.md)
records the pinned SDK serializer and the independent reference behavior.

```sh
GCSM_GO_TEST_RUN='^TestBucketMetadataUpdate$|^TestStrictAuthBucketMetadataUpdate$' bash scripts/sdk-go.sh
```

Object coverage: raw `net/http` media upload with `ifGenerationMatch=0`, then
official SDK metadata (name, bucket, size, content type, generation,
metageneration, CRC32C and MD5), exact binary JSON reads, generation-specific
reads and delete; a nonexistent generation returns `storage.ErrObjectNotExist`.
Matching generation/metageneration conditions succeed;
incorrect `GenerationMatch`, `DoesNotExist` and `MetagenerationMatch` conditions
fail with `googleapi.Error` 412 on metadata, reads and delete, leaving bytes
unchanged. Nonempty bucket deletion fails with 409, missing metadata/reads map to
`storage.ErrObjectNotExist`, and the empty bucket can be deleted. Names include
slashes, a literal `%2F`, spaces, Unicode and reserved URI characters.

The pinned SDK's `NewReader` defaults to XML, so the shared JSON client explicitly
uses `storage.WithJSONReads()`. The public/XML suite omits that option. Its Writer
uses `Objects.Insert(...).Media(...)`:
single-request uploads are multipart and chunked uploads can be resumable; neither
is a media upload. Raw media coverage uses the same guarded HTTP client directly.
`TestObjectMultipartWriter` uses `ChunkSize=0` to exercise single-request multipart,
including empty and multichunk binary data, fixed/custom metadata,
explicit CRC32C/MD5, rejected checksum mismatches, create-if-absent and
conditioned overwrites, followed by Attrs and NewReader verification.
Single-request upload invocation tokens require `ifGenerationMatch` and have no replay support;
retrying a committed conditioned upload fails 412 instead of writing again.

## Bucket metadata PUT

`TestBucketMetadataReplace` uses the pinned `google.golang.org/api/storage/v1`
`Service.Buckets.Update` JSON client, which sends PUT. The high-level
`cloud.google.com/go/storage` `BucketHandle.Update` sends PATCH and is retained
as the merge contrast. No modules or checksums change.

The PUT journey replaces supplied labels, sets class/versioning/default holds,
then verifies that a PAP-only PUT and an empty PUT clear omitted labels,
versioning and default holds while keeping the storage class, as Cloud Storage's
native PUT replacement does.
Both metageneration conditions have success and 412 cases;
failed requests preserve metadata. PUT responses agree with high-level Attrs,
advance one metageneration, change the etag and preserve identity and existing
object generations/bytes. `TestStrictAuthBucketMetadataReplace` verifies viewer
403, admin label replacement and unchanged IAM policy etag/bindings and object bytes. Both clients
reuse the origin-guarded HTTP harness and explicit emulator endpoints; strict
tokens come only from the checked-in local fixture registry.

Run only these journeys with:

```sh
GCSM_GO_TEST_RUN='^(TestBucketMetadataReplace|TestStrictAuthBucketMetadataReplace)$' bash scripts/sdk-go.sh
```

The raw comparison script additionally covers both compatibility profiles and
both pinned reference backends, including null/empty fields, unsupported inputs,
GET/list consistency, error reasons and unchanged object bytes/holds. The pinned reference has no
bucket PUT route: every PUT in this corpus returns JSON 404 without changing the
bucket, unlike its PATCH handler. This is a reference difference, not evidence
of Google service behavior. [Verification](verification.md) describes the pins
and committed coverage; final SDK and comparison execution results are recorded
in `docs/en/evidence/bucket-metadata-put*.md`.

## Resumable Writer journeys

`objects_resumable_test.go` defines the upload acceptance journeys using the
pinned official Writer and runs them against the resumable implementation; see
the [resumable upload evidence](../../docs/en/evidence/resumable-upload.md).

The permissive suite covers the untouched default `ChunkSize` with more than
16 MiB of data, explicit 256 KiB chunks, an empty final chunk, an empty object,
unknown-length streaming, exact bytes and size/MD5/CRC32C/content-type/custom
metadata. The recorder requires real resumable POSTs to the returned Location;
separate small default-size and empty Writer cases retain multipart coverage.
User-provided CRC32C and MD5 mismatches must return 400 without publishing or
replacing an old generation.
Create-if-absent and generation-match races must fail at finalization with 412,
while matching overwrites atomically replace the visible generation. A metadata
update during an upload separately exercises `MetagenerationMatch` failure and
a fresh matching condition succeeds. Context cancellation after an acknowledged
chunk must leave the object invisible and the session available for a status
query, followed by explicit DELETE cancellation with 499.

One bounded transport wrapper discards an acknowledged chunk response and returns
`io.ErrUnexpectedEOF`. The test requires a duplicate chunk with the same invocation
token, successful completion and byte-exact read-back. It uses the existing guarded
HTTP transport and no proxy or external service. Strict-admin and creator journeys
use `GCSM_STRICT_ENDPOINT`; the other journeys use `GCSM_ENDPOINT`.
The creator can create but cannot overwrite, including when an admin creates the
destination after the creator's first chunk and before finalization.
Both suites skip when their endpoint is unset.

These journeys do not verify empty-prefix status queries, expiry, restart
recovery, peer-container reachability or server memory bounds; those require
separate wire and integration evidence.

## Strict authentication suite

`strict_auth_test.go` runs only when `GCSM_STRICT_ENDPOINT` names an emulator
started in strict mode; otherwise each test skips with an explicit message.
`scripts/sdk-go.sh` always sets it, so the runner never skips this suite. The
tests use the local fixture registry `config/identities.json`:

| Principal | Token | Role on `local-project` |
| --- | --- | --- |
| `local-admin@example.invalid` | `local-admin-token` | `roles/storage.admin` |
| `local-viewer@example.invalid` | `local-viewer-token` | `roles/storage.objectViewer` |
| `local-creator@example.invalid` | `local-creator-token` | `roles/storage.objectCreator` |
| `local-bucket-reader@example.invalid` | `local-bucket-reader-token` | None; IAM tests grant bucket-only access |

These identities and tokens are deliberately public, non-secret emulator
fixtures. They are not Google credentials, grant nothing outside the emulator and
must never be reused for a real service. The registry schema rejects unknown keys,
so the file itself carries no comment; this README and `compose.strict.yaml`
label it instead. To run the container with the same registry:

```sh
docker compose -f compose.yaml -f compose.strict.yaml up
```

The strict clients set the endpoint explicitly with `option.WithEndpoint` and
clear `STORAGE_EMULATOR_HOST`, because the pinned SDK forces
`option.WithoutAuthentication` whenever that variable is set and would drop the
token. Anonymous clients use `option.WithoutAuthentication`. Authenticated clients
pass `option.WithTokenSource` with an `oauth2.StaticTokenSource`, which prevents
Application Default Credentials and metadata-server discovery. Because the SDK
ignores credential options when `option.WithHTTPClient` is supplied, the same
static token is attached by an `oauth2.Transport` wrapped around the guarded
emulator transport described above. `golang.org/x/oauth2` v0.37.0 was already in
the resolved graph; importing it directly only moves it to the direct `require`
block, and `go.sum` is unchanged.

Strict coverage, asserted as `googleapi.Error` status and first error reason:

- The admin creates a bucket in `local-project`, reads and lists it, uploads with
  a single-request Writer (`ChunkSize=0`), reads metadata and bytes, lists
  objects, updates custom metadata, then deletes the object and the bucket.
- Anonymous object metadata, media reads and listing fail with 401 `required`;
  an unregistered bearer token fails the same calls with 401 `authError`.
- The object viewer reads metadata and bytes and lists objects, but uploads,
  metadata updates, deletes and bucket metadata reads fail with 403 `forbidden`.
  The rejected upload publishes nothing and the existing object stays unchanged.
- The object creator uploads a new object, but overwriting it fails with 403
  `forbidden` because an overwrite also needs `storage.objects.delete`; the
  original generation and bytes remain. Its metadata and media reads fail with 403.

`bucket_iam_test.go` exercises the pinned Storage SDK's `BucketHandle.IAM().Policy`
and `SetPolicy`. `TestStrictAuthBucketIAM` checks the default convenience bindings,
grants `roles/storage.objectViewer` to the principal with no project roles, reads
and lists that bucket's objects, and rejects access to another bucket and object
creation with 403. Both project and bucket viewers cannot get/set policies (403).
A stale-etag update fails with 412 `conditionNotMet` without removing the grant;
revocation denies metadata, media and listing while preserving the object.
`TestBucketIAMPermissive` verifies unauthenticated get/set, a fresh etag and stale
etag rejection. These tests use the existing clients and opt-in endpoints; no
new direct dependency or module version is needed.
The [bucket IAM contract](../../docs/en/slices/bucket-iam.md) defines policy fields,
supported members, concurrency and remaining boundaries.

Run only bucket IAM coverage with both isolated profiles:

```sh
GCSM_GO_TEST_RUN='TestStrictAuthBucketIAM|TestBucketIAMPermissive' bash scripts/sdk-go.sh
```

`TestObjectList` additionally exercises prefix/delimiter/offset filters and one-entry
iterator/pager traversal. `TestObjectMetadataUpdate` verifies conditional Update,
fixed/custom metadata, empty-value and deletion behavior, and unchanged object bytes.
See the [listing](../../docs/en/slices/json-object-list.md),
[metadata](../../docs/en/slices/json-object-metadata.md) and
[multipart](../../docs/en/slices/json-object-multipart.md) contracts for limits.

## Public and default XML reads

`public_reads_test.go` uses the same isolated fixtures and guarded transports.
`TestXMLReadsStrict` checks exact bytes, reader generation/metageneration, full
size, content type and cache control, a single range, selected generation,
matching and rejected generation/metageneration conditions, and a zero-length
`NewRangeReader` (HEAD). `TestXMLReadsEncodedNames` covers spaces, plus, literal
percent escapes, Unicode and slashes. `TestXMLReadsPermissive` reads without
credentials using the SDK's default XML transport.

`TestPublicReadsGrantAndRevoke` checks anonymous denial, an `allUsers` bucket
viewer grant, exact bytes and `public, max-age=3600`, then denial after revocation
through both XML and JSON reads. `TestPublicReadsAllAuthenticatedUsers` grants
the distinct authenticated principal set: the registered bucket-reader with no
project roles succeeds, while anonymous and unregistered bearer clients receive
401 through both protocols. These status checks describe the local strict
profile, not independently verified Google authentication error parity.

The pinned upstream [http_client.go at storage/v1.70.0](https://github.com/googleapis/google-cloud-go/blob/storage/v1.70.0/storage/http_client.go)
and [reader.go at the same tag](https://github.com/googleapis/google-cloud-go/blob/storage/v1.70.0/storage/reader.go)
were inspected in the checksum-verified Go module cache. `newHTTPStorageClient`
takes the scheme and host from `option.WithEndpoint`; `newRangeReaderXML`
discards the endpoint's path and builds `/<bucket>/<url.PathEscape(object)>`.
`NewReader` delegates to `NewRangeReader(0, -1)`; zero length selects HEAD,
generation is a query parameter, and match conditions use
`x-goog-if-generation-match` and `x-goog-if-metageneration-match` headers.
The request recorder asserts the escaped path and HTTP method, preventing a
passing JSON download from masquerading as an XML read. It wraps the transport
before client construction because the SDK clones the supplied HTTP client.
These read clients use `RetryNever` so unsupported wire behavior fails promptly;
SDK invocation and idempotency headers are preserved.

`parseReadResponse` takes full size from Content-Length for 200/HEAD and requires
a parseable `Content-Range: bytes start-end/total` for 206. Reader attributes use
Content-Type, Content-Encoding, Cache-Control, Last-Modified,
x-goog-generation and x-goog-metageneration. Invalid numeric generation headers
or Last-Modified fail reader construction. When present, x-goog-hash CRC32C is
validated for full, non-transcoded GETs; ranges and HEAD skip that checksum.
Stored-content-encoding informs gzip/transcoding handling. Absent optional
headers can yield zero/empty attributes, so the tests explicitly compare the
supported attributes instead of relying only on reader construction.

Run just this suite with both isolated profiles:

```sh
GCSM_GO_TEST_RUN='TestPublicReads|TestXMLReads' bash scripts/sdk-go.sh
```

Object IAM, `testIamPermissions`, conditional policies, ACL enforcement, XML writes/listing,
virtual-host routing, gRPC, signing and resumable transfers remain outside this
harness's scope.
A clean skip or `-run XXX` is compilation evidence only;
successful object execution is recorded in the
[object media verification summary](../../docs/en/evidence/object-media.md) and
[raw SDK log](../../docs/en/evidence/object-media-go.txt).
No real-cloud differential tests are performed.

## Official sources

Storage v1.70.0 sources were checked on 2026-10-22; the remaining references
retain their original 2026-10-21 review date. The
[update evidence](../../docs/en/evidence/go-sdk-update.txt) records the release
review and full native suite results.

- [Go stable releases](https://go.dev/dl/?mode=json)
- [Go toolchain selection](https://go.dev/doc/toolchain)
- [Storage version metadata](https://proxy.golang.org/cloud.google.com/go/storage/@latest)
- [API client version metadata](https://proxy.golang.org/google.golang.org/api/@latest)
- [Storage v1.70.0 release notes](https://github.com/googleapis/google-cloud-go/blob/9a2913189e552da51b0fd60aa635027426f04d71/storage/CHANGES.md)
- [Pinned HTTP client source](https://github.com/googleapis/google-cloud-go/blob/9a2913189e552da51b0fd60aa635027426f04d71/storage/storage.go)
- [Pinned reader transport default](https://github.com/googleapis/google-cloud-go/blob/9a2913189e552da51b0fd60aa635027426f04d71/storage/reader.go)
- [Pinned Writer HTTP implementation](https://github.com/googleapis/google-cloud-go/blob/9a2913189e552da51b0fd60aa635027426f04d71/storage/http_client.go)
- [Pinned IAM implementation](https://github.com/googleapis/google-cloud-go/blob/9a2913189e552da51b0fd60aa635027426f04d71/storage/iam.go)
- [Pinned upload-type selection](https://github.com/googleapis/google-api-go-client/blob/0d9c67e59dc9291c6047cea77122907594b10994/internal/gensupport/media.go)
- [Object insert: media path, name, content type and create-if-absent](https://docs.cloud.google.com/storage/docs/json_api/v1/objects/insert)
- [Object resource: metadata and checksum encoding](https://docs.cloud.google.com/storage/docs/json_api/v1/objects)
- [Object get: metadata, media, generation and conditions](https://docs.cloud.google.com/storage/docs/json_api/v1/objects/get)
- [Object delete: generation and conditions](https://docs.cloud.google.com/storage/docs/json_api/v1/objects/delete)
- [Precondition failures](https://docs.cloud.google.com/storage/docs/request-preconditions)
- [Bucket delete requires an empty bucket](https://docs.cloud.google.com/storage/docs/json_api/v1/buckets/delete)
- [JSON Discovery contract (googleapis/discovery-artifact-manager copy)](https://github.com/googleapis/discovery-artifact-manager/blob/a21535716fb55fafd11f5bec842acc5ea742ed09/discoveries/storage.v1.json)
- [Module proxy and retraction contracts](https://go.dev/ref/mod)
- [setup-go v7.1.0 release](https://github.com/actions/setup-go/releases/tag/v7.1.0)
- [setup-go immutable commit](https://api.github.com/repos/actions/setup-go/git/ref/tags/v7.1.0)
