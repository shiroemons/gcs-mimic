# README comparison for gcs-mimic 1.0.2 and floci-gcp 0.16.0

Measured on 2026-12-19 UTC. Only these two emulators changed releases. The README retains the [December 1 measurements](product-comparison-1.0.0.md), [December 1 SDK results](../../../sdk-scorecard/results/2026-12-01/summary.md) and [workflow comparison](../feature-comparison.md) for fake-gcs-server v1.56.1 and gcp-storage-emulator v2026.07.19. The two runs used different SDK versions and host loads.

## Inputs

| Image | Index digest | Compressed linux/amd64 layers in bytes |
| --- | --- | ---: |
| `ghcr.io/shiroemons/gcs-mimic:1.0.2` | `sha256:be92de0faed7c8e8528ee479dd882e1cae4c0f101936b45239c1ddf06ddc615f` | 8,277,421 |
| `floci/floci-gcp:0.16.0` | `sha256:0c739d6decbd18119713e3945c313a1b5bb409ff8aa872a5c11162912e63a921` | 77,195,061 |
| `floci/floci-gcp:0.16.0-compat` (startup hook only) | `sha256:b346e49c9f2232c9b4f538422df36d53df680413cce23bb5d62d23e956052e3c` | Excluded |

The size is the sum of `layers[].size` from each registry's linux/amd64 manifest, divided by 1,000,000 for MB. The manifest digests were `sha256:70b0b0af7d216a55fae6744a45c006d73646963a1dd5e51a75f2a8ca583e2f2f` for gcs-mimic (also on Docker Hub) and `sha256:be6d5ced8254149a95fb51fefcb60cbeb5f924b84d1672f70f8f9b52b509fba9` for floci-gcp.

The servers ran on linux/arm64 in Docker Engine 27.5.1 in Kiri (14 vCPUs, 15.7 GiB, kernel `6.18-kiri`) on an Apple M4 Pro with macOS 27.2.1. Other containers and the SDK run shared the host. The resource checks used HTTP, default permissions and disk storage for gcs-mimic and `FLOCI_GCP_STORAGE_MODE=hybrid` for floci-gcp. Hybrid mode keeps objects in memory and writes them to disk in the background. No Docker socket was mounted.

## Memory

Each round started a fresh server with a named volume. After a successful bucket listing, the first sample followed six idle seconds. The [load client](read-load-client.go.txt) then uploaded 1,000 objects of 100 KiB each over eight connections. The second sample followed six more seconds. The last sample followed ten seconds of JSON media GETs over 32 HTTP/1.1 keep-alive connections. Every read returned 200 and the expected length. Round two reversed the server order.

The client ran on the same Docker network, built with Go 1.27.5 using `CGO_ENABLED=0 GOOS=linux GOARCH=arm64 go build -trimpath` (binary SHA-256 `36ef8134353f77463eb5205dc86c8945b904866f80bd18901f449be4d057fc1b`). The helper image for the client and PID namespace reads was `alpine@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e`.

The README gives the median of the three process RSS samples per state, converted from KiB to MiB. Each triple below is idle, after upload, then after reads. PID 1 was the server in both images. The separate Docker figures varied markedly between rounds.

| Round | Server | PID 1 `VmRSS` (KiB) | `docker stats` (MiB) | Reads | Errors |
| ---: | --- | --- | --- | ---: | ---: |
| 1 | gcs-mimic | 10388 / 30620 / 36876 | 3.797 / 27.56 / 33.22 | 1,295,730 | 0 |
| 1 | floci-gcp | 126148 / 330956 / 356192 | 225.2 / 425.6 / 449.1 | 568,475 | 0 |
| 2 | floci-gcp | 126060 / 330520 / 337604 | 22.6 / 223.1 / 228.6 | 601,613 | 0 |
| 2 | gcs-mimic | 10588 / 29280 / 33692 | 5.094 / 25.79 / 29.91 | 1,281,870 | 0 |
| 3 | gcs-mimic | 10748 / 28996 / 36348 | 4.133 / 26.17 / 33.14 | 1,175,482 | 0 |
| 3 | floci-gcp | 126180 / 306752 / 336032 | 22.79 / 199 / 226.7 | 554,466 | 0 |

## Large uploads

Each case used a fresh server, an empty host directory mounted as the data directory and equal Docker memory and memory-swap limits. This pass used bind mounts because the VM had too little free space for a 4 GiB named volume. The December 1 pass used named volumes. The host's curl 8.7.1 sent random bytes through a published loopback port as a single media request or in 16 MiB resumable chunks. Each case ran once. The size labels refer to the complete file.

For every 200, a full download matched the input MD5 (`e2abb4e4c23b14d545cc05b6ade95dd6` for 1 GiB, `9981aa80d95bbd39d5bfca64a6821280` for 4 GiB). The two peak columns show PID 1's cumulative `VmHWM` after upload and after the successful readback. At the 512 MiB limit, gcs-mimic peaked at 18,172 KiB (17.7 MiB rounded). The separate 128 MiB cases also succeeded.

| Product | Limit (MiB) | File (GiB) | Method | Outcome | Upload peak (KiB) | Readback peak (KiB) |
| --- | ---: | ---: | --- | --- | ---: | ---: |
| gcs-mimic | 512 | 1 | Media | 200, matched | 13332 | 15764 |
| gcs-mimic | 512 | 1 | Resumable | 200, matched | 16400 | 17856 |
| gcs-mimic | 512 | 4 | Media | 200, matched | 14364 | 16996 |
| gcs-mimic | 512 | 4 | Resumable | 200, matched | 16660 | 18172 |
| floci-gcp | 512 | 1 | Media | 413, download 404 | 127516 | — |
| floci-gcp | 512 | 1 | Resumable | 500 after 192 MiB, download 404 | 568844 | — |
| floci-gcp | 512 | 4 | Media | 413, download 404 | 127432 | — |
| floci-gcp | 512 | 4 | Resumable | OOM after 224 MiB, Docker `OOMKilled=true`, exit 137 | — | — |
| gcs-mimic | 128 | 4 | Media | 200, matched | 13504 | 16088 |
| gcs-mimic | 128 | 4 | Resumable | 200, matched | 17052 | 18408 |

## Feature comparison

These checks cover the workflows in the README. They supplement the [nine-SDK run](../../../sdk-scorecard/results/2026-12-19/summary.md), which uses separate, fresh servers. Requests targeted only local emulators.

| Workflow | Observations |
| --- | --- |
| Multiple buckets | Both listed two created buckets, returned 204 when deleting one and then listed only the other. |
| Live objects and copy | Both stored a 5 MiB random object, copied it with `copyTo` and served identical bytes from the copy. Deleting the copy returned 204 and reading it again returned 404. |
| Resumable upload and versions | Both passed the [Go probes](../../../sdk-scorecard/go/main.go) for a 3 MiB + 123 byte upload in 256 KiB chunks with size, CRC32C and byte checks, and for listing two versions and reading the original generation. |
| Rewrite | Both rewrote the 5 MiB source to NEARLINE with `maxBytesRewrittenPerCall=1048576`. Each returned four continuation tokens, then `done: true` on the fifth call. Both downloads matched the input. |
| Persistence and file layout | After a six-second wait, each server was removed and a new container started with its named volume. Both served the original bytes. gcs-mimic used SQLite and opaque blob names. floci-gcp used service files including `gcs-object-data.json` and `gcs-objects.json`. Neither stored a file at the bucket/object path. |
| Seed data | gcs-mimic served a file mounted under `/data` at startup and a second file added while running. With local administration enabled, POST `/_internal/reseed` returned 200 and reported two unchanged objects. On the floci-gcp compat image a script in `/etc/floci-gcp/init/ready.d/` created a bucket and uploaded the mounted file with curl. Its download matched. |
| Default JSON CORS | Without bucket rules, GET and OPTIONS on a media URL returned 200 and echoed the requesting origin in `Access-Control-Allow-Origin` on both products. This changes the floci-gcp cell from the [0.13.0 observation](floci-gcp-comparison.md). |
| Bucket-specific XML CORS | After setting one allowed origin for GET, both products returned the allow-origin header on XML GET and OPTIONS for that origin and omitted it for another. |
| V4 signed transfers | All nine SDKs passed `signed.v4_get` and `signed.v4_put` on both products. |
| V4 RSA and expiry | Both returned the source bytes for a valid GET signed with the built-in local test key. Replacing its signature with `00ff` produced 403 `SignatureDoesNotMatch` on gcs-mimic with `signed_urls=verify` and 200 with the original bytes on floci-gcp. A separately signed expired URL produced 400 `ExpiredToken` on both. |
| Private and public reads | The setup client used gcs-mimic's trusted listener in strict mode or a locally issued floci-gcp token in IAM enforce mode. Anonymous JSON and XML reads returned 401 on gcs-mimic and 403 on floci-gcp. After a bucket-level `roles/storage.objectViewer` grant to `allUsers`, both routes on both products returned 200 with the uploaded bytes. |
| Storage v2 gRPC | The Go client passed [8 of 8](../../../sdk-scorecard/results/2026-12-19/gcs-mimic.go.jsonl) on gcs-mimic and [5 of 8](../../../sdk-scorecard/results/2026-12-19/floci-gcp.go.jsonl) on floci-gcp. The latter returned `Unimplemented` for bidirectional reads and appendable objects, and `DataLoss` instead of `InvalidArgument` for a bad checksum. |
| Legacy Storage v1 | [TestGRPCV1Legacy](../../../sdk-tests/go/grpc_v1_test.go) passed against gcs-mimic. On floci-gcp, `google.storage.v1.Storage/ListBuckets` returned gRPC status 12, method not found. |
