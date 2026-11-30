# Upload path profile and finalization, 2026-11-30

This records where the 1.0.0 source spent its time on large uploads and gRPC
reads, what changed as a result, and the one short run that measured the
changes. It covers local-development scale on one host and is a record of
facts, not a benchmark or a gate. Read it before repeating an experiment it
rejects.

## Setup

| Item | Value |
| --- | --- |
| Host | Apple M4 Pro, 14 cores, 64 GiB, macOS 27.2.1, internal SSD (APFS) |
| Builds | `cargo build --release --locked --bin gcs-mimic` with Rust 1.100.0: `cef73649b` (the 1.0.0 source on main, built before the merge as `629b40b45` with the same tree), then this change as merged in `d8afc53c7`, with 64 KiB and with 256 KiB write batches |
| Server | `--backend disk --scheme http --log-level warn`, permissive authentication, default worker counts, a fresh data directory per run; the profile also served h2c gRPC |
| Clients | macOS's curl 8.7.1 and grpcurl 1.9.4 on the same host |
| Profile | `sample` against the server of the `cef73649b` build, one run per workload; its interval stretched to 1.4 to 2 ms, so the shares below are of the samples a thread spent running or inside a system call, not CPU seconds |

## Profile of the 1.0.0 source

| Workload | Elapsed / server CPU (s) | Largest shares of the non-idle samples |
| --- | --- | --- |
| 1 GiB JSON media upload, three in a row | 1.89 to 2.08 / 2.01 to 2.07 each | MD5 compression 69.9%, `write` 20.5%, `recvfrom` 4.2% |
| 1 GiB resumable upload, 64 PUTs of 16 MiB | 4.47 / 3.47 | MD5 compression 72.8%, `fcntl` 13.1%, `write` 7.2% |
| 1 GiB Storage v2 `ReadObject` over h2c | 5.97 / 0.97 | `writev` 74.7%, `recvfrom` 10.5%, `pread` 5.6%, CRC32C 5.1% |
| 1 GiB JSON `alt=media` download | 0.18 to 0.19 / 0.19 to 0.20 | `writev` 71.9%, `pread` 25.6% |

MD5 ran on the task that receives the body, as the
[hardening design](../slices/rust-hardening.md) decided; `write` ran on the
blocking pool. In the resumable run, the final PUT alone took 1.46 s of the
4.47 s: finalization read the 1 GiB staged file back and hashed it with MD5
and CRC32C again, although every chunk checkpoint had already saved the
running digests of the persisted bytes.

## Findings and decisions

| Question | Finding | Decision and reason to revisit |
| --- | --- | --- |
| Why is a resumable upload slower than a media upload of the same bytes? | The final request re-read the staged file and hashed every byte with MD5 a second time | Adopted: completion reads the file back for its length and CRC32C alone and stores the checkpointed MD5 and CRC32C only when both match the checkpoint. A mismatch fails the request as unavailable and keeps the session open, so the stored checksums still describe the published bytes. Sessions without a running digest are digested in full |
| Does resumable session creation need a full device flush? | On Apple platforms `sync_all` is `F_FULLFSYNC`; the draft only has to reach storage before the session row that names it | Adopted `sync_ordered` (`F_BARRIERFSYNC`), as for blobs and catalog directories since the [write path investigation](write-path-performance.md) |
| Do 256 KiB write batches help? | Elapsed times stayed within the run variation and server CPU fell by 0 to 8%, while the staging buffers of each upload grow from 128 KiB to 512 KiB | Not adopted under the measured-limit rule of the hardening design. Revisit when a profile shows `write` calls, rather than bytes, as the cost |
| Can a 1 GiB media upload get much faster? | MD5 takes about 70% of its CPU and runs serially, below 1 GiB/s on this host; md-5 0.11 has assembly only for loongarch64, and hashing inside the write job was rejected on 2026-11-29 | No change. A faster MD5 implementation is unmeasured |
| Why does a gRPC read use about five times the server CPU of an HTTP download? | h2 0.4.20 writes each DATA frame with its own vectored write and flushes after it, and a frame is at most the client's `SETTINGS_MAX_FRAME_SIZE`: 16 KiB for a grpc-go client such as grpcurl or the Go SDK (its default; not captured on the wire). That is about 65,000 writes per GiB, where an HTTP download sends about 1,000 frames of 1 MiB | No server-side change: larger messages do not change the frame size, and buffering below h2 does not remove its flush per frame. Revisit with frame coalescing in h2 itself |

## Measured run

One session alternated the builds: `cef73649b`, this change with 64 KiB
batches, the same with 256 KiB batches, then the same three in reverse. No
build ran during it; one-minute load averages fell from 9.4 to 6.7 as earlier
builds finished. Each cell averages two runs as elapsed seconds / server CPU
seconds.

| Workload | `cef73649b` | This change | With 256 KiB batches |
| --- | --- | --- | --- |
| 1 GiB resumable upload, 64 PUTs of 16 MiB | 3.864 / 3.48 | 2.611 / 2.23 | 2.679 / 2.05 |
| Its final PUT | 1.430 | 0.126 | 0.127 |
| 1 GiB resumable upload in one PUT | 3.159 / 3.38 | 1.802 / 2.06 | 1.782 / 2.00 |
| 100 resumable session starts, one at a time | 1.369 / 0.07 | 0.927 / 0.06 | 0.876 / 0.06 |
| 1 GiB JSON media upload | 1.645 / 2.00 | 1.597 / 2.00 | 1.589 / 1.88 |
| 1,000 uploads of 100 KiB, 8 at a time | 0.593 / 0.95 | 0.532 / 0.90 | 0.459 / 0.87 |
| Peak RSS over the run | 21.2 MiB | 20.6 MiB | 21.5 MiB |

Every request answered 2xx, or 308 for an intermediate chunk. In every run
the three 1 GiB objects had the same size, MD5 and CRC32C, so the stored
checksums from the checkpoint equal those of a full re-hash.

## Limits

- The run covers macOS only. Linux syncs with `fsync`, writes back every
  8 MiB of an upload and reads cached pages on the async workers, so the
  shares there may differ.
- The second run of the 1,000 uploads of 100 KiB with 256 KiB batches took
  0.361 s against 0.556 s for the first; the 100 KiB result does not separate
  the batch sizes.
- Strict authentication, TLS, the XML and Storage v2 resumable sessions, the
  memory backend and concurrent large uploads were not measured.
