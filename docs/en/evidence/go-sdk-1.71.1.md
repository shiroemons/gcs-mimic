# Go SDK evidence at cloud.google.com/go/storage v1.71.1

<!-- markdownlint-configure-file {"MD013": false} -->

Scope: the Go SDK evidence of the [feature ledger](../../compatibility/features.json). The Go suite moved to `cloud.google.com/go/storage` v1.71.1 on 2026-11-27, but each row's Go evidence still named the release that its earlier run used, mostly v1.70.0 and v1.69.0. These runs repeat the rows' Go tests on the current pins. Verified on 2026-11-29 on macOS (Apple Silicon) with the pinned Rust toolchain, at commit `0dc948565`, before the ledger was edited.

## Pins

| Input | Version |
| --- | --- |
| Go toolchain | 1.27.4 |
| `cloud.google.com/go/storage` | v1.71.1 |
| `google.golang.org/api` | v0.317.0 |
| `google.golang.org/grpc` | v1.85.0 |
| `google.golang.org/genproto` (legacy v1 Storage client) | v0.0.0-20261123191846-1e707ab9fbc2 |

Every Go test logged `official Storage SDK v1.71.1`.

## Commands and results

| Command | Result |
| --- | --- |
| `just check-sdk` | PASS: Go, Ruby, Node.js, Python, PHP, Java, .NET and Rust suites. The Go suite passed 96 top-level tests and skipped `TestV2RSASignedTransfers`, which needs `GCSM_SDK_SCHEME=https` |
| `GCSM_SDK_SCHEME=https bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh` | PASS: all 97 top-level tests, none skipped |
| `GCSM_SDK_SERVER_SCHEME=auto GCSM_SDK_SCHEME=http bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh` | PASS: 96 top-level tests; `TestV2RSASignedTransfers` skipped as above |
| `GCSM_SDK_SERVER_SCHEME=auto GCSM_SDK_SCHEME=https bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh` | PASS: all 97 top-level tests, none skipped |

The HTTPS run passed these top-level tests; the HTTP runs passed the same set except `TestV2RSASignedTransfers`:

```text
TestBucketCORS TestBucketIAMPermissive TestBucketLifecycle TestBucketLifecycleRules
TestBucketLocations TestBucketMetadataReplace TestBucketMetadataUpdate TestBucketNotifications
TestBucketRetentionPolicy TestBucketSettingsRoundTrip TestBucketUniformAccess
TestBuiltInSignerURLsPassUnderLenientHostPort TestCrossProtocolDerivedObjects
TestCrossProtocolObjects TestCrossProtocolObjectsStrict TestCrossProtocolObjectVersions
TestEmulatorEndpoint TestGRPCAppendable TestGRPCAppendableSingleWriter TestGRPCBidiRead
TestGRPCBidiReadManyRanges TestGRPCBidiReadStrict TestGRPCBidiReadWire TestGRPCBuckets
TestGRPCBucketsStrict TestGRPCCancelResumableWrite TestGRPCDeadlineAndCancellation
TestGRPCFoundationFailsFast TestGRPCFoundationStrictAuth TestGRPCFoundationWireStatus
TestGRPCObjectIO TestGRPCObjectIODeletePolicies TestGRPCObjectIOStrict TestGRPCObjectIOWire
TestGRPCTLS TestGRPCTLSStrict TestGRPCTLSUntrustedCA TestGRPCUpdateCopy TestGRPCUpdateCopyStrict
TestGRPCV1Legacy TestGRPCV1LegacySafety TestGRPCV1LegacyStrict
TestGRPCWriterKeepsAnEmptyContentType TestHMACKeysAndServiceAccount TestHTTPSCertificateTrust
TestJSONACL TestMigrationAppScenarioBrowser TestMigrationAppScenarioBucketList
TestMigrationAppScenarioCancellation TestMigrationAppScenarioGo
TestMigrationAppScenarioParallelBrowser TestObjectCompose TestObjectComposeStrictPermissions
TestObjectCopyHighLevelCopierUsesRewrite TestObjectCopyJSON TestObjectEventBasedHold
TestObjectList TestObjectMediaLifecycle TestObjectMetadataUpdate TestObjectMove
TestObjectMultipartWriter TestObjectRangeReader TestObjectResumableChecksumFailurePreservesObject
TestObjectResumableConditionsAtFinalization TestObjectResumableContextCancellationDoesNotPublish
TestObjectResumableMetagenerationAtFinalization TestObjectResumableRetriesLostChunkResponse
TestObjectResumableWriter TestObjectRewriteCopier TestObjectSoftDeleteRestore
TestObjectTemporaryHoldAndCustomTime TestObjectVersioning TestPartialResponseFields
TestPublicAccessPrevention TestPublicReadsAllAuthenticatedUsers TestPublicReadsGrantAndRevoke
TestReadETagValidators TestSDKObjectDefaults TestStrictAuthAdminLifecycle
TestStrictAuthBucketCORS TestStrictAuthBucketIAM TestStrictAuthBucketMetadataReplace
TestStrictAuthBucketMetadataUpdate TestStrictAuthBucketNotifications TestStrictAuthObjectCreator
TestStrictAuthObjectViewer TestStrictAuthRejectsMissingAndInvalidCredentials
TestStrictAuthResumableCreatorOverwriteRace TestStrictAuthResumableWriter
TestTrustedListenerServesTheEmulatorHostClient TestUnsupportedFailsFast TestV2RSASignedTransfers
TestV4RSASignedDownload TestV4RSAVirtualHostedURLs TestXMLReadsEncodedNames
TestXMLReadsPermissive TestXMLReadsStrict
```

## Ledger update

Each ledger row with Go evidence received new entries dated 2026-11-29 that name this record. The earlier entries stay as written, because each records the release its own run used. 149 rows received 158 entries:

| Entries | Command | Test IDs |
| --- | --- | --- |
| 126 | `just check-sdk` | The row's Go test IDs from entries recorded over HTTP that this run passed, subtests included |
| 19 | the `GCSM_SDK_SCHEME=https` run | The row's Go test IDs from entries recorded over HTTPS that this run passed; DESIGN-065's `go-https-sdk-suite` names this run as a whole |
| 1 | the two `GCSM_SDK_SERVER_SCHEME=auto` runs | DESIGN-102's `scripts/sdk-go.sh:server-auto:client-http` and `scripts/sdk-go.sh:server-auto:client-https` |
| 12 | `just check-sdk` | `TestGRPCV1Legacy`, `TestGRPCV1LegacySafety` and `TestGRPCV1LegacyStrict` for RPC-LEGACY-001 to RPC-LEGACY-012, with the legacy v1 client from `google.golang.org/genproto` |

Each refreshed row's `last_verified` is 2026-11-29. Every Go test ID of these rows ran and passed in the run its new entry names.

## Not repeated

- **SDK scorecard probes.** BEHAVIOR-BUCKET-004 (`object.storage_class_on_write`), BEHAVIOR-BUCKET-019 (`bucket.autoclass`), BEHAVIOR-OBJECT-034 (`object.retention`), BEHAVIOR-OBJECT-037 (`object.customer_supplied_key`), EXT-BEH-004 and DESIGN-041 (`sdk-scorecard signed.post_policy_v4 (Go)`) have Go evidence only from `sdk-scorecard/run.sh`, which these runs did not execute. They received no new entry.
- **Supplied certificates.** Earlier HTTPS entries for `TestV4RSAVirtualHostedURLs` ran with a certificate supplied through `GCS_MIMIC_TLS_CERT` and `GCS_MIMIC_TLS_KEY`. The HTTPS run here used the development certificate.
- **Other SDKs.** The Ruby, Node.js, Python, PHP, Java, .NET and Rust suites passed in `just check-sdk`, but their ledger entries were not changed.
