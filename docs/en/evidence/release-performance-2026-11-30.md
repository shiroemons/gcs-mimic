# Release performance comparison, 2026-11-30

This record compares release builds of 0.28.0, 0.28.1 and the 1.0.0 source on
the same workloads. It is one short measurement at local-development scale,
recorded as a fact; it is not a benchmark, a baseline or a gate. The
[1.0.0 release notes](../releases/1.0.0.md) cite its 0.28.1 and 1.0.0 results.

## Setup

| Item | Value |
| --- | --- |
| Host | Apple M4 Pro, 14 cores, 64 GiB, macOS 27.2.1, internal SSD (APFS) |
| Other load | Other projects kept running; before the second session, virtual machines used about 4 cores and a Node.js process about 1 core. One-minute load averages stayed between 5 and 11 |
| Sources | `v0.28.0` (`e8a59dc26`), `v0.28.1` (`fc4b3647b`) and `cef73649b`, which reports `gcs-mimic 1.0.0` (built before the merge as `629b40b45`, with the same tree) |
| Build | `cargo build --release --locked --bin gcs-mimic` for each source with Rust 1.100.0, thin LTO and one codegen unit |
| Server | `--backend disk --scheme http --grpc-listen 127.0.0.1:<port> --grpc-scheme h2c --log-level warn`, permissive authentication, default worker counts, a fresh data directory per run |
| Clients | macOS's curl 8.7.1 and grpcurl 1.9.4 on the same host |
| Timing | Wall time around each workload; server CPU from `ps -o time=` before and after, at 0.01 s resolution; peak RSS from `/usr/bin/time -l` around the server process |

The 1.0.0 release commit adopts Rust 1.100.1 once its build image is
published; this run did not cover that build.

## Workloads

Each run starts the server, creates two buckets and runs these in order. The
workloads of 1,000 requests run from one `curl --parallel --parallel-max 8`
process with one transfer per object; the others send one request at a time.

| Workload | Requests |
| --- | --- |
| 4 KiB uploads | 1,000 JSON media uploads of distinct names, 8 at a time |
| Metadata GETs | 1,000 object GETs, 8 at a time, without and with `projection=full` |
| 4 KiB downloads | 1,000 `alt=media` GETs, 8 at a time |
| Listings | 20 sequential listings of the 1,000 objects with `maxResults=1000`, without and with `projection=full` |
| 1 GiB upload and download | One JSON media upload of a random 1 GiB file, then one `alt=media` download |
| 1 GiB copy | One `copyTo` of that object in the same bucket |
| 512 MiB upload and compose | One JSON media upload of 512 MiB, then a compose of that object twice |
| 256 MiB multipart upload | One `uploadType=multipart` request |
| 1 GiB resumable upload | One JSON resumable session written in 64 sequential 16 MiB PUTs |
| 1 GiB gRPC read | One Storage v2 `ReadObject` of the 1 GiB object over h2c through grpcurl |
| Deletions | 1,000 object DELETEs, 8 at a time |

Every request in every run answered 2xx, except the 308 that each
intermediate resumable chunk expects, and the listing after each run showed the
expected size for each large object. Object contents were not hashed.

## Order

Two sessions alternated the versions to spread order effects:

1. 0.28.1, 1.0.0, 1.0.0, 0.28.1.
2. 0.28.0, 0.28.1, 1.0.0, 1.0.0, 0.28.1, 0.28.0.

0.28.1 and 1.0.0 therefore have four runs each, and 0.28.0 two.

## Results

Averages, as elapsed seconds / server CPU seconds, with the range of the
elapsed time for 0.28.1 and 1.0.0.

| Workload | 0.28.0 | 0.28.1 | 1.0.0 |
| --- | --- | --- | --- |
| 1 GiB copy | 2.327 / 2.32 | 2.481 / 2.19 (2.363–2.627) | 0.016 / 0.00 (0.014–0.018) |
| 256 MiB multipart upload | 0.813 / 1.62 | 0.764 / 1.54 (0.677–0.883) | 0.524 / 0.57 (0.440–0.612) |
| 1 GiB upload | 2.118 / 3.47 | 1.974 / 3.02 (1.791–2.245) | 1.607 / 2.05 (1.547–1.637) |
| 512 MiB upload | 1.163 / 1.79 | 1.145 / 1.62 (1.055–1.307) | 0.918 / 1.04 (0.801–0.998) |
| Compose of 2 × 512 MiB | 2.276 / 2.31 | 2.317 / 2.18 (1.940–2.741) | 1.912 / 1.71 (1.703–2.168) |
| 1 GiB resumable upload | 5.120 / 5.30 | 5.046 / 5.05 (4.597–5.386) | 4.454 / 3.81 (3.936–4.833) |
| 1 GiB gRPC read | 7.124 / 2.21 | 6.874 / 2.04 (6.324–7.408) | 6.710 / 1.17 (5.988–7.784) |
| 1 GiB download | 0.230 / 0.23 | 0.205 / 0.21 (0.190–0.215) | 0.194 / 0.20 (0.175–0.211) |
| 20 listings | 0.356 / 0.13 | 0.281 / 0.12 (0.257–0.326) | 0.246 / 0.09 (0.240–0.257) |
| 20 listings, `projection=full` | 0.538 / 0.32 | 0.498 / 0.30 (0.467–0.572) | 0.444 / 0.26 (0.421–0.466) |
| 4 KiB uploads | 0.472 / 0.82 | 1.317 / 0.94 (0.590–2.449) | 0.560 / 0.72 (0.396–0.843) |
| Metadata GETs | 0.055 / 0.08 | 0.053 / 0.08 (0.050–0.057) | 0.055 / 0.08 (0.048–0.067) |
| Metadata GETs, `projection=full` | 0.061 / 0.10 | 0.054 / 0.10 (0.051–0.062) | 0.055 / 0.10 (0.051–0.064) |
| 4 KiB downloads | 0.069 / 0.13 | 0.056 / 0.11 (0.054–0.061) | 0.055 / 0.11 (0.054–0.055) |
| Deletions | 0.765 / 0.49 | 1.050 / 0.41 (0.353–1.714) | 1.162 / 0.36 (0.338–1.869) |

Over a whole run, from start to shutdown, the server process used 21.4 CPU
seconds (user and system) on 0.28.0, 19.9 on 0.28.1 and 12.3 on 1.0.0. Peak
RSS was 47.4 to 47.9 MiB (average 47.7) on 0.28.0, 47.5 to 48.9 MiB
(average 48.4) on 0.28.1 and 47.9 to 50.1 MiB (average 49.3) on 1.0.0.

## Limits

- The elapsed times of the 4 KiB uploads and the deletions varied up to
  fivefold between runs of the same version, so they do not compare versions.
  The server CPU of the 4 KiB uploads was higher on 0.28.1 than on 0.28.0 in
  both runs of the second session; the cause was not investigated.
- The metadata GETs and the 4 KiB downloads finish in about 50 ms, close to
  the CPU resolution, so they cannot show a small difference.
- grpcurl encodes the 1 GiB read as JSON, so the client sets the elapsed time
  of the gRPC read; only its server CPU compares the versions.
- The gRPC read ran one stream, so the larger per-stream memory of 256 KiB
  `ReadObject` messages is not visible in the peak RSS above.
- In each session the average peak RSS of 1.0.0 was above that of 0.28.1, by
  0.4 MiB in the first and 1.3 MiB in the second; the cause was not
  investigated.
- Strict authentication, TLS, HTTP/2 on the JSON API, the XML API and the
  memory backend were not measured.
