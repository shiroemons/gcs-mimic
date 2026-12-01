# Comparison of gcs-mimic 1.0.0 with other emulators

<!-- markdownlint-configure-file {"MD013": false} -->

Measured on 2026-12-01 (UTC). These are the numbers behind the README's "By the numbers" table: observations from one host, not a gate and not a general ranking. This run repeats the compressed image size, the memory pass and the download and upload throughput of the [0.16.0 comparison](product-comparison-0.16.0.md), adds gcs-mimic 0.16.0 as a reference in the memory pass, and adds large uploads into containers with a memory limit. Raw values are in [product-comparison-1.0.0.tsv](product-comparison-1.0.0.tsv) for the image size and memory, and in [product-comparison-1.0.0-transfers.tsv](product-comparison-1.0.0-transfers.tsv) for the throughput and large uploads. Compare numbers within one run only: the host differed between runs.

## Inputs

| Input | Identity |
| --- | --- |
| gcs-mimic 1.0.0 | `ghcr.io/shiroemons/gcs-mimic@sha256:e9e867101b97d56adf8893a4bc6354b57a074e648d3cafaa20f0a3d40e06507e` |
| gcs-mimic 0.16.0, for reference | `ghcr.io/shiroemons/gcs-mimic@sha256:ff15b8064c1cef73c2f4578d3b84e6b219e17729c3227e6577879c52e8562bc4` |
| fake-gcs-server 1.56.1 | `fsouza/fake-gcs-server@sha256:797ce226d62f947c009dc40246b30cfb456b8473d8241407f9d6f2c04e4d69ef` |
| gcp-storage-emulator v2026.07.19 | `oittaa/gcp-storage-emulator@sha256:d5652358036510c4a7395ea9dc2487cf3515b583065b2ba4086a398e41768ba8` |
| floci-gcp 0.14.0 (native image, MIT) | `floci/floci-gcp@sha256:30ebee6fd89537e7be300a2d0111549c6c8a8bae5a3284ec95397db700d1f760` |
| Load client | [read-load-client.go.txt](read-load-client.go.txt), SHA-256 `9c36385be49534451fdf62c3d71bbc39dbc71e38efe5370ca0cbc0e79cabbf73`, built with Go 1.27.4 for linux/arm64 (binary SHA-256 `5308588f41c723aa61b5ff3c89d300265e627027ad31e6b1c949ae083ad9be78`) |
| Helper image | `alpine@sha256:49340b346798875b5592e5d420241f2f9cfba5f47e62ebb1446a1b34734e898f` (3.22), which ran the load client and read `/proc` |
| Large-upload client | curl 8.7.1 on the host, sending files of 512 MiB, 1 GiB and 4 GiB of random bytes from `/dev/urandom` |
| Host | macOS 27.2.1 on Apple M4 Pro; Docker Engine 27.5.1 in a Kiri VM with 14 vCPUs, 15.7 GiB, kernel `6.18-kiri`, linux/arm64 |

Containers of other projects kept running. The host's one-minute load average was 22.0 when the memory pass started and 9.6 when it ended. In the throughput pass it was 6.2 at the start, 23.0 and 30.9 when the second and third rounds started, and 22.0 at the end. The large-upload pass did not record it.

## Compressed image size

Sum of the layer sizes of the `linux/amd64` manifest, in MB of 10^6 bytes.

| gcs-mimic 1.0.0 | fake-gcs-server | gcp-storage-emulator | floci-gcp |
| ---: | ---: | ---: | ---: |
| 8.3 MB | 25.4 MB | 48.8 MB | 70.6 MB |

gcs-mimic 0.16.0 measures 8.4 MB the same way.

## Method

The memory, throughput and large-upload passes ran one after another, and every measurement started its servers fresh.

- Each server ran alone on plain HTTP with a named data volume: gcs-mimic with `GCS_MIMIC_SCHEME=http` (permissive), fake-gcs-server with `-scheme http -backend filesystem` and a matching `-public-host`, gcp-storage-emulator with its default `start` on disk, and floci-gcp with `FLOCI_GCP_STORAGE_MODE=hybrid`. gcs-mimic 0.16.0 ran in the memory pass only, with the same settings as 1.0.0.
- The memory pass had three rounds, and the order of the servers rotated between them. Each round started every server fresh, waited until a bucket listing answered, and sampled memory three times: 6 seconds later (idle), 6 seconds after seeding 1,000 objects of 100 KiB with single-request media uploads over 8 connections, and right after reading them with `?alt=media` for 10 seconds over 32 connections and HTTP/1.1 keep-alive. Tables give the median of the three rounds.
- The load client ran in one-shot containers on the same Docker network. A memory sample is `VmRSS` of PID 1, read from a container that shares the server's PID namespace, and the cgroup figure from `docker stats`. PID 1 was the server process in every container.
- After seeding in the memory pass, the data volume held 1,004 files for gcs-mimic, 1,001 for fake-gcs-server and gcp-storage-emulator, and 6 for floci-gcp. In a separate check of floci-gcp with the same settings, those files took 131 MB after the 6 seconds, most of it one `gcs-object-data.json`, so `hybrid` had written the objects to disk.
- Every read of the memory pass answered 200 with the full body, except on gcp-storage-emulator, where 1, 12 and 1 requests of its three rounds failed. Its samples are kept.
- The throughput pass started a fresh server for each object size: 1,000 objects of 1 KiB, 100 KiB or 1 MiB, or 100 objects of 10 MiB. The server was seeded with single-request media uploads over 8 connections, warmed for 2 seconds with 8 connections and measured with closed-loop GETs for 3 seconds per cell over HTTP/1.1 keep-alive. The client read every body and checked each response for status 200 and the expected length. There were three rounds with the server order rotated, and tables give the median. Every measured cell reported zero errors. gcp-storage-emulator was measured up to 32 connections, as in the earlier comparisons.
- Each large-upload case started a fresh container and volume with `--memory` and an equal `--memory-swap`, so the container had no swap. curl sent the file from the host through a published loopback port, either as one media request with a `Content-Length` or as a resumable session of 16 MiB chunks, the Go SDK's default chunk size. The case then recorded Docker's container state and `OOMKilled` flag and the server's peak RSS (`VmHWM` of PID 1). If the server still ran, the case downloaded the object with `?alt=media`, compared its MD5 with the input and read the peak RSS again. Each case ran once.

In the transfers TSV, an `upload` row gives the round, server, object size, object count and seeding time. A `read` row gives the round, server, object size, API (`media` is JSON and `public` is XML), connections, requests per second, the p50, p95, p99 and maximum latency in microseconds, and errors. A `limit` row gives the server, file size, upload method and memory limit in bytes, the resumable chunk that failed, the HTTP status (`000` when the connection broke), curl's exit code, the elapsed seconds, the container state and peak RSS in MiB after the upload, `md5-match` when the stored object matched, and the peak RSS after the download attempt.

## Memory

Process RSS in MiB, median of three rounds.

| State | gcs-mimic 1.0.0 | gcs-mimic 0.16.0 | fake-gcs-server | gcp-storage-emulator | floci-gcp |
| --- | ---: | ---: | ---: | ---: | ---: |
| Idle | 10.4 | 9.9 | 33.9 | 27.3 | 111.3 |
| After seeding 1,000 objects of 100 KiB | 27.7 | 19.1 | 38.8 | 32.0 | 287.7 |
| After reading them with 32 connections | 34.7 | 29.3 | 59.6 | 32.0 | 317.7 |

Cgroup memory from `docker stats` in MiB, median of three rounds.

| State | gcs-mimic 1.0.0 | gcs-mimic 0.16.0 | fake-gcs-server | gcp-storage-emulator | floci-gcp |
| --- | ---: | ---: | ---: | ---: | ---: |
| Idle | 5.4 | 9.0 | 32.1 | 15.4 | 21.6 |
| After seeding 1,000 objects of 100 KiB | 26.0 | 21.0 | 41.3 | 24.4 | 198.4 |
| After reading them with 32 connections | 32.8 | 30.9 | 58.2 | 24.5 | 227.9 |

The reads only bring each server to the state that is sampled; the throughput pass below measures reads separately. For context, their median rates were 115,482 requests per second on gcs-mimic 1.0.0, 102,162 on 0.16.0, 41,064 on fake-gcs-server, 6,357 on gcp-storage-emulator and 53,166 on floci-gcp.

## Downloads

Requests per second, median of three rounds. `JSON` is `?alt=media` and `XML` is the path-style `/{bucket}/{object}`. The last two columns divide by fake-gcs-server.

| Object | API | Connections | gcs-mimic 1.0.0 | fake-gcs-server | gcp-storage-emulator | floci-gcp | gcs-mimic / fake-gcs-server | floci-gcp / fake-gcs-server |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 KiB | JSON | 1 | 9,561 | 5,450 | 2,492 | 5,566 | 1.75 | 1.02 |
| 1 KiB | JSON | 8 | 48,693 | 26,556 | 7,859 | 26,548 | 1.83 | 1.00 |
| 1 KiB | JSON | 32 | 121,741 | 44,400 | 4,958 | 36,120 | 2.74 | 0.81 |
| 1 KiB | JSON | 128 | 148,708 | 59,723 | not measured | 39,598 | 2.49 | 0.66 |
| 1 KiB | XML | 1 | 12,268 | 6,481 | 2,639 | 4,475 | 1.89 | 0.69 |
| 1 KiB | XML | 8 | 42,390 | 24,060 | 6,884 | 26,118 | 1.76 | 1.09 |
| 1 KiB | XML | 32 | 119,744 | 33,480 | 5,575 | 23,310 | 3.58 | 0.70 |
| 1 KiB | XML | 128 | 146,541 | 33,599 | not measured | 22,917 | 4.36 | 0.68 |
| 100 KiB | JSON | 1 | 10,189 | 3,441 | 2,516 | 3,523 | 2.96 | 1.02 |
| 100 KiB | JSON | 8 | 40,169 | 14,614 | 5,914 | 9,956 | 2.75 | 0.68 |
| 100 KiB | JSON | 32 | 82,736 | 23,570 | 4,531 | 24,585 | 3.51 | 1.04 |
| 100 KiB | JSON | 128 | 92,526 | 22,623 | not measured | 23,409 | 4.09 | 1.03 |
| 100 KiB | XML | 1 | 9,972 | 3,180 | 2,755 | 4,750 | 3.14 | 1.49 |
| 100 KiB | XML | 8 | 41,240 | 17,116 | 6,134 | 18,295 | 2.41 | 1.07 |
| 100 KiB | XML | 32 | 84,041 | 19,828 | 5,420 | 13,048 | 4.24 | 0.66 |
| 100 KiB | XML | 128 | 102,297 | 19,764 | not measured | 22,188 | 5.18 | 1.12 |
| 1 MiB | JSON | 1 | 4,625 | 2,492 | 1,627 | 926 | 1.86 | 0.37 |
| 1 MiB | JSON | 8 | 15,680 | 9,499 | 2,716 | 4,588 | 1.65 | 0.48 |
| 1 MiB | JSON | 32 | 24,791 | 13,266 | 1,941 | 6,701 | 1.87 | 0.51 |
| 1 MiB | JSON | 128 | 21,016 | 9,310 | not measured | 5,853 | 2.26 | 0.63 |
| 1 MiB | XML | 1 | 4,436 | 2,758 | 1,889 | 2,397 | 1.61 | 0.87 |
| 1 MiB | XML | 8 | 19,047 | 10,894 | 2,655 | 8,501 | 1.75 | 0.78 |
| 1 MiB | XML | 32 | 24,522 | 15,348 | 1,066 | 8,579 | 1.60 | 0.56 |
| 1 MiB | XML | 128 | 17,617 | 13,644 | not measured | 5,329 | 1.29 | 0.39 |
| 10 MiB | JSON | 1 | 706 | 395 | 500 | 399 | 1.79 | 1.01 |
| 10 MiB | JSON | 8 | 2,106 | 1,514 | 605 | 1,089 | 1.39 | 0.72 |
| 10 MiB | JSON | 32 | 2,019 | 1,655 | 406 | 1,068 | 1.22 | 0.65 |
| 10 MiB | JSON | 128 | 1,148 | 1,606 | not measured | 622 | 0.71 | 0.39 |
| 10 MiB | XML | 1 | 689 | 469 | 443 | 313 | 1.47 | 0.67 |
| 10 MiB | XML | 8 | 2,793 | 2,014 | 533 | 1,341 | 1.39 | 0.67 |
| 10 MiB | XML | 32 | 2,409 | 1,790 | 278 | 1,740 | 1.35 | 0.97 |
| 10 MiB | XML | 128 | 1,464 | 730 | not measured | 625 | 2.01 | 0.86 |

gcs-mimic answered more requests than fake-gcs-server in 31 of the 32 cells. The exception is 10 MiB objects through JSON with 128 connections, at 0.71 times. It answered more than floci-gcp and gcp-storage-emulator in every measured cell.

## Uploads

Seconds to upload the whole set over 8 connections, median of three rounds. Lower is better. The last columns divide fake-gcs-server's time by the other product's.

| Objects | gcs-mimic 1.0.0 | fake-gcs-server | gcp-storage-emulator | floci-gcp | fake-gcs-server / gcs-mimic | fake-gcs-server / floci-gcp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 of 1 KiB | 0.826 | 1.750 | 2.031 | 0.104 | 2.12 | 16.83 |
| 1,000 of 100 KiB | 0.967 | 4.728 | 2.057 | 0.617 | 4.89 | 7.66 |
| 1,000 of 1 MiB | 2.248 | 4.933 | 4.418 | 4.934 | 2.19 | 1.00 |
| 100 of 10 MiB | 1.010 | 3.444 | 2.104 | 4.299 | 3.41 | 0.80 |

Faster uploads do not imply equal durability. floci-gcp's `hybrid` mode answers from memory and writes to disk in the background, so its uploads do not wait for the disk, while gcs-mimic makes an object durable before it answers.

## Large uploads under a memory limit

Each cell is one case on a fresh container. "Stored" means the upload answered 200, the container kept running and the downloaded object matched the input. "Killed" means Docker reported the container killed for memory (`OOMKilled`, exit code 137). For a resumable upload, "after 144 MiB" means the server had accepted 9 chunks of 16 MiB and failed during the next one.

| Memory limit | Upload | gcs-mimic 1.0.0 | fake-gcs-server | gcp-storage-emulator | floci-gcp |
| --- | --- | --- | --- | --- | --- |
| 512 MiB | 1 GiB, media | Stored | Killed | Killed | Refused with 413 |
| 512 MiB | 1 GiB, resumable | Stored | Killed after 144 MiB | Killed after 224 MiB | 500 after 192 MiB |
| 512 MiB | 4 GiB, media | Stored | Killed | Killed | Refused with 413 |
| 512 MiB | 4 GiB, resumable | Stored | Killed after 144 MiB | Killed after 224 MiB | Killed after 224 MiB |
| 512 MiB | 512 MiB, media | not run | not run | not run | Killed |
| 128 MiB | 4 GiB, media | Stored | not run | not run | not run |
| 128 MiB | 4 GiB, resumable | Stored | not run | not run | not run |
| 4 GiB | 1 GiB, media | not run | Stored | Stored | not run |

- gcs-mimic's peak RSS stayed between 13.4 and 19.5 MiB in every case, including 4 GiB into a 128 MiB container.
- With a 4 GiB limit, fake-gcs-server stored the 1 GiB object at a peak RSS of 2,083.5 MiB, about twice the object, and gcp-storage-emulator at 1,051.3 MiB, about the object's size.
- floci-gcp answers 413 as soon as a request declares a body over 536,870,912 bytes (512 MiB), found by bisecting the declared `Content-Length` on a fresh server without a memory limit. Another fresh server without a limit stored media uploads of 64 MiB to 512 MiB, 1,161 MiB in all, at a peak RSS of 1,863.6 MiB. After the 500 in the 1 GiB resumable case, floci-gcp kept running.

## Limits

- One host and one run of each pass. This is Docker in a Kiri VM on Apple silicon, not a native Linux host, with other projects' containers running.
- Each throughput cell is one 3-second sample per round, and each upload figure one seeding per round, taken while the load average ranged from 6.2 to 30.9.
- Each large-upload case ran once, and its elapsed time is not a result: gcs-mimic's 4 GiB resumable upload took 63.4 seconds under 512 MiB and 15.8 seconds under 128 MiB in the same pass. Only 16 MiB resumable chunks were tried, not other chunk sizes or the single streaming request that some SDKs send.
- In the memory pass gcs-mimic 1.0.0 held 8.6 MiB more than 0.16.0 after seeding and 5.4 MiB more after reading; the cause was not investigated. The 0.16.0 figures here are within 0.5 MiB of the [0.16.0 comparison](product-comparison-0.16.0.md#memory), so the host change does not explain the difference.
- The cgroup figures varied between rounds of the same server, for example from 13.9 to 32.6 MiB for an idle fake-gcs-server, so the README uses RSS.
- Plain HTTP and permissive authentication. TLS, strict authentication, listing, mixed reads and writes, range and conditional requests were not measured.
- floci-gcp emulates other Google Cloud services in the same process and image, which the Cloud Storage figures here do not show. It logged each request at `INFO`, and that default was left as it is.
