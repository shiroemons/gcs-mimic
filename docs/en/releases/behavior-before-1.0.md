# Behavior changes before 1.0

These changes ship together in the last `0.x` minor release before the
`1.0.0` release candidate, as the [release policy](../release-policy.md#the-100-gate)
plans. Each changes an answer that a client or an operator can observe. The
[feature matrix](../feature-matrix.md) lists the exact supported subsets.

## JSON input errors

- When a JSON object insert, resumable initiation, copy, rewrite or compose
  destination carries more than one unsupported field, the 400 now names the
  first of them in request order. The same holds for an emulator fixture. An
  earlier release could name a later field after it took a known field such as
  `name` out of the body.
- A repeated upload header now answers that it is repeated before its first
  value is read. This covers the resumable upload headers and
  `x-upload-content-type` on media and multipart uploads, and the
  `x-goog-meta-*` headers that complete a resumable upload. A request that
  repeats such a header with a non-text first value used to name the value as
  invalid; it now gets `Duplicate <header>`. `Content-Type` already reported
  repetition first.
- Every object request that carries `x-goog-gcs-idempotency-token` needs one
  visible, nonblank text value. Routes that only checked the token, such as
  reads and resumable uploads, used to accept any nonblank bytes, such as
  `0xff`, that the routes replaying with it refused. On JSON object routes and
  on the resumable session URIs of both APIs, a refused token now reads
  `Duplicate x-goog-gcs-idempotency-token` or
  `Invalid x-goog-gcs-idempotency-token`, as other object headers do, instead
  of `Expected a single non-empty x-goog-gcs-idempotency-token header`.
- Every JSON object route now refuses a negative `ifGenerationMatch`,
  `ifGenerationNotMatch`, `ifMetagenerationMatch` or
  `ifMetagenerationNotMatch`, and a negative `ifSource*` condition on copy,
  rewrite and move, with 400 `invalidParameter` and `Invalid <parameter>`
  before it reads an object. Uploads, get, patch, update, delete, copy,
  rewrite, move and restore used to compare the value, so a negative match
  answered 412 and a negative not-match always held. Compose already refused
  one in these words; it now reads `-0` as 0, as the other routes do. A move
  that pairs a negative value with its mutually exclusive condition answers
  this 400 instead of 409 `conflict`. Zero keeps its meaning everywhere, and
  bucket metageneration conditions do not change.
- An upload reports a refused precondition before it checks the upload type
  and object name, as it already reported a malformed one. A resumable upload
  initiation now names the parameter, for example `Invalid
  ifMetagenerationMatch`, labelled `text/html` like the other query errors of
  an upload, instead of `Invalid upload precondition`. It still refuses a
  metageneration of 0.
- A `setIamPolicy` refusal of a basic or custom role, a `group:`, `domain:` or
  `deleted:` member or a federated principal now names the IAM policy input,
  for example `gcs-mimic does not support IAM policy basic or custom role; omit
  it, for example use roles/storage.objectViewer with user: members`, as gRPC
  does. It used to call the input a bucket API setting. The status stays 400
  `badRequest`.

## XML request errors

- A repeated or non-ASCII precondition header (`x-goog-if-generation-match`
  and the other conditions) answers `Multiple precondition header values.` or
  `Invalid precondition header.` on every route that reads it. PUT, copy and
  resumable initiation used to answer `Expected one header value.` or
  `Header must be representable as ASCII.`. Multipart uploads still refuse
  every precondition header. The codes do not change.
- An idempotency token on an XML read needs visible text, as on an upload. The
  XML API's own routes name the header when they refuse a token:
  `Expected a single x-goog-gcs-idempotency-token header.` or
  `Expected a non-empty x-goog-gcs-idempotency-token header.`, and a non-text
  one answers `Header must be representable as ASCII.`. A PUT used to answer
  `Expected one header value.` or `Expected a non-empty retry token.`. A
  request on a resumable session URI uses the JSON wording above.
- An anonymous request with `x-goog-acl` now reads
  `Anonymous callers cannot specify x-goog-acl; authenticate or omit
  x-goog-acl`, in the words JSON and gRPC use for their fields, instead of
  naming `x-goog-acl on upload`. The code does not change.

## gRPC errors

- A permission refused to the anonymous caller now names the permission and
  the caller, as JSON, XML and the legacy bucket methods did, for example
  `Anonymous caller does not have storage.objects.get access to the Google
  Cloud Storage object. Permission 'storage.objects.get' denied on resource
  (or it may not exist).`. Both Storage APIs used to answer `Login Required`
  for objects, and Storage v2 for buckets too. The code stays
  `UNAUTHENTICATED`. A refusal that names no permission, such as a held
  object, still answers `Login Required`.

## Storage v2 uploads

- A WriteObject, BidiWriteObject, resumable or appendable upload whose
  resource sends no content type, which proto3 cannot tell from an empty one,
  now stores the object without one, as JSON media and multipart uploads do.
  The object reports an empty content type and a media read serves
  `application/octet-stream`. These uploads used to store
  `application/octet-stream`. XML uploads keep that default.

## Import

- Import preflight now refuses a custom time that publication refuses, a year
  `0000` or a fraction of ten or more digits, as a blocking `CustomTime`
  finding. A dry run reports it, and an import stops before it creates the
  destination. Such an import used to pass the dry run and fail during
  publication, leaving the destination it had created and an import journal in
  progress.

## XML reads

- An XML HEAD now answers from the object's metadata without opening the
  object's data, as the JSON metadata GET already does. A HEAD of an object
  whose data cannot be opened, for example because its blob file is gone,
  answers 200 with the same headers instead of 503. A GET of that object still
  answers 503.
- The answer that completes a resumable upload at an XML session URI now
  sends `x-goog-encryption-algorithm` and `x-goog-encryption-key-sha256` for
  an object that a customer-supplied key encrypts, as XML GET and PUT do. Only
  a session that a JSON initiation opened with a key can complete this way. The
  completion keeps its single `x-goog-hash` field with both algorithms.

## Startup

- When opening the catalog fails at startup and releasing the catalog then
  fails too, the diagnostics now list the close failure under `data_dir` after
  the setup failure. 0.28.1 reported only the setup failure. The process still
  exits with code 1.

## Compatibility and migration

No configuration, catalog schema or stored data changes. A client that matched
the field named in an unsupported-field error or the text of another error
above, that sent a non-text idempotency token to a read, that sent a negative
object precondition to a JSON route, that expected `application/octet-stream`
as the stored type of a Storage v2 upload sent without one, or that relied on
HEAD failing for an object with missing data, sees the answers above. The
pinned SDKs send a UUID as the idempotency token and no negative precondition.
A dry run of an import source whose custom time publication refuses now
reports a blocking finding instead of passing.
