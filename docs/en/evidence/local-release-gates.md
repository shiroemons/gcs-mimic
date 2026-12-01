# Local release gates on the integrated source

## Published 1.0.0 source

Recorded **2026-12-01** for tag `v1.0.0`, commit `42e0e0b97e002a5d324dd4ff56d76d1fdd678f59`, tree `4484e02d128000adffff5a674dca9f00d96c8252`. Every gate of the [1.0.0 gate](../release-policy.md#the-100-gate) ran on the tagged commit itself, with no uncommitted change; remote results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| SDK matrix | `bash sdk-scorecard/run.sh` exit 0: score 100 and core 100 in all nine SDKs | Recorded below |
| Data directory upgrades | The released-data fixtures of 0.8.0 through 0.28.1 open with the new build, in the `it_import_seed` binary of `just pre-push` | Recorded below |
| Local `just pre-push` | Exit 0; 4260 Rust tests passed with Rust 1.100.1, and the SDK suites and the container checks on both architectures passed in one invocation | Recorded below |
| Browser checks | The strict recipe, signed and CORS journeys passed in Chromium; the CORS journey failed one check against a default permissive server, explained below | Recorded below |
| Foundation checks | `success`, including the reference comparison and the container checks on both architectures | [Run 46572097791](https://github.com/shiroemons/gcs-mimic/actions/runs/46572097791) |
| Documentation checks | `success` | [Run 46572097797](https://github.com/shiroemons/gcs-mimic/actions/runs/46572097797) |
| Release binaries dry run | `success` on its first attempt; Foundation and all eight native build and test targets passed, and the publish job checked eight archives and their checksums and selected `--latest=true` | [Run 46572103096](https://github.com/shiroemons/gcs-mimic/actions/runs/46572103096) |
| Tag publication | `success` on its first attempt; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 46576724629](https://github.com/shiroemons/gcs-mimic/actions/runs/46576724629) |
| Go module tag | `go/v1.0.0` on `bc79d61aa2690d31c6ebd0590f6ddedc6bd86ff5`, which records the Release's `SHA256SUMS`; the Go module proxy resolves `v1.0.0` and `@latest` to it | Recorded below |

The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v1.0.0) is the latest Release and has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`, whose `source_commit` is the tagged commit. `ghcr.io/shiroemons/gcs-mimic:1.0.0`, `1.0`, `1` and `latest`, and `shiroemons/gcs-mimic:1.0.0`, `1.0`, `1` and `latest`, resolve to the same index digest `sha256:e9e867101b97d56adf8893a4bc6354b57a074e648d3cafaa20f0a3d40e06507e` for `linux/amd64` and `linux/arm64`; the container workflow checked anonymous pulls. This is the first publication of the `1` tag. The `aarch64-apple-darwin` archive matches its `SHA256SUMS` entry and its binary reports `gcs-mimic 1.0.0`.

Commit `bc79d61a` copies the Release's `SHA256SUMS` into `go/internal/mimicproc/SHA256SUMS`, and `go test ./...` in `go/` passes. With an empty user cache and no `gcs-mimic` on `PATH`, a test of the module through a local replacement downloaded the `aarch64-apple-darwin` archive, started it and created a bucket; the cached executable reports `gcs-mimic 1.0.0`. The annotated tag `go/v1.0.0` is on that commit. Commit `377c4a34` adds the data directory fixture of 1.0.0 from the published index, and the upgrade test opens it with the fixtures of the earlier releases.

## Local gates on the 1.0.0 source

Recorded **2026-12-01** on macOS 27.2.1 (Apple Silicon) with Rust 1.100.1 for commit `42e0e0b97e002a5d324dd4ff56d76d1fdd678f59` (package version 1.0.0), with no uncommitted change. The container stage and the browser containers ran on Kiri, a Docker-compatible runtime whose daemon reports Docker 27.5.1, with 14 CPUs and about 15.7 GiB.

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 13m02s`. Rust and shell checks took 6m13s: 4260 tests in the 15 binaries of the Rust test run, 0 failed, 1 ignored, including library tests `2882 passed`, `it_xml_auth` `335 passed` and `it_import_seed` `101 passed`; the production lint gate reported 0 new production violations and 0 ratcheted findings on the host and on `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl`. SDK suites passed in 30s: Go, Ruby, Node.js, PHP, Python, Java, .NET and Rust. Containers took 6m19s: seven `PASS` lines on each of `linux/amd64` and `linux/arm64` |
| `bash sdk-scorecard/run.sh --out "$TMPDIR/scorecard" gcs-mimic` | 0 | Ran 04:09:22Z to 04:18:13Z. The metadata records `gcs-mimic 1.0.0 (42e0e0b97)` with `source_dirty: false`. Score 100 and core 100: 571 cases passed and none failed; the 10 `n/a` cases are those of the [2026-11-29 run](sdk-scorecard-2026-11-29.md) |
| `GCSM_IMAGE=gcs-mimic:local bash scripts/strict-recipe-browser.sh` | 0 | 69 `PASS` lines and no `FAIL`, ending `PASS: strict local recipe browser check completed`, on a linux/arm64 image built from the commit, in Chromium 156.0.8078.79 on `node:24.23.0-trixie-slim` |
| `signed-browser.sh prepare` and `run`, strict initial and restart | 0 each | **51 + 10 = 61** checks; the server stopped on SIGINT with a `stopped` event and exit 0 between the phases, and the final bucket listing was empty |
| `cors-browser.sh https://gcs:44475 cors-browser-strict strict initial` and `restart` | 0 each | **38 + 7** checks |
| `cors-browser.sh https://gcs:44476 cors-browser-permissive permissive initial`, default server | 1 | 33 checks passed, then `FAIL: Error: clearing bucket CORS revokes browser XML access`; see below |
| The same against a server started with `--cors-fallback none`, initial and `restart` | 0 each | **36 + 7** checks |
| `cargo xtask dependencies check` at `2026-12-01T03:53:12Z` | 0 | 147 `CURRENT` lines and no updates, deferrals or check errors |
| `cargo xtask dependencies check --scope release` at `2026-12-01T03:54:06Z`, and again at `2026-12-01T04:34:12Z` before the tag | 0 each | 45 `CURRENT` lines |

The signed and CORS journeys ran the debug binary of the commit natively, with the browser in a `node:24.23.0-trixie-slim` container that installed Chromium through `scripts/install-chromium.sh` and trusted the development CA. The servers listened on 44475 to 44477 instead of the documented 54475 to 54477, because an outbound connection of another process held 54477 in macOS's ephemeral port range (49152 to 65535).

The CORS journey predates the permissive default `cors_fallback=allow-all`. Against a default permissive server it cleared the bucket's rules and expected the browser to block the XML read, while the server answered with `Access-Control-Allow-Origin: *`, as the [release policy](../release-policy.md#product-version-and-compatibility) documents for a bucket without rules. Every check before it passed. With `--cors-fallback none`, the configuration the journey was written for, both phases passed with their earlier counts. The owner approved publishing with this result and correcting the journey afterwards. Commit `e8d1f0c4` makes the journey expect the server's `cors_fallback`: the mode's default, or `CORS_BROWSER_FALLBACK` when the server overrides it. Against the 1.0.0 binary it passed **38 + 7** checks in strict mode, **36 + 7** against a default permissive server, where the read after clearing the rules succeeds, and **36 + 7** against a permissive server with `--cors-fallback none` and `CORS_BROWSER_FALLBACK=none`; an invalid `CORS_BROWSER_FALLBACK` exits 2.

## Published 0.26.0 source

Recorded **2026-11-18** for tag `v0.26.0`, commit `6bce889ef34c50438083953fec5f875e000f9ea0`, tree `8a39083ce2bb7d094916e3c48ed526151495c0c4`. The local gates ran on a working tree that held the changes of its parent `a74fa2637cd719f949c4aa0cc3be6a767d42b1aa` (tree `febf67440ca654caa296b6b25586537bfb489841`) and part of the release notes edit before either was committed; the tagged commit adds only the rest of that edit. The remote gates ran on the tagged commit itself, and their results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| Local `just pre-push` | Exit 0; 3950 Rust tests passed with Rust 1.100.0, and the SDK suites and the container checks on both architectures passed in one invocation | Recorded below |
| Foundation checks | `success`, including the reference comparison, the differential replay and the container checks on both architectures | [Run 44212964562](https://github.com/shiroemons/gcs-mimic/actions/runs/44212964562) |
| Documentation checks | `success` | [Run 44212964590](https://github.com/shiroemons/gcs-mimic/actions/runs/44212964590) |
| Release binaries dry run | `success` on its first attempt; all eight native build and test targets passed, and the publish job checked eight archives and their checksums and selected `--latest=true` | [Run 44212965653](https://github.com/shiroemons/gcs-mimic/actions/runs/44212965653) |
| Tag publication | `success` on its first attempt; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 44217956583](https://github.com/shiroemons/gcs-mimic/actions/runs/44217956583) |
| Go module tag | `go/v0.26.0` on `e522fa6e54f64d0ceb660c1c5dbf00336fc4f3dc`, which records the Release's `SHA256SUMS`; the Go module proxy resolves `v0.26.0` and `@latest` to it | Recorded below |

The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.26.0) is the latest Release and has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`, whose `source_commit` is the tagged commit. `ghcr.io/shiroemons/gcs-mimic:0.26.0`, `0.26` and `latest`, and `shiroemons/gcs-mimic:0.26.0`, `0.26` and `latest`, resolve to the same index digest `sha256:a4f77830eb9972bb22c2e4b3fc6cabdc2816abfe3d7f8304f702329ea57ada87` for `linux/amd64` and `linux/arm64`; the container workflow checked anonymous pulls. The `aarch64-apple-darwin` archive matches its `SHA256SUMS` entry and its binary reports `gcs-mimic 0.26.0`.

Commit `e522fa6e` copies the Release's `SHA256SUMS` into `go/internal/mimicproc/SHA256SUMS`, and `go test ./...` in `go/` passes. With an empty user cache and no `gcs-mimic` on `PATH`, a test of the module through a local replacement downloaded the `aarch64-apple-darwin` archive, started it and created a bucket; the cached executable reports `gcs-mimic 0.26.0`. The annotated tag `go/v0.26.0` is on that commit, and `go list -m github.com/shiroemons/gcs-mimic/go@latest` reports `v0.26.0`.

### The first v0.26.0 tag

The tag was first created on `7223ae6a455382f8a7254be7bdb0ba08eb881b8b` (tree `287c46bef35a289c2f3cbcc18b96f0afd31be61b`). Its dry run, [run 44137501080](https://github.com/shiroemons/gcs-mimic/actions/runs/44137501080), passed on the second attempt: on the first, GitHub cancelled both `aarch64-apple-darwin` jobs with `The job was not acquired by Runner of type hosted even after multiple attempts`, and rerunning the failed jobs passed. Between that dry run and the tag push, `bytes` 1.12.2 and the `rust:1.100.0-slim-trixie` index rebuilt for linux/riscv64 were published, so the tag run, [run 44205624427](https://github.com/shiroemons/gcs-mimic/actions/runs/44205624427), stopped in `validate` at the release-scoped freshness check. It created no Release, no container tag and no Go module tag, and a tag on that commit could never pass the check again.

After both inputs were adopted ([refresh](dependency-refresh.md#refresh-2026-11-18-before-0260)) and the new commit's dry run passed, the owner approved deleting the unpublished tag and creating it again on `6bce889e`. This is a one-time exception to the rule that release tags never move ([release identity](../release-policy.md#release-identity-and-publication)); nothing had been published under the first tag.

## Local gates on the 0.26.0 source

Recorded **2026-11-18** on macOS (Apple Silicon) with Rust 1.100.0 for the working tree described above (package version 0.26.0). The container stage ran on Docker Desktop, whose daemon reports Docker 29.9.3, with 14 CPUs and about 15.6 GiB.

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 21m39s`. Rust and shell checks took 12m11s: 3950 tests in the 16 binaries of the Rust test run, 0 failed, 1 ignored, including library tests `2442 passed` and `it_xml_auth` `327 passed`. SDK suites passed in 35s: Go, Ruby, Node.js, PHP, Python, Java, .NET and Rust. Containers took 8m53s: seven `PASS` lines on each of `linux/amd64` and `linux/arm64` |
| `scripts/check-cross.sh` | 0 | `0 new production Clippy violations; 0 ratcheted findings` for `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl` |
| `cargo xtask dependencies check --scope release` | 0 | 42 `CURRENT` lines and no `UPDATE_AVAILABLE` |
| `cargo xtask dependencies check` | 1 | 135 `CURRENT` lines; `UPDATE_AVAILABLE` only for the development-only google.golang.org/api v0.316.0, `bytes` 1.12.2 in the Rust SDK suite and scorecard, Java `google-cloud-storage` 2.79.0 and PHP `google/cloud-storage` 2.7.0 |

The dependency checks ran on 2026-11-18 at `00:36:06Z` and `00:36:22Z`, and the release-scoped check exited 0 with 42 `CURRENT` lines again before the push and before the tag was created again. The four development-only updates are left for a refresh after the release. A complete `just pre-push` and `scripts/check-cross.sh` had also passed on the source of `7223ae6a`, before the dependency update.

## Published 0.25.0 source

Recorded **2026-11-16** for tag `v0.25.0`, commit `711bad7edfb4807afb1b191b3841fba7b3f2bc32`, tree `3ea1fb1ba5b47493b1a56d084c28eed014bda449`. The local gates ran on its parent `b48b6acad5f320cdd0b8d7d3c582c6c71a2e24e4` (tree `410b2633ece37571af815286cf3b74831c2efbae`); the tagged commit only adds the verification section to the release notes. The remote gates ran on the tagged commit itself, and their results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| Local `just pre-push` | Exit 0; 3842 Rust tests passed with Rust 1.100.0, and the SDK suites and the container checks on both architectures passed in one invocation | Recorded below |
| Foundation checks | `success`, including the reference comparison and the container checks on both architectures | [Run 43833380466](https://github.com/shiroemons/gcs-mimic/actions/runs/43833380466) |
| Documentation checks | `success` | [Run 43833380677](https://github.com/shiroemons/gcs-mimic/actions/runs/43833380677) |
| Release binaries dry run | `success`; all eight native build and test targets passed, and the publish job checked eight archives and their checksums and selected `--latest=true` | [Run 43833675711](https://github.com/shiroemons/gcs-mimic/actions/runs/43833675711) |
| Tag publication | `success` on its second attempt; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43833409518](https://github.com/shiroemons/gcs-mimic/actions/runs/43833409518) |

The tag was pushed before the dry run, so the first attempt of the tag workflow stopped in `validate` with `No successful dry run of 711bad7edfb4807afb1b191b3841fba7b3f2bc32 holds its 8 archives` and published nothing. After the dry run succeeded on the same commit, the failed jobs were rerun, as the [release procedure](../binary-distribution.md) prescribes. The second attempt reused the dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun, and its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.25.0) is the latest Release and has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`. `ghcr.io/shiroemons/gcs-mimic:0.25.0`, `0.25` and `latest`, and `shiroemons/gcs-mimic:0.25.0`, `0.25` and `latest`, resolve to the same index digest `sha256:552a118fa4440b15dff8599f9d36ec94fbd17afffb74f3dcbbf0ce03b4823c64` for `linux/amd64` and `linux/arm64`; the container workflow checked anonymous pulls. The `aarch64-apple-darwin` archive matches its `SHA256SUMS` entry and its binary reports `gcs-mimic 0.25.0`.

## Local gates on the 0.25.0 source

Recorded **2026-11-16** on macOS (Apple Silicon) with Rust 1.100.0 for commit `b48b6acad5f320cdd0b8d7d3c582c6c71a2e24e4` (package version 0.25.0), with no uncommitted change. The container stage ran on Kiri, a Docker-compatible runtime whose daemon reports Docker 27.5.1, with 14 CPUs and about 15.7 GiB.

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 21m52s`. Rust and shell checks took 12m02s: 3842 tests in 20 test binaries, 0 failed, 1 ignored, including library tests `2390 passed` and `it_xml_auth` `320 passed`. SDK suites passed in 1m10s: Go, Ruby, Node.js, PHP, Python, Java, .NET and Rust. Containers took 8m40s: seven `PASS` lines on each of `linux/amd64` and `linux/arm64` |
| `scripts/check-cross.sh` | 0 | `0 new production Clippy violations; 0 ratcheted findings` for `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl` |
| `cargo xtask dependencies check --scope release` | 0 | 42 `CURRENT` lines and no `UPDATE_AVAILABLE` |
| `cargo xtask dependencies check` | 0 | 144 `CURRENT` lines and no `UPDATE_AVAILABLE` |

The dependency checks ran on 2026-11-16 at `08:13:50Z` and `08:15:14Z` on the dependency refresh, committed afterwards as `880d2543`; the later commits change no dependency input but the package version in Cargo.lock. Unlike for 0.24.0, both architectures' container checks passed in the same `just pre-push` invocation.

## Published 0.24.0 source

Recorded **2026-11-16** for tag `v0.24.0`, commit `21fe40d7bfb8a22998b5c48a745f366cc18479e3`, tree `3d54494a43d3ade333931d2f04a5e8edc44f36a0`. Every gate below ran on the tagged commit itself. Remote results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| Local `just pre-push` | Exit 1 in the container stage only; 3811 Rust tests passed with Rust 1.100.0, the SDK suites and the linux/amd64 container checks passed, and linux/arm64 passed all seven checks in a separate run on the same commit | Recorded below |
| Foundation checks | `success`, including the reference comparison and the container checks on both architectures | [Run 43798436865](https://github.com/shiroemons/gcs-mimic/actions/runs/43798436865) |
| Documentation checks | `success` | [Run 43798436747](https://github.com/shiroemons/gcs-mimic/actions/runs/43798436747) |
| Release binaries dry run | `success`; all eight native build and test targets passed, and the publish job checked eight archives and their checksums and selected `--latest=true` | [Run 43798444309](https://github.com/shiroemons/gcs-mimic/actions/runs/43798444309) |
| Tag publication | `success`; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43801466522](https://github.com/shiroemons/gcs-mimic/actions/runs/43801466522) |

The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.24.0) is the latest Release and has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`. `ghcr.io/shiroemons/gcs-mimic:0.24.0`, `0.24` and `latest`, and `shiroemons/gcs-mimic:0.24.0`, `0.24` and `latest`, resolve anonymously to the same index digest `sha256:41454bf824003e2a00dede976e40bbe11b7e629cc6dd2c53e0388f1b8bd49867` for `linux/amd64` and `linux/arm64`. The `aarch64-apple-darwin` archive matches its `SHA256SUMS` entry and its binary reports `gcs-mimic 0.24.0`.

## Local gates on the 0.24.0 source

Recorded **2026-11-16** on macOS (Apple Silicon) with Rust 1.100.0 for commit `21fe40d7bfb8a22998b5c48a745f366cc18479e3` (package version 0.24.0). The container stage ran on Kiri, a Docker-compatible runtime whose daemon reports Docker 27.5.1, with 6 CPUs and 16 GiB.

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 1 | Rust and shell checks took 11m36s: 3811 tests in 16 binaries, 0 failed, 1 ignored, including library tests `2374 passed` and `it_process` `114 passed`. SDK suites passed in 33s: Go, Ruby, Node.js, PHP, Python, Java, .NET and Rust. Containers: seven `PASS` lines on `linux/amd64`; `linux/arm64` stopped after six at `No such image: curlimages/curl:8.23.0@sha256:3fb7e13e… for linux/arm64` |
| `just check-container linux/arm64` | 0 | Seven `PASS` lines in 1m38s |
| `scripts/check-cross.sh` | 0 | `0 new production Clippy violations; 0 ratcheted findings` for `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl` |
| `cargo xtask dependencies check --scope release` | 0 | 42 `CURRENT` lines and no `UPDATE_AVAILABLE` |
| `cargo xtask dependencies check` | 0 | 143 `CURRENT` lines and no `UPDATE_AVAILABLE` |

Kiri keeps one platform of an image reference: pulling the `linux/amd64` variant of a multi-platform digest removes the `linux/arm64` one. `just check-containers` runs both architectures at once, so the amd64 checks replaced the arm64 peer image before the arm64 full application example started; run alone, the arm64 checks passed. Both architectures also passed on Docker in Foundation checks.

The dependency checks ran on 2026-11-16 at `02:00:14Z` and `02:01:08Z` on the source after the dependency refresh; the later commits change no dependency input but the package version in Cargo.lock. `just pre-push` and `scripts/check-cross.sh` ran on the release source before the tag was pushed.

Two earlier `just pre-push` runs for this release failed on parent commit `d6ee48f1dc3e2254df3f24fb33235e7081a54527`. In the first, `it_protocol::object_multipart_http::obj_multipart_http_deadline_cancels_admitted_bodies_and_releases_all_slots` received 503 `upload catalog wait timed out` for its last upload, which runs under a 1.2 s object request deadline; it passed five runs alone and in every later run. In the second, both architectures stopped at the strict local recipe check, because Kiri's `docker inspect` reported `HostConfig.PortBindings` as null; [kiri#273](https://github.com/libracoder/kiri/pull/273) fixes that upstream after Kiri 0.2.1. The release commit's checks read the bound ports from `NetworkSettings.Ports` instead.

No local gate run is recorded for 0.23.0.

## Published 0.22.0 source

Recorded **2026-11-15** for tag `v0.22.0`, commit `9cfc73a6ee3bf3efb75039dcf03c389b87abcab6`, tree `ce9cc724bde8c6e28474450f63cc839b833d512a`. Every gate below ran on the tagged commit itself. Remote results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| Complete local `just pre-push` | Exit 0; 15m15s; 3695 Rust tests passed with Rust 1.100.0 | Recorded below |
| Foundation checks | `success`, including the reference comparison | [Run 43672608458](https://github.com/shiroemons/gcs-mimic/actions/runs/43672608458) |
| Documentation checks | `success` | [Run 43672608444](https://github.com/shiroemons/gcs-mimic/actions/runs/43672608444) |
| Release binaries dry run | `success`; all eight native build and test targets passed, and the publish job checked eight archives and their checksums and selected `--latest=true` | [Run 43672646650](https://github.com/shiroemons/gcs-mimic/actions/runs/43672646650) |
| Tag publication | `success`; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43675266902](https://github.com/shiroemons/gcs-mimic/actions/runs/43675266902) |

The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.22.0) is the latest Release and has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`. `ghcr.io/shiroemons/gcs-mimic:0.22.0`, `0.22` and `latest`, and `shiroemons/gcs-mimic:0.22.0`, `0.22` and `latest`, resolve anonymously to the same index digest `sha256:8a166cdcee7b040c924e4061501c0aeb500b37d85d6ef1ed3858e7aea1449c50` for `linux/amd64` and `linux/arm64`. The `aarch64-apple-darwin` archive matches its `SHA256SUMS` entry and its binary reports `gcs-mimic 0.22.0`.

## Local gates on the 0.22.0 source

Recorded **2026-11-15** on macOS (Apple Silicon) with Rust 1.100.0 for commit `9cfc73a6ee3bf3efb75039dcf03c389b87abcab6` (package version 0.22.0).

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 15m15s`. Rust: 3695 tests in 16 binaries, 0 failed, 1 ignored, including library tests `2300 passed` and `it_process` `110 passed`. SDK suites passed: Go, Ruby, Node.js (two lanes), PHP, Python, Java, .NET and Rust. Containers: seven `PASS` lines on each of `linux/amd64` and `linux/arm64` |
| `scripts/check-cross.sh` | 0 | `0 new production Clippy violations; 0 ratcheted findings` for `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl` |
| `cargo xtask dependencies check --scope release` | 0 | 41 `CURRENT` lines and no `UPDATE_AVAILABLE` |
| `cargo xtask dependencies check` | 0 | 132 `CURRENT` lines and no `UPDATE_AVAILABLE` |

`just pre-push`, `scripts/check-cross.sh` and the full dependency check ran on the release source before the tag was pushed; the release-scoped check ran after publication on the same dependency inputs.

## Published 0.21.0 source

Recorded **2026-11-13** for tag `v0.21.0`, commit `5beab6e4f018036ba79133370e55579b788a8b67`, tree `e28d12c1bf165fcc3e5a47031cb829b3bb321169`. Every gate below ran on the tagged commit itself. Remote results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| Complete local `just pre-push` | Exit 0; 22m17s; 3454 Rust tests passed with Rust 1.100.0 | Recorded below |
| Foundation checks | `success`, including the reference comparison | [Run 43420081278](https://github.com/shiroemons/gcs-mimic/actions/runs/43420081278) |
| Documentation checks | `success` on `94634290`; the tagged commit changed only a Go test and a script, which do not start this workflow | [Run 43411638161](https://github.com/shiroemons/gcs-mimic/actions/runs/43411638161) |
| Release binaries dry run | `success`; all eight native build and test targets passed | [Run 43420086252](https://github.com/shiroemons/gcs-mimic/actions/runs/43420086252) |
| Tag publication | `success`; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43424457339](https://github.com/shiroemons/gcs-mimic/actions/runs/43424457339) |

The tag was first pushed on commit `94634290` without a dry run. Its tag run [43411662826](https://github.com/shiroemons/gcs-mimic/actions/runs/43411662826) stopped in `validate` because `scripts/find-release-dry-run.sh` found no dry run of that commit, so nothing was published. The dry run then started on that commit ([43412411856](https://github.com/shiroemons/gcs-mimic/actions/runs/43412411856)) failed in `foundation / sdk-go` and `foundation / reference-comparison`, as did Foundation checks [43411638170](https://github.com/shiroemons/gcs-mimic/actions/runs/43411638170). Both jobs still expected 412 from a bucket PUT whose `ifMetagenerationNotMatch` names the current metageneration, which the release changed to Cloud Storage's 304. Commit `5beab6e4` updated those two expectations. The unpublished tag was deleted and pushed again on `5beab6e4` only after its dry run succeeded.

The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.21.0) has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`. `ghcr.io/shiroemons/gcs-mimic:0.21.0` and `shiroemons/gcs-mimic:0.21.0` resolve to the same index digest `sha256:51a3d72dc687ee7d4d69de885fd178a475f98c67b24fa12ffeb56435a0f44878` for `linux/amd64` and `linux/arm64`.

## Local gates on the 0.21.0 source

Recorded **2026-11-13** on macOS (Apple Silicon) with Rust 1.100.0 for commit `5beab6e4f018036ba79133370e55579b788a8b67` (package version 0.21.0).

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 22m17s`. Rust: 3454 tests in 16 binaries, 0 failed, 1 ignored, including library tests `2092 passed` and `it_process` `109 passed`. SDK suites passed: Go, Ruby, Node.js (`@google-cloud/storage` 9.0.0 and 8.4.0), PHP, Python, Java, .NET and Rust. Containers: seven `PASS` lines on each of `linux/amd64` and `linux/arm64` |
| `cargo xtask dependencies check --scope release` | 0 | 41 `CURRENT` lines and no `UPDATE_AVAILABLE` |
| `cargo xtask dependencies check` | 0 | 132 `CURRENT` lines and no `UPDATE_AVAILABLE` |

`just pre-push` ran once as a complete invocation from a clean detached worktree of that commit after the tag was published.

## Published 0.20.1 source

Recorded **2026-11-13** for tag `v0.20.1`, commit `7a32ed92aabb7619f7b8211a8196dd38553d8cc0`, tree `0117e765a77700cbfd09c93a1262635674ff4704`. Every gate below ran on the tagged commit itself. Remote results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| Complete local `just pre-push` | Exit 0; 25m59s; 3423 Rust tests passed with Rust 1.100.0 | Recorded below |
| Foundation checks | `success`, including the reference comparison | [Run 43365419286](https://github.com/shiroemons/gcs-mimic/actions/runs/43365419286) |
| Documentation checks | `success` | [Run 43365419367](https://github.com/shiroemons/gcs-mimic/actions/runs/43365419367) |
| Release binaries dry run | `success` on its second attempt; all eight native build and test targets passed | [Run 43365437472](https://github.com/shiroemons/gcs-mimic/actions/runs/43365437472) |
| Tag publication | `success`; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43370411134](https://github.com/shiroemons/gcs-mimic/actions/runs/43370411134) |

The first attempt of the dry run failed in `foundation / rust (pinned)` at `it_process::grpc_foundation::grpc_sigterm_default_deadlines_close_incomplete_handshake`: after the server stopped, `TcpStream::connect` to its former HTTP address succeeded, which the test treats as a listener left open. The release changed no gRPC, listener or shutdown code, the same test passed in Foundation checks and in the local `just pre-push` on the same commit, and another test binding the freed port is the likely cause, so the failed jobs were rerun and passed. The test's port check stays a known source of flakes.

The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.20.1) has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`, whose `source_commit` is the tagged commit, and GitHub reports it as the latest release. The public multi-architecture image index is `sha256:a08192add61d6f1ca0f8eba97084a056dd0d7a445b41bae531cfb8271c42ff4c`, with `sha256:12f3b4183bc8dc0450190c92faff78e51738e2795097088edab1e50e6aedc291` for `linux/amd64` and `sha256:c2d52f848d30da1d72fcee87d476cbb410876005abd6121a6b8564f442b27865` for `linux/arm64`. GHCR `0.20.1`, `0.20` and `latest` and Docker Hub `0.20.1` and `latest` resolved to that index, and the GHCR image printed `gcs-mimic 0.20.1`. With `@google-cloud/storage` 9.0.0, the Testcontainers scenario, whose cleanup lists and deletes objects, passed against the published 0.20.1 image and failed against 0.20.0 with `Unknown query parameter for this method: responseType`.

## Local gates on the 0.20.1 source

Recorded **2026-11-13** on macOS (Apple Silicon) with Rust 1.100.0 for commit `7a32ed92aabb7619f7b8211a8196dd38553d8cc0` (package version 0.20.1).

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 25m59s`; 3423 Rust tests in 16 binaries, 0 failed, 1 ignored, including library tests `2075 passed` and `it_process` `109 passed`; the Go, Ruby, Node.js (on `@google-cloud/storage` 9.0.0 and 8.4.0), PHP, Python, Java, .NET and Rust SDK suites passed; seven container `PASS` lines on each of `linux/amd64` and `linux/arm64` |
| `cargo xtask dependencies check --scope release` | 0 | 41 `CURRENT` lines and no `UPDATE_AVAILABLE` |
| `cargo xtask dependencies check` | 0 | 132 `CURRENT` lines and no `UPDATE_AVAILABLE`, at `2026-11-13T03:18:27Z` on the working tree that became `371ad642`; later commits changed no pin, only three test expectations, how xtask builds one output label (same text), the version strings, the recipe image pins and documents |

`just pre-push` ran once as a complete invocation from a clean working tree of that commit, while the remote Foundation and Documentation checks ran on it; that concurrency made the stages slower than the 16m14s of the same gates on `371ad642`.

## Published 0.20.0 source

Recorded **2026-11-13** for tag `v0.20.0`, commit `ba8a3f20d276401800d99a3230cd63f7f4dc6c68`, tree `b835af43a4e9d8dd34ebe7ceee51fe20c5e113bd`. Remote results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| Complete local `just pre-push` | Exit 0; 17m17s; 3423 Rust tests passed with Rust 1.100.0 | On commit `e341010b`, recorded below |
| Foundation checks | `success` on the tagged commit, including the reference comparison | [Run 43345818967](https://github.com/shiroemons/gcs-mimic/actions/runs/43345818967) |
| Documentation checks | `success` on the tagged commit | [Run 43345818984](https://github.com/shiroemons/gcs-mimic/actions/runs/43345818984) |
| Release binaries dry run | `success` on the tagged commit; all eight native build and test targets passed | [Run 43345837055](https://github.com/shiroemons/gcs-mimic/actions/runs/43345837055) |
| Tag publication | `success`; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43349642760](https://github.com/shiroemons/gcs-mimic/actions/runs/43349642760) |

The tagged commit adds to `e341010b` the CI step that fetches the locked packages before the reference comparison, the performance section of the release notes and the local gate record; Foundation checks and the dry run both ran on the tagged commit itself. The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.20.0) has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`, whose `source_commit` is the tagged commit, and GitHub reports it as the latest release. The public multi-architecture image index is `sha256:0467cc149c612af349ee9ce884166bd61c1a8adb0fe946bad1b798dff4a87296`, with `sha256:47f1b8be9557c3c9594a790b272833fc8fbcb5498ffdce79c90337bfaf332ca6` for `linux/amd64` and `sha256:bb7110d282212f2198bf50b2c4f8072af95536500970793864f401ad1273a095` for `linux/arm64`. GHCR `0.20.0`, `0.20` and `latest` and Docker Hub `0.20.0` and `latest` resolved to that index, and the GHCR image printed `gcs-mimic 0.20.0`.

## Local gates on the 0.20.0 source

Recorded **2026-11-13** on macOS (Apple Silicon) with Rust 1.100.0 for commit `e341010b0fb1630e75441a477e96fb90ec035702`, tree `7f19f1375ef9f8bb8fd15d2d37341c08fe52e374` (package version 0.20.0).

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 17m17s`; 3423 Rust tests in 16 binaries, 0 failed, 1 ignored, including library tests `2075 passed` and `it_process` `109 passed`; the Go, Ruby, Node.js, PHP, Python, Java, .NET and Rust SDK suites passed; seven container `PASS` lines on each of `linux/amd64` and `linux/arm64` |
| `cargo xtask dependencies check --scope release` | 0 | 41 `CURRENT` lines and no `UPDATE_AVAILABLE` |
| `cargo xtask dependencies check` | 1 | 123 `CURRENT` lines; `UPDATE_AVAILABLE` only for the development-only google.golang.org/api v0.314.0 in three Go modules and @google-cloud/storage 9.0.0 in three npm manifests |

`just pre-push` ran once as a complete invocation from a clean working tree of that commit. Both dependency checks ran on commit `dc9dab31`, its parent, which differs only in the version strings, the release notes and the recipe image pins, no release input. The commits after it change only `.github/workflows/ci.yaml`, which fetches the locked packages before the reference comparison, the 0.20.0 release notes and this record.

[Foundation checks](https://github.com/shiroemons/gcs-mimic/actions/runs/43342371255) on `bbf9e19f` passed every job but the new `reference-comparison`, which failed because it built offline without fetching the packages first; commit `8151114f` adds the fetch.

## Published 0.19.1 source

Recorded **2026-11-12** for tag `v0.19.1`, commit `ff0b076cb53c5ec18e4147480f120d56862f30d5`, tree `a385853d95598e9f041f4af8a7d21945a7641d9f`. Remote results were read back from GitHub after publication:

| Gate | Result | Evidence |
| --- | --- | --- |
| Complete local `just pre-push` | Exit 0; 23m07s; library tests 2063 passed | On commit `16314fea`, recorded below |
| Foundation checks | `success` on `16314fea`; the dry run's Foundation jobs `success` on the tagged commit | [Run 43154795334](https://github.com/shiroemons/gcs-mimic/actions/runs/43154795334) |
| Documentation checks | `success` | [Run 43157373661](https://github.com/shiroemons/gcs-mimic/actions/runs/43157373661) |
| Release binaries dry run | `success`; all eight native build and test targets passed | [Run 43159018199](https://github.com/shiroemons/gcs-mimic/actions/runs/43159018199) |
| Tag publication | `success`; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43163863396](https://github.com/shiroemons/gcs-mimic/actions/runs/43163863396) |

The tagged commit adds only this document's local gate record and the release notes to `16314fea`, so Foundation checks, which ignore documentation, ran on `16314fea`, and the dry run ran its own Foundation jobs on the tagged commit. The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check, which also passed locally just before the tag was created. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.19.1) has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`, whose `source_commit` is the tagged commit, and GitHub reports it as the latest release. The public multi-architecture image index is `sha256:6c725a2e2374efe85b6e0bb1b84b2d9c813939ceaa0c1be2385930782009c875`, with `sha256:892859bd80ddcb3696714a140ce1f25a82dde146e5c5f7775f198b1f2d5bc041` for `linux/amd64` and `sha256:0c1a6cd5cac52163328a42f7047f1e154a8983f74ae3e98264bf89921402f02a` for `linux/arm64`. GHCR `0.19.1`, `0.19` and `latest` and Docker Hub `0.19.1` and `latest` resolved to that index, and the GHCR image printed `gcs-mimic 0.19.1`.

## Local gates on the 0.19.1 source

Recorded **2026-11-12** on macOS (Apple Silicon) for commit `16314feaf0690de6fdac78c026a4616be730f452`, tree `f5e0a4ed732bd99827dbc940f1eb05520b44fb1e` (package version 0.19.1). The commit that adds this record changes only this document and the [0.19.1 release notes](../releases/0.19.1.md).

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 23m07s`; library tests `2063 passed`; `it_process` `105 passed`; the Go, Ruby, Node.js, PHP, Python, Java, .NET and Rust SDK suites passed; seven container `PASS` lines on each of `linux/amd64` and `linux/arm64` |
| `cargo xtask dependencies check --scope release` | 0 | 41 `CURRENT` lines and no `UPDATE_AVAILABLE` |
| `just check-dependencies` | 0 | 129 `CURRENT` lines and no `UPDATE_AVAILABLE`; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE` |

`just pre-push` ran once as a complete invocation from a clean working tree of that commit. Both dependency checks ran on commit `2a64cbba`, its parent, which differs only in `scripts/test-check.sh`, no release input.

[Foundation checks](https://github.com/shiroemons/gcs-mimic/actions/runs/43153179304) had failed on commit `45bf7b39`, the first commit of the 0.19.1 changes on `main`, and an earlier `just pre-push` on commit `2a64cbba` stopped in its first stage for the same reason: `scripts/test-check.sh` pins the cargo commands that `scripts/check.sh` runs, and `scripts/check-docs.sh` had gained the option-list tests without that list. Commit `16314fea` adds the command to the list; [Foundation checks](https://github.com/shiroemons/gcs-mimic/actions/runs/43154795334) and [Documentation checks](https://github.com/shiroemons/gcs-mimic/actions/runs/43154794975) then succeeded on it.

## Published 0.19.0 source

Recorded **2026-11-12** for tag `v0.19.0`, commit `a20f9d8a33521b6ab5c303fd5e08542c10e2ae2d`, tree `07473309437608eb588de32803a4227738a481e5`. Remote results were read back from GitHub after publication; every run below names that commit:

| Gate | Result | Evidence |
| --- | --- | --- |
| Complete local `just pre-push` | Exit 0; 16m42s; library tests 2059 passed | On commit `b8aa76d4`, recorded below |
| Foundation checks | `success` | [Run 43130102366](https://github.com/shiroemons/gcs-mimic/actions/runs/43130102366) |
| Documentation checks | `success` | [Run 43130102374](https://github.com/shiroemons/gcs-mimic/actions/runs/43130102374) |
| Release binaries dry run | `success`; all eight native build and test targets passed | [Run 43130114091](https://github.com/shiroemons/gcs-mimic/actions/runs/43130114091) |
| Tag publication | `success`; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43135431922](https://github.com/shiroemons/gcs-mimic/actions/runs/43135431922) |

The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check, which also passed locally just before the tag was created. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.19.0) has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`, whose `source_commit` is the tagged commit. The public multi-architecture image index is `sha256:9b0f0c0a276b4d16684a0cfa6b07ad87755be91c025c1e7d16139ed716e3d4d1`, with `sha256:b664cea96b7582d03a547d36fcacb67666b2d661f9c6895602838958b99b99ef` for `linux/amd64` and `sha256:ff9dba97a87a92050a8c0ff6a4221b4aaac34d6fd71abe8612da240c0c2ee1a1` for `linux/arm64`. GHCR `0.19.0`, `0.19` and `latest` and Docker Hub `0.19.0` and `latest` resolved to that index, and the GHCR image printed `gcs-mimic 0.19.0`.

### Local gates on the 0.19.0 source

Recorded on macOS (Apple Silicon) for commit `b8aa76d46fc4aebd26502a98511e4942c5cd5f92`, tree `7e64f557afdc4f2df8b5e8290b9d15ff93816e44` (package version 0.19.0). That commit adopts BuildKit v0.35.0 after the first tag publication stopped, as described under [First 0.19.0 tag](#first-0190-tag). The tagged commit changes only this document and the [0.19.0 release notes](../releases/0.19.0.md), so it touches none of the protected paths listed under [Source relation](#source-relation).

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just pre-push` | 0 | `all stages passed in 16m42s`; library tests `2059 passed`; `it_process` `102 passed`; every SDK case `PASS`; seven container `PASS` lines on each of `linux/amd64` and `linux/arm64`, including the strict local recipe and the full application example without `GCS_MIMIC_SCHEME` |
| `cargo xtask dependencies check --scope release` | 0 | 41 `CURRENT` lines, among them `docker moby/buildkit:v0.35.0: CURRENT` and `docker moby/buildkit:latest: CURRENT` |
| `cargo xtask dependencies check` | 1 | 120 `CURRENT` lines; every `UPDATE_AVAILABLE` line names a development-only input that ships in no artifact, listed in the [2026-11-12 refresh](dependency-refresh.md#refresh-2026-11-12); fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE` |

`just pre-push` ran once as a complete invocation from a clean working tree of that commit. The release-scoped check is the freshness gate the release workflow's `validate` job applies; the full check is what `just check-dependencies` runs, and under the [release-scope rule](../dependency-policy.md#ci-lanes) its development-only updates do not block publication. Both dependency checks ran on the working tree just before the commit, when the workflow pin and the snapshot's BuildKit entry already matched it; the snapshot's summary fields and the refresh evidence were then written from their output.

### First 0.19.0 tag

The first `v0.19.0` tag named commit `364a6d36e28646f3225c51ad8ff905d1efcce762`, which recorded these gates on commit `95c4769c993c3529e5d272462dec86c96bb4d485`, tree `aa8ac0d7767f44681746540ce969499e1714f73d`, from a clean working tree:

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just check-dependencies` | 0 | 129 `CURRENT` lines; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE` |
| `just pre-push` | 0 | `all stages passed in 24m22s`; library tests `2059 passed`; `it_process` `102 passed`; every SDK case `PASS`; seven container `PASS` lines on each of `linux/amd64` and `linux/arm64` |

The wrapper that recorded that exit status failed after `just pre-push` returned, because zsh reserves the name `status`; the exit above is inferred from the final progress line, which the recipe prints only after its last stage succeeds. An earlier `just pre-push` on commit `cb2667f9` was stopped before its cross-target stage, after the first CI run of the feature showed that `x86_64-pc-windows-msvc` Clippy rejected an unused Unix-only method; commit `95c4769c` fixed it and `bash scripts/check-cross.sh` then passed for the Windows, Linux glibc and Linux musl targets.

[Foundation checks](https://github.com/shiroemons/gcs-mimic/actions/runs/43038868679) and the [Release binaries dry run](https://github.com/shiroemons/gcs-mimic/actions/runs/43038869036) succeeded on that commit once their musl jobs were rerun; the earlier attempts failed only because the runners could not resolve the Ubuntu archive hosts during an outage of Canonical's DNS. The [tag publication](https://github.com/shiroemons/gcs-mimic/actions/runs/43126574525) then stopped in `validate`, before any job that publishes: BuildKit v0.35.0 had been released after the dry run, and the release-scoped check reported the pinned v0.34.2 as outdated. No Release, image or archive was published from that tag. It was then deleted from GitHub and `v0.19.0` was created again on commit `a20f9d8a`, so the tag that published is the only one users could have received with release artifacts.

## Published 0.18.0 source

Recorded **2026-11-11** for tag `v0.18.0`, commit `7b4a8006ddb38caf87ed43f8881953dbda348605`, tree `f39350928070b35dc92088d3219bbeb98227e1f9`. After the earlier local gates below, the recording commit changed documents and the ledger, and commit `7b4a8006` changed only Windows process-test expectations in `tests/it_process/foundation.rs`. The complete `just pre-push` was rerun on the tagged tree and exited 0 in **16m03s**; its library tests reported **2052 passed**. This final-source run supersedes the earlier pre-push result. The earlier freshness, Markdown and compatibility results retain their original source identities below; they are not relabeled as tagged-tree runs.

Remote results were read back from GitHub after publication; every run below names commit `7b4a8006ddb38caf87ed43f8881953dbda348605` and therefore tree `f39350928070b35dc92088d3219bbeb98227e1f9`:

| Gate | Result | Evidence |
| --- | --- | --- |
| Complete local `just pre-push` | Exit 0; 16m03s; library tests 2052 passed | Final-source rerun recorded above |
| Foundation checks | `success` | [Run 43003842704](https://github.com/shiroemons/gcs-mimic/actions/runs/43003842704) |
| Release binaries dry run | `success`; all eight native build and test targets passed | [Run 43003843569](https://github.com/shiroemons/gcs-mimic/actions/runs/43003843569) |
| Tag publication | `success`; validate, publish, both container architectures, manifest and Docker Hub mirror passed | [Run 43008744768](https://github.com/shiroemons/gcs-mimic/actions/runs/43008744768) |

The tag workflow reused the successful dry-run binaries, so its `foundation`, `test` and `build` jobs were skipped rather than rerun. Its `validate` job passed the release-scoped dependency freshness check. The [published Release](https://github.com/shiroemons/gcs-mimic/releases/tag/v0.18.0) has eight archives, `SHA256SUMS` and `CONTAINER-DIGESTS.json`. The public multi-architecture image index is `sha256:ed8328f03202da4300b48eea94ac4eeceadbbda5800f39a20abb2660ff66c7b9` for `linux/amd64` and `linux/arm64`.

## Earlier local gates on the 0.18.0 source

Recorded **2026-11-11** before the Windows test correction. `just pre-push` and `just check-dependencies` each ran once, from a clean working tree whose content is tree `7db8ab942ba49db8037fa8fa1499909f089f3e6f` (package version 0.18.0). The commit with exactly that tree is `1e5a89a042ef4936da3a99518d81c957720b7fef`. `just check-markdown` and `cargo xtask compatibility check` ran on tree `a5dbbf462cddbdaa09e66def0c2c87bc46b38985` of recording commit `4264cdde`, which differs from that source only in documents and the ledger. Each gate passed in a single complete invocation; no result below is assembled from separately run stages. The two failed `just pre-push` attempts that preceded the passing run are recorded under [Earlier attempts on the 0.18.0 source](#earlier-attempts-on-the-0180-source). The earlier set for 0.17.1 is kept under [Earlier set on the 0.17.1 source](#earlier-set-on-the-0171-source), and the failures recorded on 2026-10-24 in the [initial release preparation evidence](dist-release-notes.md#historical-pre-tag-execution) remain as history.

### Source relation

`just pre-push` and `just check-dependencies` did not run on the commit that records them. That commit changes only this document, the [0.18.0 release notes](../releases/0.18.0.md) and `compatibility/features.json`. Regenerating `docs/en/feature-matrix.md` and `docs/ja/feature-matrix.md` changed neither view, because both rows keep status `PARTIAL`. The commit touches no protected path, so the following comparison is empty for it:

```sh
git diff --name-only 1e5a89a042ef4936da3a99518d81c957720b7fef <recording commit> -- \
  src/ tests/ Cargo.toml Cargo.lock Dockerfile rust-toolchain.toml \
  .cargo/ .github/ .dockerignore Justfile distribution/ xtask/ scripts/ \
  ':(glob)compose*.yaml' config/ fixtures/ sdk-tests/ \
  compatibility/upstream/ compatibility/dependency-status.json LICENSE-MIT LICENSE-APACHE
```

Any later change to those paths needs the gates to run again on that source.

### Commands and results

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just check-dependencies` | 0 | 129 `CURRENT` lines; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE` |
| `just check-markdown` | 0 | `PASS: 388 Markdown files and 2 generated views have no lint issues` |
| `cargo xtask compatibility check` | 0 | `Validated 607 feature rows; 401 parameter locations and 357 schema fields are separate inventories.` |
| `just pre-push` | 0 | `[pre-push 3/3 100%] container checks took 9m41s; all stages passed in 26m17s` |

### Dependency freshness

`just check-dependencies` runs `env -u RUSTUP_TOOLCHAIN cargo xtask dependencies check` over every declared scope (`scope=All`). It confirmed that the release platforms `linux/amd64` and `linux/arm64` match the ledger and printed 129 lines with status `CURRENT`, among them `rust: CURRENT current=1.99.1 latest=1.99.1`, `Go toolchain: CURRENT current=1.27.4 latest=1.27.4` and `Ruby toolchain: CURRENT current=4.0.9 latest=4.0.9`. No input reported an available update. `docker library/composer:latest` reported `CURRENT on declared platforms linux/amd64, linux/arm64` followed by `INFO: latest differs only on linux/riscv64`, a platform outside the release platforms. The only other status line is the fixed migration baseline that the [dependency policy](../dependency-policy.md#daily-update-detection-and-bounded-upgrade-work) prints as `PINNED_REFERENCE` rather than `CURRENT`:

```text
github.com/fsouza/fake-gcs-server: PINNED_REFERENCE current=v1.56.1 latest=v1.56.1; migration contract is revision 896ece51e49eed0946089f3089f6343855c0d106
```

Its pinned version equals the latest release. No exception was used.

### Markdown lint

`just check-markdown` runs `bash scripts/check-markdown.sh`, which lints every tracked Markdown file with markdownlint-cli2 v0.24.0 (markdownlint v0.42.0). Both runs reported `Summary: 0 issues in 0 files`: 388 prose files under the repository configuration, then the two generated feature matrices under `docs/generated-views.markdownlint-cli2.jsonc`.

The recorded run is on the content of the recording commit. An earlier run by the same command, on the 0.18.0 content before the commits that removed one test import, changed two request handlers with their tests, changed one sync test and added the [request deadline evidence](request-deadline-load.md), also exited 0 with 387 prose files and 2 generated views and no issues. The added evidence document accounts for the difference of one file.

### Compatibility check

`cargo xtask compatibility check` validated the ledger and confirmed that both generated feature matrices match it.

### Full pre-push

`just pre-push` ran its three stages in order in one invocation. The stage lines from the output:

```text
[pre-push 1/3 done] Rust and shell checks took 15m42s. [pre-push 2/3 61%] SDK suites started; about 9m16s left
[pre-push 2/3 done] SDK suites took 54s. [pre-push 3/3 65%] container checks started; about 8m24s left
[pre-push 3/3 100%] container checks took 9m41s; all stages passed in 26m17s
```

- **Rust and shell checks** (`just check`): the shell self-tests passed, including `bash scripts/test-check.sh` with `PASS: shared checks run in order, run every test binary, and stop at every failing command`; that script injects a failing Cargo command at each step and requires the shared check to stop there. The production lint reported no new violation for the host and for `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl`. The Rust test run ended with `PASS: 16 test binaries and doctests with 1 concurrent binaries`; the library tests reported `2052 passed; 0 failed`, and the 16 per-target `test result: ok.` lines sum to 3386 passed, 0 failed and 1 ignored (in `it_admin`). The stage also ran the compatibility check (607 rows) and the release, recipe, publication and SDK-runner self-checks.
- **SDK suites** (`just check-sdk`): Go (`ok gcs-mimic/sdk-tests/go`), Ruby with the pinned 4.0.9, Node.js, Python, PHP, Java, .NET and Rust. The .NET suite ran on both target frameworks, reporting `dotnet-runtime: .NET 10.0.15` and `dotnet-runtime: .NET 11.0.0`, and ended with `PASS: .NET SDK suite on net10.0 and net11.0`.
- **Container checks** (`just check-containers`): `linux/arm64` and `linux/amd64` each built the image and passed every smoke scenario, from `PASS: <platform> build, isolated health, host/DNS access, bucket/object media CRUD, stop/start and down/up persistence, deliberate volume reset, resource limits, SIGINT and SIGTERM` through the full application example.

## Earlier attempts on the 0.18.0 source

Two earlier `just pre-push` invocations on this line of work failed in the Rust and shell stage, each with exit 101, and were fixed before the passing run. They are history, not passes.

- The first stopped at the warning-free check for a non-Unix target: `error: unused import: CleanEnv` in `tests/it_process/option_aliases.rs`. The commit `test(cli): import the clean environment helper only on Unix` fixed it.
- The second reported `test result: FAILED. 2048 passed; 1 failed` for the library tests. `server::batch::tests::a_part_past_the_request_limit_answers_alone_and_later_parts_still_run` failed at `assertion failed: next_text(&mut body).await.contains("204")`: a DELETE response was replaced by a request timeout while its catalog commit was still running. The commit `fix(server): preserve delete responses during catalog waits` fixed it; the [request deadline evidence](request-deadline-load.md) records the diagnosis.

## Earlier set on the 0.17.1 source

On the same day every gate also ran once on tree `17a2db8c7db85b5b83feaf8757bec935acd8bf65` (package version 0.17.1), the integrated lifecycle-transition source; the commit on `main` with exactly that tree is `accb532bc9da7282437ae0aad71cd0545a93cb60`. That set is superseded by the 0.18.0 results above and kept because ledger records cite it.

| Command | Exit | Summary line from the output |
| --- | --- | --- |
| `just check-dependencies` | 0 | 129 `CURRENT` lines; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE` |
| `just check-markdown` | 0 | `PASS: 384 Markdown files and 2 generated views have no lint issues` |
| `cargo xtask compatibility check` | 0 | `Validated 607 feature rows; 401 parameter locations and 357 schema fields are separate inventories.` |
| `just pre-push` | 0 | `[pre-push 3/3 100%] container checks took 8m24s; all stages passed in 24m16s` |

In that run the Rust and shell checks took 15m00s and the SDK suites 52s; the per-target `test result: ok.` lines summed to 3357 passed, 0 failed and 1 ignored. Its recording commits changed only documents and the ledger, and the protected-path comparison against `accb532bc9da7282437ae0aad71cd0545a93cb60` was empty for each of them.

## Ledger effect

- DIST-002 `DIST-002-LOCAL-GATES` (`release-local-gates`) passes for the 0.18.0 source: the earlier freshness, Markdown and compatibility checks passed on their identified trees, the complete `just pre-push` exited 0 on tagged tree `f39350928070b35dc92088d3219bbeb98227e1f9`, and tag validation passed release-scoped freshness. DIST-002 stays `PARTIAL` because its pin-revision, pin-diff and tag-freshness contract cases are still pending.
- DESIGN-099 `DESIGN-099-local-checks` (`shared-check-failure-propagation`, `local-pre-push-suite`) passes. DESIGN-099 stays `PARTIAL`: every acceptance case passes, but the row keeps its failed 2026-10-24 verification records as history, and `cargo xtask compatibility` rejects an `IMPLEMENTED` row with any failed verification.

## Scope and limitations

The earlier local runs used local test images. The published-source section separately records the completed remote CI, native release matrix and tag workflows. This follow-up only reads those results and the public assets; it does not push, dispatch workflows or publish anything. Both ledger rows retain their statuses and case results, including historical failed verification records.
