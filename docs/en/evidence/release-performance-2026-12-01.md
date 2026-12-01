# Published release performance, 2026-12-01

This record runs the published macOS arm64 archives of 0.28.1 and 1.0.0 on the
workloads of the [2026-11-30 comparison](release-performance-2026-11-30.md).
That comparison built 1.0.0 from source with Rust 1.100.0, before the changes
to resumable finalization and new resumable sessions; this one runs the
released binary. It is one short measurement at local-development scale,
recorded as a fact; it is not a benchmark, a baseline or a gate.

## Setup

| Item | Value |
| --- | --- |
| Host | Apple M4 Pro, 14 cores, 64 GiB, macOS 27.2.1, internal SSD (APFS) with 72 GiB of 926 GiB free |
| Other load | Virtual machines used about 2.2 cores and a PostgreSQL container about 1.1 cores; browsers and other projects kept running. One-minute load averages at the start of each run were 12.5 to 36.6 |
| Binaries | `gcs-mimic-0.28.1-aarch64-apple-darwin.tar.gz` and `gcs-mimic-1.0.0-aarch64-apple-darwin.tar.gz` from GitHub Releases, each matching its release's `SHA256SUMS`. Their `BUILD-INFO.json` names source `fc4b3647b` and Rust 1.100.0 for 0.28.1, and source `42e0e0b97` and Rust 1.100.1 for 1.0.0 |
| Server | `--backend disk --scheme http --grpc-listen 127.0.0.1:<port> --grpc-scheme h2c --log-level warn`, permissive authentication, default worker counts, a fresh data directory per run |
| Clients | macOS's curl 8.7.1 and grpcurl 1.9.4 on the same host |
| Timing | Wall time around each workload; server CPU from `ps -o time=` before and after, at 0.01 s resolution; peak RSS from `/usr/bin/time -l` around the server process |

## Workloads

Each run starts the server, creates two buckets and runs the workloads of the
2026-11-30 record in its order: 1,000 4 KiB uploads, 1,000 metadata GETs
without and with `projection=full` and 1,000 4 KiB downloads, each 8 at a time
from one `curl --parallel` process; 20 sequential listings of the 1,000 objects
without and with `projection=full`; one 1 GiB JSON media upload and its
`alt=media` download; one `copyTo` of it in the same bucket; one 512 MiB upload
and a compose of that object twice; one 256 MiB `uploadType=multipart` upload;
one 1 GiB resumable upload in 64 sequential 16 MiB PUTs; one Storage v2
`ReadObject` of the 1 GiB object over h2c through grpcurl; and 1,000 deletions,
8 at a time. The scripts were written again for this run, so only the versions
measured here compare with each other.

Every request in every run answered 2xx, except the 308 that each intermediate
resumable chunk expects. Before the deletions a listing returned the 1,000
small objects, and after them the listing of the large bucket showed the
expected size for each of its six objects. Object contents were not hashed.

## Order

Two sessions alternated the versions to spread order effects:

1. From 05:26 to 05:32 UTC: 0.28.1, 1.0.0, 1.0.0, 0.28.1, 1.0.0, 0.28.1,
   0.28.1, 1.0.0, 0.28.1, 1.0.0, 1.0.0, 0.28.1.
2. From 05:34 to 05:38 UTC: 1.0.0, 0.28.1, 0.28.1, 1.0.0, 1.0.0, 0.28.1,
   0.28.1, 1.0.0.

Each version therefore has ten runs.

## Results

Each cell gives the median elapsed seconds of the ten runs, their range, and
the average server CPU seconds. The medians are shown because the host load
made single runs several times slower; see the limits.

| Workload | 0.28.1 | 1.0.0 |
| --- | --- | --- |
| 1 GiB copy | 2.524 (2.146–2.986) / 2.40 | 0.026 (0.016–0.076) / 0.01 |
| 1 GiB resumable upload | 4.726 (3.968–13.471) / 5.64 | 2.630 (2.176–5.276) / 2.70 |
| 256 MiB multipart upload | 1.040 (0.588–5.822) / 1.76 | 0.514 (0.418–2.768) / 0.70 |
| 1 GiB upload | 2.430 (1.861–8.266) / 3.70 | 1.862 (1.590–5.777) / 2.41 |
| 512 MiB upload | 1.185 (0.915–1.822) / 1.81 | 1.115 (0.840–4.011) / 1.34 |
| Compose of 2 × 512 MiB | 2.292 (1.892–3.088) / 2.37 | 2.096 (1.741–2.811) / 1.88 |
| 1 GiB gRPC read | 7.572 (6.420–10.501) / 2.34 | 7.514 (6.353–13.488) / 1.36 |
| 1 GiB download | 0.245 (0.204–0.477) / 0.26 | 0.284 (0.194–0.496) / 0.26 |
| 20 listings | 0.134 (0.116–0.232) / 0.13 | 0.101 (0.091–0.284) / 0.11 |
| 20 listings, `projection=full` | 0.331 (0.301–0.674) / 0.35 | 0.299 (0.264–0.637) / 0.31 |
| 4 KiB uploads | 1.147 (0.456–4.048) / 0.93 | 0.676 (0.417–1.018) / 0.76 |
| Metadata GETs | 0.060 (0.052–0.280) / 0.09 | 0.055 (0.048–0.182) / 0.08 |
| Metadata GETs, `projection=full` | 0.065 (0.053–0.912) / 0.13 | 0.057 (0.050–0.197) / 0.11 |
| 4 KiB downloads | 0.063 (0.055–0.393) / 0.13 | 0.061 (0.054–0.357) / 0.13 |
| Deletions | 0.916 (0.455–1.833) / 0.48 | 0.887 (0.418–1.315) / 0.47 |

Over a whole run, from start to shutdown, the server process used 22.5 CPU
seconds (user and system; 19.1 to 24.9) on 0.28.1 and 12.6 (11.0 to 14.6) on
1.0.0, 44% less; the averages were 21.7 and 12.8 in the first session and 23.8
and 12.4 in the second. Peak RSS was 48.7 to 53.5 MiB (average 50.6) on 0.28.1
and 49.2 to 54.2 MiB (average 52.3) on 1.0.0.

The released build includes the resumable finalization change that the
2026-11-30 record did not cover. Here a 1 GiB resumable upload used about half
the server CPU of 0.28.1 (2.70 against 5.64 seconds), where that record's
earlier build used about three quarters (3.81 against 5.05).

## Limits

- The host was busier than during the 2026-11-30 record, and the elapsed
  times of one version varied up to ninefold between runs (0.456 to 4.048 s
  for the 4 KiB uploads of 0.28.1). Runs whose elapsed time rose much more
  than their server CPU occurred on both versions: a 1 GiB upload took 7.61 s
  at 3.90 CPU seconds on 0.28.1 and 5.78 s at 3.48 on 1.0.0, against medians
  of 2.43 s and 1.86 s, and in two 1.0.0 runs of the first session the 512 MiB
  upload took 3.7 and 4.0 s at 1.8 and 1.7 CPU seconds. The second session did
  not repeat it (0.91 to 1.73 s). The cause was not investigated.
- The median of the 1 GiB download was higher on 1.0.0, at the same server
  CPU, and the ranges of the two versions overlap; these runs cannot separate
  the versions there.
- The metadata GETs and the 4 KiB downloads finish in about 60 ms, close to
  the CPU resolution, so they cannot show a small difference.
- grpcurl encodes the 1 GiB read as JSON, so the client sets the elapsed time
  of the gRPC read; only its server CPU compares the versions.
- The gRPC read ran one stream, so the larger per-stream memory of 256 KiB
  `ReadObject` messages is not visible in the peak RSS above.
- In each session the average peak RSS of 1.0.0 was above that of 0.28.1, by
  2.1 MiB in the first and 1.1 MiB in the second; the cause was not
  investigated.
- Strict authentication, TLS, HTTP/2 on the JSON API, the XML API, the memory
  backend, the Linux and Windows archives and the container images were not
  measured.
