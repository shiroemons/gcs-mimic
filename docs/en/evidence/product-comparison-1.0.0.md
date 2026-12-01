# Comparison of gcs-mimic 1.0.0 with other emulators

<!-- markdownlint-configure-file {"MD013": false} -->

Measured on 2026-12-01 (UTC). These are the numbers behind the README's "By the numbers" table: observations from one host, not a gate and not a general ranking. Raw values are in [product-comparison-1.0.0.tsv](product-comparison-1.0.0.tsv). This run repeats the compressed image size and the memory pass of the [0.16.0 comparison](product-comparison-0.16.0.md) and adds gcs-mimic 0.16.0 as a reference; it did not repeat that comparison's download and upload throughput. Compare numbers within one run only: the host differed between runs.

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
| Host | macOS 27.2.1 on Apple M4 Pro; Docker Engine 27.5.1 in a Kiri VM with 14 vCPUs, 15.7 GiB, kernel `6.18-kiri`, linux/arm64 |

Containers of other projects kept running. The host's one-minute load average was 22.0 when the run started and 9.6 when it ended.

## Compressed image size

Sum of the layer sizes of the `linux/amd64` manifest, in MB of 10^6 bytes.

| gcs-mimic 1.0.0 | fake-gcs-server | gcp-storage-emulator | floci-gcp |
| ---: | ---: | ---: | ---: |
| 8.3 MB | 25.4 MB | 48.8 MB | 70.6 MB |

gcs-mimic 0.16.0 measures 8.4 MB the same way.

## Method

- Each server ran alone on plain HTTP with a named data volume: gcs-mimic with `GCS_MIMIC_SCHEME=http` (permissive), fake-gcs-server with `-scheme http -backend filesystem` and a matching `-public-host`, gcp-storage-emulator with its default `start` on disk, and floci-gcp with `FLOCI_GCP_STORAGE_MODE=hybrid`. gcs-mimic 0.16.0 ran with the same settings as 1.0.0.
- There were three rounds, and the order of the servers rotated between them. Each round started every server fresh, waited until a bucket listing answered, and sampled memory three times: 6 seconds later (idle), 6 seconds after seeding 1,000 objects of 100 KiB with single-request media uploads over 8 connections, and right after reading them with `?alt=media` for 10 seconds over 32 connections and HTTP/1.1 keep-alive. Tables give the median of the three rounds.
- The load client ran in one-shot containers on the same Docker network. A sample is `VmRSS` of PID 1, read from a container that shares the server's PID namespace, and the cgroup figure from `docker stats`. PID 1 was the server process in every container.
- After seeding, the data volume held 1,004 files for gcs-mimic, 1,001 for fake-gcs-server and gcp-storage-emulator, and 6 for floci-gcp. In a separate check of floci-gcp with the same settings, those files took 131 MB after the 6 seconds, most of it one `gcs-object-data.json`, so `hybrid` had written the objects to disk.
- Every read answered 200 with the full body, except on gcp-storage-emulator, where 1, 12 and 1 requests of its three rounds failed. Its samples are kept.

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

The reads only bring each server to the state that is sampled; they are not a throughput measurement. For context, their median rates were 115,482 requests per second on gcs-mimic 1.0.0, 102,162 on 0.16.0, 41,064 on fake-gcs-server, 6,357 on gcp-storage-emulator and 53,166 on floci-gcp.

## Limits

- One host and one run of three rounds. This is Docker in a Kiri VM on Apple silicon, not a native Linux host, with other projects' containers running.
- In this run gcs-mimic 1.0.0 held 8.6 MiB more than 0.16.0 after seeding and 5.4 MiB more after reading; the cause was not investigated. The 0.16.0 figures here are within 0.5 MiB of the [0.16.0 comparison](product-comparison-0.16.0.md#memory), so the host change does not explain the difference.
- The cgroup figures varied between rounds of the same server, for example from 13.9 to 32.6 MiB for an idle fake-gcs-server, so the README uses RSS.
- Plain HTTP, permissive authentication and one object size. Download and upload throughput, TLS, strict authentication, listing, mixed reads and writes, range and conditional requests were not measured.
- floci-gcp emulates other Google Cloud services in the same process and image, which the Cloud Storage figures here do not show. It logged each request at `INFO`, and that default was left as it is.
