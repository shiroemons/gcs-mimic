# Sources, provenance and unresolved contracts

<!-- markdownlint-configure-file {"MD013": false} -->

Initial research cutoff: **2026-10-21**. Later slice-specific source checks and
executed conformance evidence are recorded below and in the feature ledger.

## Reproducible source snapshots

| Source | Evidence |
| --- | --- |
| [JSON Discovery copy, discovery-artifact-manager](https://github.com/googleapis/discovery-artifact-manager/blob/a21535716fb55fafd11f5bec842acc5ea742ed09/discoveries/storage.v1.json) | Apache-2.0; revision 20261009; 87 methods; 38 schemas; SHA-256 `29a43bad9086086cef7da19b7fad6f26afda3d1cb1e3c72c5ba263c0726609c7` |
| [Storage v2 protobuf](https://github.com/googleapis/googleapis/blob/master/google/storage/v2/storage.proto) | 24 direct RPCs; Git blob `f56e4f3e0a0795ae8dc45f322477ee14b96d5291` |
| [Control generated Go reference](https://docs.cloud.google.com/go/docs/reference/cloud.google.com/go/storage/latest/control/apiv2/controlpb) | 39 full method constants, matching the current proto |
| [XML method reference](https://docs.cloud.google.com/storage/docs/xml-api/reference-methods) | 52 operation variants, with bucket metadata subresources separated |
| [FeatureConfigs](https://docs.cloud.google.com/storage/docs/json_api/v1/featureConfigs) | 5 v2 REST methods tracked outside the v1 Discovery snapshot |
| [Storage Insights REST](https://docs.cloud.google.com/storage/docs/insights/reference/rest) | 20 REST methods, including common-service methods |
| [Storage Batch Operations REST](https://docs.cloud.google.com/storage/docs/storagebatchoperations/reference/rest) | 13 REST methods, including common-service methods |
| [Release notes](https://docs.cloud.google.com/storage/docs/release-notes) | Semantic changes, preview features and deprecations beyond schema changes |

Exact Git blob identities, SHA-256 values and upstream paths for the eight extended proto/service-config snapshots are in `compatibility/upstream/source-manifest.json`. Factual extracts are packaged; upstream prose is not reproduced as documentation.

Source URLs on a moving branch may change after this date. Re-fetch and record the new identity when implementing or refreshing a slice. Do not confuse a Git blob identity with a repository commit SHA.

### Discovery document

The packaged extracts `compatibility/upstream/json-methods.json` and `json-schemas.json` come from the Discovery document copy that Google publishes in its open-source [discovery-artifact-manager](https://github.com/googleapis/discovery-artifact-manager) repository under Apache-2.0, pinned to commit `a21535716fb55fafd11f5bec842acc5ea742ed09`. No repository tool fetches the live Discovery endpoint; see the development guide's [no live Cloud Storage contact](development.md#no-live-cloud-storage-contact) rule. On 2026-11-26 both extracts were derived again from the pinned copy, with descriptions removed, and matched exactly. They were first taken on 2026-10-21 from the live endpoint (revision 20261013), whose method, parameter and schema content matched this copy; only the revision and etag differed. To refresh the extracts, take a newer copy from that repository (google-api-go-client's `storage/v1/storage-api.json` carries the same document under BSD-3-Clause) and record its commit and digest here and in `source-manifest.json`. These documents describe the API surface; they do not verify service behavior.

## Known contract questions

| ID | Question | Required action |
| --- | --- | --- |
| SPEC-001 | Atomic move eligibility for flat-namespace buckets is not established | The overview states HNS-only; omission of that restriction on the dedicated page does not prove its removal. Reconcile current compatibility tables, release notes and an authorized real-service fixture before choosing a strict rule. Never substitute copy plus delete for atomic move. |
| SPEC-002 | Folder rename precondition parameter spellings differ | Discovery uses ifSourceMetagenerationMatch/NotMatch; the dedicated page uses ifMetagenerationMatch/NotMatch. Verify accepted protocol-specific names and exact error behavior. |
| SPEC-003 | Bulk restore matchGlob versus matchGlobs discrepancy | Determine the accepted request field and any transitional aliases from current SDK schemas and authorized conformance evidence. |
| SPEC-004 | FeatureConfig bucket selectors: regex schema versus exact-name guidance | Verify the current preview restrictions. Do not infer enabled regex behavior from a field name. |
| SPEC-006 | Discovery and proto exposure do not establish launch stage or availability | Check launch stage and eligibility for less documented routes, lifecycle matchesPattern early access and preview features. Reserved satisfiesPZS/satisfiesPZI outputs must not be interpreted as real residency guarantees. |
| SPEC-007 | Shared LRO definitions need per-service applicability verification | A registered Operations service does not guarantee all five methods for every operation. Verify unsupported/cancellation behavior; Delete is not Cancel and Wait is not an unconditional completion promise. |
| SPEC-017 | Strict authentication error details and missing-bucket authorization are partly undocumented | The `authError` message/location, longer 403 messages, `WWW-Authenticate`, missing-bucket 404/403, `projection=full` permissions and the 412-before-403 overwrite order need authorized real-service evidence. Local choices are listed in the [strict authentication contract](slices/strict-auth.md). |

## Bucket metadata PATCH source check

Checked on **2026-10-23**: [PATCH](https://docs.cloud.google.com/storage/docs/json_api/v1/buckets/patch),
[Bucket resource](https://docs.cloud.google.com/storage/docs/json_api/v1/buckets),
[partial updates](https://docs.cloud.google.com/storage/docs/json_api#partial-updates),
[label updates](https://docs.cloud.google.com/storage/docs/using-bucket-labels),
[storage classes](https://docs.cloud.google.com/storage/docs/storage-classes) and
[status codes](https://docs.cloud.google.com/storage/docs/json_api/v1/status-codes).
The [contract](slices/bucket-metadata-patch.md) records Discovery revision
`20261013`, SHA-256 `1f74b7a93b3d2872cc332fc20dafae1657fc255930ce336618bea3d0b4d95ae0`,
and supplementary googleapis commit `14a161a98ef045be80c12ab69d924504a756f109`.
The [executed comparison](evidence/bucket-metadata-patch-comparison.md) pins
fake-gcs-server v1.56.1 and the official Go serializer revisions/digests.
The gcp-storage-emulator v2026.07.19
[bucket handler](https://github.com/oittaa/gcp-storage-emulator/blob/v2026.07.19/src/gcp_storage_emulator/handlers/buckets.py)
was source-reviewed at commit `8262eb4b95e219a89a24c93703225b727433a0e6`,
file SHA-256 `ce160c2cffdc84937d868a80ea91bed8141b5c2eae9cd623db228cf9fcfec01f`:
`_patch_bucket` assigns the supplied labels map and ignores
whole-field null, without per-label merge/deletion logic. No execution claim is
made for that product. SPEC-BUCKET-PATCH and SPEC-017 retain provider questions;
no reference implementation overrides the official contract.

## Strict authentication sources

Checked on 2026-10-22; each page displayed "Last updated 2026-10-21 UTC".

| Source | Use |
| --- | --- |
| [JSON API status codes](https://docs.cloud.google.com/storage/docs/json_api/v1/status-codes) | 401 `required` example, `authError` reason and 403 `forbidden` example |
| [IAM permissions for JSON methods](https://docs.cloud.google.com/storage/docs/access-control/iam-json) | Permission per supported route and the overwrite `storage.objects.delete` requirement |
| [IAM roles for Cloud Storage](https://docs.cloud.google.com/storage/docs/access-control/iam-roles) | Pinned 20-role `storage.*` permission snapshot in `src/auth/roles.rs` |

## Public object read source pins

Checked on **2026-10-22** for the
[public object read contract](slices/public-object-reads.md). The SHA-256 values
identify complete HTML or raw source bytes fetched that day, not normalized
extracts or a claim that moving documentation URLs are immutable. Storage pages
displayed a last-update date of 2026-10-21. The original research cutoff above
does not override these later slice-specific checks.

| Source | SHA-256 |
| --- | --- |
| [XML GET Object](https://docs.cloud.google.com/storage/docs/xml-api/get-object-download) | `1a26e94f3a6a2a9c300d81dfca13c0ca0bdc1c671e7e35f5edf9fe36eff7ff43` |
| [XML HEAD Object](https://docs.cloud.google.com/storage/docs/xml-api/head-object) | `d4a2788c37fb4d6e4f703976d32c0a965c7c61418c9d4c96bf8c82dcf610155b` |
| [XML headers](https://docs.cloud.google.com/storage/docs/xml-api/reference-headers) | `3d254725a572ad08b58bbbc38f32202fc820b361dfb48d9b8b09274bd35f5bdb` |
| [XML status codes](https://docs.cloud.google.com/storage/docs/xml-api/reference-status) | `9b786af795be3d89bbc70b11e8e812a204fa5d160e50b9df23b91e795d91801e` |
| [Request endpoints](https://docs.cloud.google.com/storage/docs/request-endpoints) | `217a385a30c18be4925d082dfd4bd3f35eec62d50afd0f4428ac2588b6c0eaf3` |
| [Storage IAM](https://docs.cloud.google.com/storage/docs/access-control/iam) | `4592ab72666799b4788325f200c35c97afcb43a8e930981c5e0579e286667684` |
| [IAM principals](https://docs.cloud.google.com/iam/docs/principals-overview) | `cb2d4042a70f600de7a018c72f6a0a1dcc7eff29ba4fab69415ffa748b7206c5` |
| [Make data public](https://docs.cloud.google.com/storage/docs/access-control/making-data-public) | `863f3184e544e2555d82f9b8369ef513ac9b9bab46030fbaaed227ba6271c39a` |
| [Public access prevention](https://docs.cloud.google.com/storage/docs/public-access-prevention) | `97eb5fded3996c5bc47d3ef6cf7e831851945b2cd7168db8c441f16312c18372` |
| [Object metadata](https://docs.cloud.google.com/storage/docs/metadata) | `0227a9749462c0c29366d0feab53c73867bbe3cd194c980b49bf60c8fa28aa8c` |
| [JSON headers](https://docs.cloud.google.com/storage/docs/json_api/v1/parameters) | `992c1e95ee04da0709ff187ea743a01801a9bda4a92c6959d4df18e602c67b60` |
| [Go storage/v1.70.0 http_client.go](https://github.com/googleapis/google-cloud-go/blob/storage/v1.70.0/storage/http_client.go) | `a74c0157e327096d641d4a8ca8b544ec6b2e4f8c9e64c463f5d8155e1cec50d0` |
| [Go storage/v1.70.0 reader.go](https://github.com/googleapis/google-cloud-go/blob/storage/v1.70.0/storage/reader.go) | `e0d84a656d4a43610169a9700f12d7aea5ede4b274ca84a5a3e4d06c77a4bfe8` |
| [fake-gcs-server v1.56.1 server.go](https://github.com/fsouza/fake-gcs-server/blob/v1.56.1/fakestorage/server.go) | `abe448cd575fbc5687a2527031c3b72fc1ff4b109b12333d1b1d031ab533c005` |
| [fake-gcs-server v1.56.1 object.go](https://github.com/fsouza/fake-gcs-server/blob/v1.56.1/fakestorage/object.go) | `cfd884eb03aa429f6b681bef8ca1923c600b24beb850c0620121c0c23110a56b` |

The Go entries identify SDK behavior at the pinned tag. The fake-gcs-server
entries are comparison-only source reviews; neither implementation overrides
Google documentation. No real-cloud differential tests were run.

Independent dependency checks on the same date used the official
[Rust stable channel](https://static.rust-lang.org/dist/channel-rust-stable.toml),
[crates.io sparse registry](https://index.crates.io/config.json),
[Go releases](https://go.dev/dl/?mode=json),
[Storage module](https://proxy.golang.org/cloud.google.com/go/storage/@latest),
[OAuth2 module](https://proxy.golang.org/golang.org/x/oauth2/@latest),
[API module](https://proxy.golang.org/google.golang.org/api/@latest),
[Rust image registry](https://registry-1.docker.io/v2/library/rust/manifests/slim-trixie)
and [Distroless registry](https://gcr.io/v2/distroless/cc-debian13/manifests/nonroot).
All checked stable versions/digests matched the pins; the
[slice-start command output](evidence/public-reads-dependencies.txt) records the
complete detector result, including Actions and auxiliary container inputs.

## Resumable upload source pins

Fetched and read on **2026-10-22** for the
[resumable upload contract](slices/resumable-upload.md). SHA-256 identifies the
complete fetched HTML, JSON or raw source bytes, without normalization. Moving
documentation URLs are dated snapshots; tagged SDK sources and the protobuf
commit below pin upstream identities. The legacy how-to redirects to the
performing guide; its fetched HTML has a distinct digest.

| Source | SHA-256 |
| --- | --- |
| [Perform resumable uploads](https://docs.cloud.google.com/storage/docs/performing-resumable-uploads) | `0973619be28577c2e854b4e9cedb2ac3c90c0d74f6b7a71cee0fcbb6be78e630` |
| [Resumable uploads](https://docs.cloud.google.com/storage/docs/resumable-uploads) | `0e81715be46aaa2352b83e31b45dc18fe5d9b56fded5062c783e315b8f95dc9c` |
| [Legacy JSON resumable how-to](https://docs.cloud.google.com/storage/docs/json_api/v1/how-tos/resumable-upload) | `aac3ebeee22a64cd1e15fd90dfb4468a838eddfb27c1e50aea81ec5960420c16` |
| [JSON objects.insert](https://docs.cloud.google.com/storage/docs/json_api/v1/objects/insert) | `4715ca06e4f5478e8c42ae1e376ed5990e4b3a83161b4d27ad610366e0182447` |
| [Live Discovery, revision 20261013](https://storage.googleapis.com/$discovery/rest?version=v1) | `1f74b7a93b3d2872cc332fc20dafae1657fc255930ce336618bea3d0b4d95ae0` |
| [JSON headers](https://docs.cloud.google.com/storage/docs/json_api/v1/parameters) | `72a6db7b449430c74671be69460e7c1e8121a8e0f7e74005b3b94790d9f6e856` |
| [Data validation](https://docs.cloud.google.com/storage/docs/data-validation) | `706320d7d4fef670b8edeb2d032b40434937a1e76f830606cc211670fdc01712` |
| [JSON status codes](https://docs.cloud.google.com/storage/docs/json_api/v1/status-codes) | `d6d1fc92e1c62731043d7fccee326765b09c9cf8853bcd07142437ef6c62e4e9` |
| [Retry strategy](https://docs.cloud.google.com/storage/docs/retry-strategy) | `4d1d4073f875961884f8084b2c259dbb6ba9691d4e8286b86db852c8c80d26ca` |
| [JSON IAM permissions](https://docs.cloud.google.com/storage/docs/access-control/iam-json) | `21047651eb43dfbf948c0f13e4b45361b1cc027d7369d801d3c191747f4bbe96` |
| [Storage v2 proto at d73dfb3c3be52245625b951b9c0bcf65163c549f](https://github.com/googleapis/googleapis/blob/d73dfb3c3be52245625b951b9c0bcf65163c549f/google/storage/v2/storage.proto) | `a0df6132967b97a89be248f1f24d277ee8df8f8d885db1d4af6249469ff0c1cf` |
| [Go storage/v1.70.0 writer.go](https://github.com/googleapis/google-cloud-go/blob/storage/v1.70.0/storage/writer.go) | `639be4270a948e984c90bb527fd78eb68cf2f2c8b9440bc5faf64d853c38acef` |
| [Go storage/v1.70.0 http_client.go](https://github.com/googleapis/google-cloud-go/blob/storage/v1.70.0/storage/http_client.go) | `a74c0157e327096d641d4a8ca8b544ec6b2e4f8c9e64c463f5d8155e1cec50d0` |
| [API v0.307.0 resumable.go](https://github.com/googleapis/google-api-go-client/blob/v0.307.0/internal/gensupport/resumable.go) | `f02844474c0dd9aef774c2f6605f93b58caa87845f786c37633cdd543fb43141` |
| [API v0.307.0 media.go](https://github.com/googleapis/google-api-go-client/blob/v0.307.0/internal/gensupport/media.go) | `47c81438de78d304c1c2076dddb6a745ac01fe63b6193feee3cb8f8a2bc1003d` |
| [API v0.307.0 storage-gen.go](https://github.com/googleapis/google-api-go-client/blob/v0.307.0/storage/v1/storage-gen.go) | `a21d6476e9c7a20c1853ce8629e63d10572911488fc457e21e182674b6d3222e` |
| [fake-gcs-server v1.56.1 upload.go](https://github.com/fsouza/fake-gcs-server/blob/v1.56.1/fakestorage/upload.go) | `8713b9787c5cf48b22700f332efc847658e3200d6d74e3fd081b7761783e424c` |

The Go sources establish this pinned client's POST, no-308 override and final
automatic checksum request construction. The fake-gcs-server source is a
comparison only; its alternate x-goog-upload command handling is not an
authoritative JSON specification. Storage v2 is a separate protocol and does
not resolve JSON error ambiguities. No comparison suite or cloud differential
test was run. SPEC-RSM-* entries in `compatibility/gaps.json` retain unresolved
path, error/concurrency, permission timing and automatic multi-origin questions;
SPEC-013 continues to own invocation-token response replay.

## Timeouts and limits behind the local defaults

Checked on **2026-11-06** for the connection, capacity and soft delete defaults, and the two status code pages again on **2026-11-08** for the timeout replies. These pages move, so the table records what each said on that date.

| Source | What it says |
| --- | --- |
| [JSON status codes](https://docs.cloud.google.com/storage/docs/json_api/v1/status-codes) | 408 `uploadBrokenConnection`, the only 408 reason: "The request timed out. You should retry the request using truncated exponential backoff." 503 `backendError`: "We encountered an internal error. You should retry the request using truncated exponential backoff." No seconds. |
| [XML status codes](https://docs.cloud.google.com/storage/docs/xml-api/reference-status) | `RequestTimeout` is listed under 400, not 408: "Your socket connection to the server was not read from or written to within the timeout period." 408 lists `uploadBrokenConnection`, spelled with a lowercase `u`: "The request timed out. Retry using exponential backoff". No seconds. |
| [Best practices](https://docs.cloud.google.com/storage/docs/best-practices) | "For upload traffic, we recommend setting reasonably long timeouts." No seconds. |
| [Quotas and limits](https://docs.cloud.google.com/storage/quotas) | Maximum object size 5 TiB, "regardless of write method". A resumable session has 7 days from initiation. Simultaneous XML multipart uploads for an object and how long one may stay unfinished are both "Unlimited". No limit on connections or concurrent resumable sessions. |
| [Retry strategy](https://docs.cloud.google.com/storage/docs/retry-strategy) | Retries HTTP 408, 429 and 5xx. Lists client library timeouts, such as a 120-second Python deadline and 20-second Java read and connect timeouts, but no server timeout. |
| [Soft delete](https://docs.cloud.google.com/storage/docs/soft-delete) | "The default retention duration is 7 days and you can customize the retention duration between 7 days and 90 days." A retention of 0 disables it. |

**Cloud Storage documents no seconds for waiting on a request head, for silence on a body or for a whole request.** The defaults of `header_read_timeout_ms` (30000), `body_inactivity_timeout_ms` (disabled), `request_timeout_ms` (180000), `object_request_timeout_ms` (disabled) and `catalog_wait_timeout_ms` (120000) are local choices: a slow client should not reach them, and no default bounds a whole upload, as the "reasonably long" recommendation asks. They are not observed provider values.

The timeout replies use the codes above for what each limit measures. A request body that stays silent past `body_inactivity_timeout_ms` is a socket the client stopped writing to, so the JSON API answers 408 `uploadBrokenConnection` and the XML API 400 `RequestTimeout`. An upload past `object_request_timeout_ms` answers 408 `uploadBrokenConnection` in both APIs, and a handler with no response ready within `request_timeout_ms` answers 503 `backendError` (XML `ServiceUnavailable`). The pairing of each limit with a code is a local choice; no real-cloud differential confirms it.

The following are also local choices, not provider behavior:

- `max_connections` of 1024 and `max_object_bytes` of 5 TiB. Only the object size comes from the quotas page.
- Unlimited active resumable sessions, unfinished rewrites, XML multipart uploads and derived transfers.
- Soft delete off by default and retention from 1 second, below the seven-day minimum. Both differ from the page above, as `SPEC-SOFT-DELETE` records; the 7776000-second (90-day) ceiling follows Cloud Storage.
- `max_buckets_per_batch`, `max_sync_entries`, `max_sync_depth`, `max_seed_entries`, `max_seed_depth` and the `import` limits, all unlimited by default. The quotas page states no number of buckets per project or objects per bucket, and these inputs are trusted and local, so a named value only sizes what one local operation takes on.
- A synchronized tree that stops at 1024 levels, a bucket file of 1 GiB, an identity file of 16 MiB with a token of 8 KiB, and 1,000,000 retained conflict entries.

**`max_grpc_streams` defaults to 100 because of a protocol recommendation, not an observed provider value.** [RFC 9113 section 6.5.2](https://www.rfc-editor.org/rfc/rfc9113.html#section-6.5.2) says of `SETTINGS_MAX_CONCURRENT_STREAMS`: "It is recommended that this value be no smaller than 100, so as to not unnecessarily limit parallelism."

## Documented limits that remain

gcs-mimic removes fixed limits unless Cloud Storage documents them as part of its contract, and it waits rather than refusing when a local resource is busy. These limits remain, checked on **2026-11-06** and again on **2026-11-07**.

| Limit | gcs-mimic | What the official page says |
| --- | --- | --- |
| Object size | `max_object_bytes`, at most 5 TiB | [Quotas and limits](https://docs.cloud.google.com/storage/quotas): 5 TiB, regardless of write method. |
| XML multipart parts | 10,000 per upload, numbered 1 to 10,000 | [Quotas and limits](https://docs.cloud.google.com/storage/quotas): 10,000 parts. [PUT object multipart](https://docs.cloud.google.com/storage/docs/xml-api/put-object-multipart): "`partNumber` is an integer with a mimimum value of 1 and a maximum value of 10,000." |
| XML multipart part size | At most 5 GiB; at least 5 MiB except for the last part | [Quotas and limits](https://docs.cloud.google.com/storage/quotas) and [Multipart uploads](https://docs.cloud.google.com/storage/docs/multipart-uploads): 5 MiB to 5 GiB. |
| Resumable session lifetime | 7 days from initiation | [Quotas and limits](https://docs.cloud.google.com/storage/quotas): 7 days. [Resumable uploads](https://docs.cloud.google.com/storage/docs/resumable-uploads): "A session URI expires after one week but can be cancelled prior to expiring." |
| Compose sources | 32 per request | [Quotas and limits](https://docs.cloud.google.com/storage/quotas): 32. [Composite objects](https://docs.cloud.google.com/storage/docs/composite-objects): "You can compose between 1 and 32 source objects." |
| JSON batch | 100 calls; a request smaller than 10,000,000 bytes | [Batch](https://docs.cloud.google.com/storage/docs/batch): at most 100 calls, and "The total batch request payload must be less than 10MB." [Quotas and limits](https://docs.cloud.google.com/storage/quotas) writes "Less than 10 MiB". |

The following are local memory guards, not provider limits, and each answers as a client error:

- JSON documents of 16 MiB. The pages above give no size for them. A bucket can legally hold 1,000 lifecycle prefixes and suffixes of up to 1,024 bytes, and CORS has no documented count.
- A stored policy of 1,600 principal occurrences, the documented 1,500 plus one full ACL of 100, and of 1 MiB. An ACL entity of 272 bytes, the longest form a project ID allows.
- Fixed and custom object metadata of 40 KiB once encoded as JSON. Cloud Storage does not enforce its documented 8 KiB for custom metadata: it stored values of up to 64 KiB through JSON, resumable and XML writes and values of up to 40,000 bytes through Storage v2 writes and updates on 2026-11-15 ([provider probes](evidence/custom-metadata-condition-probes.md)), so this local bound is the only one, on every protocol.
- A gRPC request of 4 MiB, a Storage v2 response of 33 MiB and a Storage v1 response of 4 MiB. A batch part response of 1 GiB, above the largest response that documented limits allow.

**An unfinished XML multipart upload is the one deliberate difference.** [Multipart uploads](https://docs.cloud.google.com/storage/docs/multipart-uploads) says "There is no limit to how long a multipart upload and its uploaded parts can remain unfinished or idle in a bucket", and the quotas page lists "Unlimited". gcs-mimic expires one after seven days. This is an owner decision: abandoned parts do not appear in object listings, so on a local machine they would keep using disk without anyone noticing. `/_internal/reset` and an abort also remove them.

## Important scope boundaries

Cache acceleration, geographic redundancy, production durability, Google identity issuance, KMS execution, billing, BigQuery query execution, managed ML enrichment and external network services cannot be certified by a local emulator test. Track their local state/wire simulations separately from external services.

The Cloud Storage API is distinct from Firebase Storage APIs/Security Rules, IAM Credentials signing, Organization Policy administration, Resource Manager tags, Storage Transfer Service, Pub/Sub and Cloud Monitoring/Logging. Their effects and optional adapters belong in the ledger, but this project must not claim to implement those entire services.

Protocol fields and public APIs are a dated baseline. An inventory is not an assurance that every undocumented combination is known. New accepted cases and upstream changes become new pending work rather than silently expanding an implemented claim.

## Reference index

- <https://blog.rust-lang.org/2026/10/15/Rust-1.99.1/>
- <https://doc.rust-lang.org/cargo/commands/cargo-update.html>
- <https://doc.rust-lang.org/cargo/guide/cargo-toml-vs-cargo-lock.html>
- <https://doc.rust-lang.org/cargo/reference/rust-version.html>
- <https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html>
- <https://doc.rust-lang.org/edition-guide/editions/>
- <https://docs.cloud.google.com/go/docs/reference/cloud.google.com/go/storage/latest>
- <https://docs.cloud.google.com/iam/docs/deny-access>
- <https://docs.cloud.google.com/iam/docs/deny-permissions-support>
- <https://docs.cloud.google.com/ruby/docs/reference/google-cloud-storage/latest/Google-Cloud-Storage>
- <https://docs.cloud.google.com/storage-transfer/docs/overview>
- <https://docs.cloud.google.com/storage/docs/access-control>
- <https://docs.cloud.google.com/storage/docs/access-control/iam>
- <https://docs.cloud.google.com/storage/docs/access-control/iam-json>
- <https://docs.cloud.google.com/storage/docs/access-control/iam-roles>
- <https://docs.cloud.google.com/storage/docs/access-control/signed-urls>
- <https://docs.cloud.google.com/storage/docs/access-control/signed-urls-v2>
- <https://docs.cloud.google.com/storage/docs/access-control/signing-urls-manually>
- <https://docs.cloud.google.com/storage/docs/authentication>
- <https://docs.cloud.google.com/storage/docs/authentication/canonical-requests>
- <https://docs.cloud.google.com/storage/docs/authentication/signatures>
- <https://docs.cloud.google.com/storage/docs/autoclass>
- <https://docs.cloud.google.com/storage/docs/availability-durability>
- <https://docs.cloud.google.com/storage/docs/aws-simple-migration>
- <https://docs.cloud.google.com/storage/docs/batch>
- <https://docs.cloud.google.com/storage/docs/bucket-lock>
- <https://docs.cloud.google.com/storage/docs/bucket-relocation/overview>
- <https://docs.cloud.google.com/storage/docs/cloud-storage-fuse/overview>
- <https://docs.cloud.google.com/storage/docs/consistency>
- <https://docs.cloud.google.com/storage/docs/cross-origin>
- <https://docs.cloud.google.com/storage/docs/encryption>
- <https://docs.cloud.google.com/storage/docs/encryption/customer-managed-keys>
- <https://docs.cloud.google.com/storage/docs/encryption/customer-supplied-keys>
- <https://docs.cloud.google.com/storage/docs/gsutil_install>
- <https://docs.cloud.google.com/storage/docs/hns-overview>
- <https://docs.cloud.google.com/storage/docs/hosting-static-website>
- <https://docs.cloud.google.com/storage/docs/insights/datasets>
- <https://docs.cloud.google.com/storage/docs/insights/inventory-reports>
- <https://docs.cloud.google.com/storage/docs/insights/reference/rest>
- <https://docs.cloud.google.com/storage/docs/interoperability>
- <https://docs.cloud.google.com/storage/docs/ip-filtering-overview>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/buckets>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/buckets/restore>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/featureConfigs/create>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/featureConfigs/delete>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/featureConfigs/get>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/featureConfigs/list>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/featureConfigs/patch>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/folders/rename>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceConfig>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceConfig/folders.locations/getIntelligenceConfig>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceConfig/folders.locations/updateIntelligenceConfig>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceConfig/organizations.locations/getIntelligenceConfig>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceConfig/organizations.locations/updateIntelligenceConfig>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceConfig/projects.locations/getIntelligenceConfig>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceConfig/projects.locations/updateIntelligenceConfig>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceFindings/projects.locations.intelligenceFindings.revisions/list>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceFindings/projects.locations.intelligenceFindings/get>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceFindings/projects.locations.intelligenceFindings/list>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/intelligenceFindings/projects.locations.intelligenceFindings/summarize>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/bulkRestore>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/compose>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/get>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/insert>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/list>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/move>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/restore>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/rewrite>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/objects/viewFullContext>
- <https://docs.cloud.google.com/storage/docs/json_api/v1/status-codes>
- <https://docs.cloud.google.com/storage/docs/lifecycle>
- <https://docs.cloud.google.com/storage/docs/locational-endpoints>
- <https://docs.cloud.google.com/storage/docs/managed-folders>
- <https://docs.cloud.google.com/storage/docs/metadata>
- <https://docs.cloud.google.com/storage/docs/monitoring>
- <https://docs.cloud.google.com/storage/docs/object-contexts>
- <https://docs.cloud.google.com/storage/docs/object-enrichments/configure-object-enrichments>
- <https://docs.cloud.google.com/storage/docs/object-enrichments/manage-object-enrichments>
- <https://docs.cloud.google.com/storage/docs/object-enrichments/models>
- <https://docs.cloud.google.com/storage/docs/object-holds>
- <https://docs.cloud.google.com/storage/docs/object-lock>
- <https://docs.cloud.google.com/storage/docs/object-versioning>
- <https://docs.cloud.google.com/storage/docs/objects>
- <https://docs.cloud.google.com/storage/docs/org-policy-constraints>
- <https://docs.cloud.google.com/storage/docs/performing-resumable-uploads>
- <https://docs.cloud.google.com/storage/docs/public-access-prevention>
- <https://docs.cloud.google.com/storage/docs/pubsub-notifications>
- <https://docs.cloud.google.com/storage/docs/rapid/rapid-bucket>
- <https://docs.cloud.google.com/storage/docs/rapid/rapid-cache>
- <https://docs.cloud.google.com/storage/docs/rapid/use-objects-in-zonal-buckets>
- <https://docs.cloud.google.com/storage/docs/reference/libraries>
- <https://docs.cloud.google.com/storage/docs/reference/mcp>
- <https://docs.cloud.google.com/storage/docs/reference/rpc/google.longrunning>
- <https://docs.cloud.google.com/storage/docs/reference/rpc/google.storage.control.v2>
- <https://docs.cloud.google.com/storage/docs/reference/rpc/google.storage.v2>
- <https://docs.cloud.google.com/storage/docs/reference/rpc/storage-control-operations>
- <https://docs.cloud.google.com/storage/docs/regional-endpoints>
- <https://docs.cloud.google.com/storage/docs/release-notes>
- <https://docs.cloud.google.com/storage/docs/request-endpoints>
- <https://docs.cloud.google.com/storage/docs/request-preconditions>
- <https://docs.cloud.google.com/storage/docs/requester-pays>
- <https://docs.cloud.google.com/storage/docs/resumable-uploads>
- <https://docs.cloud.google.com/storage/docs/samples/storage-s3-sdk-list-objects>
- <https://docs.cloud.google.com/storage/docs/soft-delete>
- <https://docs.cloud.google.com/storage/docs/storage-intelligence/findings/findings-reference-catalog>
- <https://docs.cloud.google.com/storage/docs/storagebatchoperations/reference/rest>
- <https://docs.cloud.google.com/storage/docs/storagebatchoperations/reference/rest/v1/projects.locations.jobs>
- <https://docs.cloud.google.com/storage/docs/tags-and-labels>
- <https://docs.cloud.google.com/storage/docs/uniform-bucket-level-access>
- <https://docs.cloud.google.com/storage/docs/use-object-contexts>
- <https://docs.cloud.google.com/storage/docs/use-tags-for-soft-delete>
- <https://docs.cloud.google.com/storage/docs/xml-api/get-bucket-metadata>
- <https://docs.cloud.google.com/storage/docs/xml-api/get-hmac-list>
- <https://docs.cloud.google.com/storage/docs/xml-api/get-object-encryption>
- <https://docs.cloud.google.com/storage/docs/xml-api/get-object-retention>
- <https://docs.cloud.google.com/storage/docs/xml-api/post-bucket>
- <https://docs.cloud.google.com/storage/docs/xml-api/post-hmac-create>
- <https://docs.cloud.google.com/storage/docs/xml-api/post-hmac-delete>
- <https://docs.cloud.google.com/storage/docs/xml-api/post-hmac-update>
- <https://docs.cloud.google.com/storage/docs/xml-api/post-object-complete>
- <https://docs.cloud.google.com/storage/docs/xml-api/post-object-forms>
- <https://docs.cloud.google.com/storage/docs/xml-api/post-object-multipart>
- <https://docs.cloud.google.com/storage/docs/xml-api/post-object-resumable>
- <https://docs.cloud.google.com/storage/docs/xml-api/put-bucket-create>
- <https://docs.cloud.google.com/storage/docs/xml-api/put-bucket-metadata>
- <https://docs.cloud.google.com/storage/docs/xml-api/put-object-compose>
- <https://docs.cloud.google.com/storage/docs/xml-api/put-object-copy>
- <https://docs.cloud.google.com/storage/docs/xml-api/put-object-multipart>
- <https://docs.cloud.google.com/storage/docs/xml-api/put-object-retention>
- <https://docs.cloud.google.com/storage/docs/xml-api/put-object-upload>
- <https://docs.cloud.google.com/storage/docs/xml-api/reference-methods>
- <https://docs.cloud.google.com/storage/docs/xml-api/reference-status>
- <https://docs.cloud.google.com/storage/quotas>
- <https://docs.cloud.google.com/vpc-service-controls/docs/supported-products>
- <https://docs.docker.com/build/building/best-practices/>
- <https://docs.github.com/en/code-security/dependabot/dependabot-alerts/about-dependabot-alerts>
- <https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference>
- <https://docs.github.com/en/code-security/supply-chain-security/understanding-your-software-supply-chain/dependency-graph-supported-package-ecosystems>
- <https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html>
- <https://firebase.google.com/docs/emulator-suite/connect_storage>
- <https://github.com/fsouza/fake-gcs-server/blob/main/README.md>
- <https://github.com/fsouza/fake-gcs-server/blob/main/fakestorage/server.go>
- <https://github.com/googleapis/google-api-python-client/blob/main/googleapiclient/discovery_cache/documents/storage.v1.json>
- <https://github.com/googleapis/google-cloud-rust>
- <https://github.com/googleapis/googleapis/blob/master/google/cloud/location/locations.proto>
- <https://github.com/googleapis/googleapis/blob/master/google/cloud/storagebatchoperations/v1/storage_batch_operations.proto>
- <https://github.com/googleapis/googleapis/blob/master/google/cloud/storagebatchoperations/v1/storagebatchoperations_v1.yaml>
- <https://github.com/googleapis/googleapis/blob/master/google/cloud/storageinsights/v1/storageinsights.proto>
- <https://github.com/googleapis/googleapis/blob/master/google/cloud/storageinsights/v1/storageinsights_v1.yaml>
- <https://github.com/googleapis/googleapis/blob/master/google/storage/control/v2/storage_control.proto>
- <https://github.com/googleapis/googleapis/blob/master/google/storage/v2/storage.proto>
- <https://github.com/googleapis/nodejs-storage/blob/main/src/storage.ts>
- <https://github.com/googleapis/python-storage/blob/main/google/cloud/storage/_helpers.py>
- <https://github.com/googleapis/storage-testbench>
- <https://guides.rubyonrails.org/active_storage_overview.html>
- <https://rust-lang.github.io/rustup/overrides.html>
- <https://tokio.rs/tokio/tutorial/channels>
- <https://www.sqlite.org/wal.html>
