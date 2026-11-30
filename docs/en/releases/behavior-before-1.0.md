# Behavior changes before 1.0

These changes ship together in [1.0.0](1.0.0.md), the release that freezes the
public contract, as the [release policy](../release-policy.md#the-100-gate)
decided on 2026-11-30. Each changes an answer that a client or an operator can observe. The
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
- An upload ID that the emulator cannot read, that names no session or a
  session under another bucket, or whose session expired now answers
  `NOT_FOUND` `No resumable write has this upload_id, or it has expired; call
  StartResumableWrite to start the upload again` on QueryWriteStatus,
  CancelResumableWrite and a resumed WriteObject or BidiWriteObject. These
  calls answered `INTERNAL` `We encountered an internal error. Please try
  again.`, which the Go, Java and C++ clients retry until their deadline.
  Cloud Storage was recorded answering `INTERNAL` for an unknown ID; the
  emulator now departs from that recording, following storage.proto, which
  documents `NOT_FOUND` from QueryWriteStatus when the object does not exist.
  Text that is no upload ID still answers `INVALID_ARGUMENT`.
- QueryWriteStatus and a resumed write on a session that a JSON or XML session
  URI completed answer `FAILED_PRECONDITION` `Upload was completed through a
  JSON or XML session URI, and gRPC cannot report that result; call GetObject
  instead` instead of `INTERNAL` `Invalid upload completion`.
  CancelResumableWrite keeps answering `Upload has already been completed.`.

## Resumable session URIs

- A status request or DELETE on the JSON session URI, and a PUT on the XML
  session URI, for a session that a Storage v2 write completed answer 400
  `Upload was completed over gRPC, and this session URI cannot report that
  result; get the object instead`, as plain text on JSON and as
  `InvalidArgument` on XML. The JSON session URI used to answer 200 with the
  stored Storage v2 object's bytes as a JSON array.
- The XML session URI answers a session that a JSON initiation opened from
  the stored object, without the initiation's `fields` and `projection`. A
  `fields` selection that left out the generation, size or hashes made it
  answer 503 `The completed upload has no stored object response.` for an
  upload that had succeeded. The JSON session URI keeps applying them.
- A PUT to an XML session that a refused final request ended, such as one
  with a malformed checksum header or a completion that could not publish,
  repeats that refusal with the same status, code and message, also after a
  restart. It used to answer 204, which a client can take for a completed
  upload. A 304 that a not-match precondition of a JSON initiation caused is
  repeated the same way. A DELETE of such a session and every request on a
  cancelled XML session still answer 204. An XML session that ended without a
  kept refusal, through the JSON session URI or under an earlier release,
  answers a PUT with 410 `InvalidArgument` `Upload session is no longer active`
  instead of 204.
- A PUT or DELETE with an upload ID on the XML URI of another object than the
  session's answers 404 `NoSuchUpload` whatever state the session is in. On a
  cancelled or ended session it used to answer 204.
- A completed session row without a stored response, which the catalog schema
  forbids, answers as corrupt stored data on every API: 503 or `UNAVAILABLE`
  `Object storage is unavailable: stored data is corrupt; restore a valid data
  directory`. It used to answer `internal storage failure (private backend
  details withheld)`, which named no remedy.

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

No configuration or catalog schema changes, and existing data directories open
as before. An XML session that a refused request ended keeps the refusal in its
options document as `{"refused": {...}}`, and a release that predates this form
cannot open a catalog that holds one, as with the overrun form. Before going
back to an earlier release, run this one until such sessions pass their
seven-day deadline, when its maintenance deletes them, or start from a fresh
data directory.

A client that matched the field named in an unsupported-field error or the
text of another error above, that sent a non-text idempotency token to a read,
that sent a negative object precondition to a JSON route, that expected
`application/octet-stream` as the stored type of a Storage v2 upload sent
without one, that waited on `INTERNAL` for an unknown upload ID, that read a
completed session through another API's session, that treated a 204 from an
ended XML session as success, or that relied on HEAD failing for an object
with missing data, sees the answers above. The pinned SDKs send a UUID as the
idempotency token and no negative precondition, and none moves a session to
another API on its own. A dry run of an import source whose custom time
publication refuses now reports a blocking finding instead of passing.
