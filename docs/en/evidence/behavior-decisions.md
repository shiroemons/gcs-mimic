# Behavior decisions evidence, 2026-11-29

This page records the evidence gathered for the behavior decisions in the
[Rust hardening slice plan](../slices/rust-hardening.md#behavior-decisions).
It is the basis for the choices the plan lists. It does not record any choice
that is still pending.

Following [no live Cloud Storage contact](../development.md#no-live-cloud-storage-contact),
nothing contacted Cloud Storage, the metadata server or any other Google API
endpoint, and no credentials were used. The sources are, in the development
guide's order:

1. The pinned SDK sources. Go, Node, Ruby (with Rails Active Storage),
   Python, PHP and Rust were read from the local dependency caches. Java,
   C++ and .NET were read at their pinned tags on GitHub.

   | SDK | Pinned version |
   | --- | --- |
   | Go | `cloud.google.com/go/storage` v1.71.1 |
   | Node | `@google-cloud/storage` 9.0.0 |
   | Ruby | `google-cloud-storage` 1.62.2, `activestorage` 8.1.4.1 |
   | Python | `google-cloud-storage` 3.17.2 |
   | PHP | `google/cloud-storage` v2.7.0 |
   | Rust | `google-cloud-storage` 1.22.0 |
   | Java | `google-cloud-storage` 2.79.0, from `googleapis/google-cloud-java` tag `v1.97.0` |
   | C++ | google-cloud-cpp v3.14.2 |
   | .NET | Google.Cloud.Storage.V1 5.0.0 and Google.Apis.Storage.v1 1.76.0.4250 |

   - Java: `googleapis/java-storage` has no 2.79.0 tag, so its sources were
     read from the monorepo tag that lists that version.
   - .NET: the source of the generated 1.76.0.4250 model is not tagged. Facts
     about it come from the pinned package's XML documentation.
2. Google's Cloud Storage documentation, read on 2026-11-29. Most pages were
   last updated on 2026-11-17.
3. The pinned `storage.proto` and `timestamp.proto` under `src/grpc/proto`,
   and the pinned Discovery copy that [sources](../sources.md#discovery-document)
   names.

## Decided: XML resumable completion headers

The owner decided on 2026-11-26 that the completion shares the ETag rule and
follows the XML header reference and the pinned SDKs' hash parsers, keeping
its combined `x-goog-hash` field unless those settle the format.

- **Documentation.**
  - The XML [HTTP headers reference](https://docs.cloud.google.com/storage/docs/xml-api/reference-headers)
    shows `x-goog-hash` both as one field per algorithm and as
    `crc32c=n03x6A==,md5=Ojk9c3dhfxgoKVVHYwFbHQ==`. It adds that "HTTP
    considers comma separated header values as equivalent to separate headers
    with identical keys."
  - The HEAD Object and multipart part upload pages show one field per
    algorithm. No page shows the answer to an XML resumable completion.
- **SDKs.**
  - The SDKs that parse XML hashes accept both spellings:
    - Go `reader.go:336-345` splits each field on commas;
    - Java `ChecksumResponseParser.java:60-73`;
    - Python `_media/_helpers.py:232-235`.
  - Java, PHP and .NET complete XML resumable uploads. None of them reads the
    completion's `x-goog-hash`:
    - Java requires `x-goog-stored-content-length` (`JsonResumableSessionPutTask.java:147-166`);
    - PHP returns only the body (`SignedUrlUploader`);
    - .NET reads nothing (`SignedUrlResumableUpload.cs:30`, `ResumableUpload.cs:621-623`).
- **Result.** Nothing settles the format, so the completion keeps its
  combined field.
- **Encryption headers.** The [customer-supplied encryption keys](https://docs.cloud.google.com/storage/docs/encryption/customer-supplied-keys)
  guide says: "When using the XML API, the response includes the following
  headers". It lists `x-goog-encryption-algorithm` and
  `x-goog-encryption-key-sha256`. The completion now sends both for an object
  that a key encrypts.

## Pending: evidence for the owner

Each entry names the slice plan's item and gives what the sources say.

- **Custom time in import preflight and publication.**
  - `Timestamp` covers "0001-01-01T00:00:00Z to 9999-12-31T23:59:59.999999999Z"
    (`timestamp.proto:53`), and its JSON form has at most nine fractional
    digits (`timestamp.proto:113`).
  - RFC 3339 allows years from 0000 and any number of fractional digits.
  - No SDK writes either spelling itself.
  - Reading year 0000 fails in Python (`_helpers/__init__.py:69-80`) and
    Rust (`timestamp.rs:137-140`).
  - Reading ten or more fractional digits fails in Java (`DateTime.java:45-48`),
    Python and .NET (`DiscoveryFormat.cs:121-139`).
  - .NET's `CustomTimeDateTimeOffset` also fails on a fraction that does not
    have 0, 3, 6 or 9 digits.
- **Negative and zero preconditions on JSON routes.**
  - The [request preconditions](https://docs.cloud.google.com/storage/docs/request-preconditions)
    page and the protos document 0 as "no live version". They say nothing
    about negative values on the JSON API.
  - The XML reference gives "Zero or any positive number" for generation and
    "Any positive number" for metageneration.
  - None of the nine SDKs checks the sign before sending a value, and none
    sends a negative value of its own:
    - Go's `-1` is a local sentinel that it never sends (`storage.go:105,2309-2312`);
    - examples of forwarding without a check are Go `storage.go:2320-2333`,
      Java `UnifiedOpts.java:426-428` and Python `_helpers.py:681-691`.
  - No SDK relies on a server comparing a negative value.
- **Idempotency token input.**
  - Every SDK that sends `x-goog-gcs-idempotency-token` sends a hyphenated
    UUID v4: Go `invoke.go:118`, Java `Retrying.java:338-344`, Node, PHP,
    Rust, C++ and .NET. Python and Ruby send none.
  - Tokens go on JSON GET (Go, Node, C++, .NET), XML GET (Go) and XML
    resumable PUT (PHP). No SDK sends one on an XML copy.
  - The JSON [parameters](https://docs.cloud.google.com/storage/docs/json_api/v1/parameters)
    page gives only "A string of characters".
- **Trailing DNS root dot.** No SDK adds or normalizes a root dot on a host
  (Go `storage.go:446-455`, Java `StorageImpl.java:849` and the other seven).
  No documentation mentions one on a request host.
- **JSON bucket metageneration syntax.**
  - No SDK sends a leading `+`; each formats integers with its standard
    conversion.
  - Go's JSON client sends `ifMetagenerationMatch=0` on lockRetentionPolicy
    when no condition is given (`http_client.go:465-469`).
- **Omitted content types.**
  - Go's own integration test (`integration_test.go:4226-4246`) expects an
    empty content type back over both HTTP and gRPC when the upload forces
    one. gcs-mimic's gRPC upload stores a default instead.
  - Rust, C++, .NET and Ruby can send no type or an empty one. No SDK was
    found that depends on `contentType` being present in the returned
    resource.
  - The documentation is inconsistent. Some pages describe a stored empty
    type that reads as `application/octet-stream`; others say the upload
    sets that type.
- **Completed resumable sessions used across adapters.**
  - No SDK moves a session between transports:
    - Go takes a gRPC upload ID only from its own `StartResumableWrite`
      (`grpc_writer.go:1649-1658`);
    - Java refuses the move (`GrpcStorageImpl.java:847-850`).
  - C++ sends a session string that an application restores into a client
    of another transport (`client.h:1181-1205`).
  - Status queries of a completed session expect the object resource:
    - JSON: 200 with the resource in Java, Rust, C++, Node, PHP and .NET;
      Python's `recover()` accepts only 308;
    - gRPC: Java and C++ require the resource in the QueryWriteStatus answer.
  - The documentation does not say whether a session URI works across APIs.
- **Unknown gRPC upload IDs.**
  - `QueryWriteStatus` documents `NOT_FOUND` for a missing object
    (`storage.proto:588-590`). The same proto lists `INTERNAL` among the
    errors to retry with backoff (`storage.proto:466-467`).
  - Go, Java and C++ retry `INTERNAL` until their deadline and fail at once
    on `NOT_FOUND`:
    - Go `invoke.go:294`, 32 seconds per chunk by default;
    - Java `StorageException.java:54-63`;
    - C++ `retry_policy.h:30-36`, 15 minutes by default.
- **Retrying an invalidated XML upload.**
  - PHP (`ResumableUploader.php:206`) and .NET (`ResumableUpload.cs:680-686`)
    treat any 2xx answer as completion. A 204 from an invalidated session
    makes them report success without an object.
  - Java treats only 200 and 201 as success (`UploadFailureScenario.java:296-298`).
  - The documentation answers a cancelled XML session with 204 on every
    later request. It answers a session that is no longer valid with 410
    within a week and 404 after.
- **Wording for anonymous denials.** The JSON status code examples answer a
  request without credentials with 401 "Login Required". No page gives the
  gRPC wording.

The repetition precedence of upload and metadata headers, the XML
precondition header wording, the canned ACL wording and the JSON response
options on an XML session URI have no evidence in these sources beyond what
the slice plan already records. They remain local choices.
