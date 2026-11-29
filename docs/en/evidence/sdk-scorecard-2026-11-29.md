# SDK scorecard evidence for gcs-mimic on 2026-11-29

<!-- markdownlint-configure-file {"MD013": false} -->

Scope: the [feature ledger](../../compatibility/features.json) evidence that comes from the [SDK scorecard](../../sdk-scorecard/README.md). Each row's scorecard evidence named the SDK release of its earlier run: Go v1.70.0, Ruby 1.62.1, Node.js 8.4.0, Python 3.17.1, PHP 2.6.1, Java 2.78.0 and C++ 3.13.0. This run repeats the scorecard probes against gcs-mimic on the current pins. It is not a comparison: no other emulator ran, and the raw results were not added to `sdk-scorecard/results/`.

Verified on 2026-11-29 (14:54 UTC) on macOS (Apple Silicon) with the pinned Rust toolchain. The run's metadata records `gcs-mimic 0.28.1 (857643567)` with no uncommitted change. That was a commit of the work branch whose source equals `main` at `08ec856bd`: the branch commits before it change only the ledger, the generated matrices and evidence records.

## Command and result

| Command | Result |
| --- | --- |
| `bash sdk-scorecard/run.sh --out "$TMPDIR/scorecard" gcs-mimic` | Exit 0 in 347 s. Every probe passed every case its SDK has a public API for: score 100 and core 100 |

Each probe ran against a freshly started gcs-mimic with the default permissive profile, through the shared Go standard-library TLS frontend and a temporary development CA. The `grpc` cases used gcs-mimic's plaintext gRPC listener.

## Pins and results

| SDK | Package version | Runtime | Cases | Passed | No public API (n/a) | Failed |
| --- | --- | --- | --- | --- | --- | --- |
| Go | `cloud.google.com/go/storage` v1.71.1 | Go 1.27.4 | 67 | 66 | `bucket.soft_delete_restore` | 0 |
| Ruby | `google-cloud-storage` 1.62.2 | Ruby 4.0.10 | 58 | 57 | `object.list_offsets` | 0 |
| Node.js | `@google-cloud/storage` 9.0.0 | Node.js 24.22.1 | 59 | 59 | – | 0 |
| PHP | `google/cloud-storage` 2.7.0 | PHP 8.5.13 in the pinned `composer` image | 60 | 60 | – | 0 |
| Python | `google-cloud-storage` 3.17.2 | Python 3.15.2 | 63 | 63 | – | 0 |
| Java | `com.google.cloud:google-cloud-storage` 2.79.0 | OpenJDK 27.0.1.1 | 80 | 79 | `bucket.soft_delete_restore` | 0 |
| .NET | `Google.Cloud.Storage.V1` 5.0.0 | .NET SDK 11.0.100 | 73 | 72 | `object.gzip_transcoding` | 0 |
| Rust | `google-cloud-storage` 1.22.0 | Rust 1.100.0 in the pinned image | 59 | 54 | `bucket.soft_delete_restore`, `bucket.notifications`, `project.hmac_keys`, `project.service_account`, `signed.v2_get` | 0 |
| C++ | `google-cloud-cpp` 3.14.2 | GCC 16.2.0 in the pinned image | 62 | 61 | `bucket.soft_delete_restore` | 0 |

## Ledger update

15 rows received 23 entries dated 2026-11-29 that name this record. An entry for a single case is `PASS` because that case passed; an entry for a whole probe (`scorecard-<sdk>`) is `PASS` because every case of that probe with a public API passed. The earlier entries stay as written, because each records the release its own run used. Each refreshed row's `last_verified` is 2026-11-29.

| Row | SDK | Scorecard case |
| --- | --- | --- |
| RPC-STORAGE-002 | Java | `grpc.bucket_create_get_delete` |
| RPC-STORAGE-016 | Java, Python | `grpc.multi_range_read` |
| BEHAVIOR-BUCKET-004 | Go, Ruby | `object.storage_class_on_write` |
| BEHAVIOR-BUCKET-019 | Go, Ruby | `bucket.autoclass` |
| BEHAVIOR-OBJECT-010 | PHP | `sdk.stream_wrapper` |
| BEHAVIOR-OBJECT-034 | Go, Ruby | `object.retention` |
| BEHAVIOR-OBJECT-037 | Go, Ruby | `object.customer_supplied_key` |
| BEHAVIOR-RAPID-002 | Java, Python | `grpc.appendable_object` |
| EXT-XML-023 | Python | `sdk.xml_multipart_upload` |
| EXT-BEH-004 | Go, Ruby | `signed.post_policy_v4` |
| DESIGN-041 | Go, Ruby | `signed.post_policy_v4` |
| DESIGN-085 | Node.js | the whole probe, `scorecard-node` |
| DESIGN-086 | Python | the whole probe, `scorecard-python` |
| AUDIT-004 | PHP | the whole probe, `scorecard-php` |
| AUDIT-003 | C++ | the whole probe, `scorecard-cpp` |

## Not repeated

- **Already current.** The ledger's .NET 5.0.0 and Rust 1.22.0 scorecard evidence already names the current pins.
- **Single-probe .NET runs.** BEHAVIOR-BUCKET-017 and JSON-BUCKETS-010 cite a `SCORECARD_RUN=bucket_soft_delete_restore` run of the .NET probe alone, which already names 5.0.0.
