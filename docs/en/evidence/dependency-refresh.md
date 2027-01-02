# Dependency refresh: 2026-10-27

<!-- markdownlint-configure-file {"MD013": false} -->

The final check at `2026-10-27T04:04:15Z` exited 0: all 39 inputs were `CURRENT`.
No update was deferred, no freshness exception remains, and no direct dependency was added.
Exact pins remain in the [snapshot](../../../compatibility/dependency-status.json) and lockfiles.

| Input | Previous | Adopted |
| --- | --- | --- |
| cc | 1.9.0 | 1.10.0 |
| libsqlite3-sys | 0.39.0 | 0.39.1, bundling SQLite 3.54.1 |
| smallvec | 1.16.3 | 1.16.4 |
| google.golang.org/api | v0.308.0 | v0.309.0 |
| faraday | 2.15.0 | 2.15.1 |
| google-apis-storage_v1 | 0.69.0 | 0.70.0 |
| pstore | 0.2.1 | 0.3.0 |
| docker/buildkit-syft-scanner:stable-1 | sha256:ae4f3b554449e7e25548e7d8ccc029d17357348e30c6e3df01b92bc93654d6a9 | sha256:873a7458c3c8ac8e32c7b796c10e1600b07b963d2aa000a72a2d97aaaa2d6315 |

## Validation performed on 2026-10-27

| Command or check | Result |
| --- | --- |
| `cargo check --workspace --all-targets --locked` | PASS |
| `just check` | PASS: 988 tests, no failures/skips; formatting, native/cross-target clippy, ledger, shell and offline publication checks |
| `BUNDLE_FROZEN=true bundle check` | PASS with Ruby 4.0.9/Bundler 4.0.23 before the SDK suite |
| `just check-sdk` | PASS: Go vet, 52 top-level tests and 85 subtests without failures/skips; Ruby self-check, migration, permissive/strict operations and V4 signatures |
| ARM64 scanner local OCI build and SPDX inspection | PASS: SPDX-2.3 generated with Syft v1.51.0 |
| `just check-dependencies` | PASS: exit 0, all 39 inputs `CURRENT` |

Application-container checks were omitted because Dockerfile inputs were unchanged; AMD64 execution was omitted as requested.
No benchmark, performance measurement, real-cloud test, HTTPS-mode SDK rerun, remote CI, push, publication or release was performed.

## Refresh: 2026-10-29

The final check at `2026-10-29T00:14:38Z` exited 0: all 55 inputs were `CURRENT`.
No update was deferred, no freshness exception remains, and no direct dependency was added.

| Input | Previous | Adopted |
| --- | --- | --- |
| rusqlite | 0.41.0 | 0.41.1; libsqlite3-sys stays 0.39.1, bundling SQLite 3.54.1 |
| google.golang.org/api | v0.309.0 | v0.310.0 |
| github.com/googleapis/gax-go/v2 (indirect) | v2.26.2 | v2.27.0 |
| github.com/googleapis/enterprise-certificate-proxy (indirect) | v0.3.23 | v0.3.24 |
| go.opentelemetry.io/otel, metric, sdk, sdk/metric, trace (indirect) | v1.45.0 | v1.47.0; otel/log v1.47.0 added |
| curlimages/curl:8.23.0 | sha256:11e64e28c5f58c8d93ee95fcf22ac055f48b0bc440e0ce7d8013bbb5ad6aa8ac | sha256:3fb7e13e5d179a845c97d78204f3f1064d1907037f26a3ebf91710571151fd93 |

### Upstream changes reviewed on 2026-10-29

- rusqlite v0.41.1 skips the PRAGMA name check under SQLCipher and fixes a panic with a zero-argument deterministic scalar function. The catalog enables neither SQLCipher nor custom scalar functions, so no code change was needed.
- google-api-go-client v0.310.0 contains only regenerated Discovery clients. gax-go v2.27.0 adds a path expression helper. No harness migration was needed.
- The curl-container 8.23.0_2 rebuild moves the Alpine base from 3.24.2 to 3.24.3; curl stays 8.23.0 and `latest` resolves to the same index.

### Validation performed on 2026-10-29

| Command or check | Result |
| --- | --- |
| `cargo check --all-targets --locked` | PASS |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS |
| `just check` | PASS: 45 test binaries and doctests, 1113 tests without failures or ignores; formatting, clippy, ledger, shell and offline publication checks |
| `just check-sdk` | PASS: Go vet, 82 top-level tests and 109 subtests without failures; the V2 signed URL test skips by design outside HTTPS mode; Ruby self-check, migration, permissive/strict operations and V2/V4 signatures |
| `docker pull` of the new curl digest | PASS: curl 8.23.0 on linux/arm64 |
| `bash scripts/smoke-containers.sh --image <local build> linux/arm64` | PASS: every linux/arm64 smoke step, including the peer-container curl steps |
| `just check-dependencies` | PASS: exit 0, all 55 inputs `CURRENT` |

AMD64 container execution was not run.
No benchmark, performance measurement, real-cloud test, HTTPS-mode SDK rerun, remote CI, push, publication or release was performed.

## Refresh: 2026-10-30

The final check at `2026-10-30T05:48:19Z` exited 1: 68 of 69 inputs were `CURRENT`.
The remaining `docker library/composer:latest` drift is the open `composer-riscv64-publication-lag` freshness exception described below; no direct dependency was added.

| Input | Previous | Adopted |
| --- | --- | --- |
| tonic, tonic-prost, tonic-prost-build (tonic-build transitively) | 0.14.8 | 0.14.9; no other Cargo.lock package changes |
| composer:2.10.3 image (PHP 8.5.12) | sha256:2cf275428757e5435a667bfc0d038b14520ca02be2b1b70d44a05c8c19e2de48 | composer:2.11.0, sha256:278dfc7bd35169965d03f87194816f43bf4e6b6ea61707c2114e52ad12fe24ce (PHP 8.5.12) |
| Python for `sdk-scorecard/python` and `sdk-tests/python` | 3.14.10, `requires-python >=3.14` | 3.15.2, `requires-python >=3.15`; both `uv.lock` files keep every package version and drop only the cp314 wheels |

### Upstream changes reviewed on 2026-10-30

- The grpc-rust 0.14.9 releases, published 2026-10-29 from revision `4c0f455c264fe2ec9f9ab5d0cc7fd2824d5daf70`, add h2 reset-stream settings to the transport `Endpoint` and apply hyper's header read timeout on tonic's HTTP/1 server connections. gcs-mimic enables only the `codegen` feature and drives connections through its own Hyper server, so neither change is reachable. tonic-prost relaxes codec `Default` bounds; the generated code does not depend on them.
- tonic 0.14.9 requires hyper `^1.10`, which the locked graph already satisfies. Minimum Rust stays 1.88.
- With protoc 36.2 and all 21 proto digests verified by `src/grpc/proto/SHA256SUMS`, `cargo run -p grpc-codegen --locked --offline` followed by `cargo fmt --all` regenerates byte-identical `src/grpc/generated` sources.
- tonic-prost and tonic-prost-build 0.14.9 still ship without a license text. The repository-root LICENSE at the new revision is byte-identical to the previously reviewed text (SHA-256 `5c686e0f7978412b49187ae0e9f77e9b52eea9d8d2e6c0de8694b35817d873b1`, also the LICENSE packaged in tonic 0.14.9), so the release notice exception moves to that revision and version; any other version still fails packaging.
- Composer 2.11.0, released 2026-10-29, is the newest stable release on <https://getcomposer.org/versions> and the composer/composer GitHub releases. It removes the temporary `source-fallback` option, adds a `cooldown` policy and fixes several security issues. Neither PHP manifest uses `source-fallback`, policies or scripts. The image runs PHP 8.5.12, unchanged from 2.10.3. `composer install --no-interaction --no-scripts --prefer-dist` installs both committed `composer.lock` files unchanged, and `composer validate` reports only the existing exact-pin warning.
- The 2.11.0 and 2.11 tags resolve to `sha256:278dfc7b…`; its linux/amd64 (`sha256:e86de4d2…`) and linux/arm64 (`sha256:f9a0252b…`) manifests are now recorded in the snapshot. The `latest` and `2` tags resolve to `sha256:c7f68260…`, which has the same amd64 and arm64 manifests but still lists the 2.10.3 linux/riscv64 image (`sha256:e6d3961e…`), because <https://hub.docker.com/r/riscv64/composer/tags> has not published 2.11.0. The version-consistent 2.11.0 index is pinned, and the `composer-riscv64-publication-lag` exception in the snapshot keeps the resulting `latest` drift visible until the next review on 2026-11-06. Republishing the tags with riscv64 will also change the 2.11.0 index digest, which then needs a re-pin.
- Python 3.15.2, released 2026-10-25, is the newest published non-prerelease release in the python.org release API. All 21 locked packages declare a `requires-python` range that includes 3.15; the compiled ones ship wheels for it: cffi 2.1.1, charset-normalizer 3.5.2 and google-crc32c 1.9.0 have cp315 wheels, cryptography 50.0.2 and protobuf 7.36.2 have abi3 wheels. No transitive update was needed, and `uv sync --locked` installs the graph without building from source. google-crc32c loads its C implementation.
- uv 0.13.6 is the first release that offers the managed CPython 3.15.2 build; the same release added 3.14.10, so the uv requirement is unchanged. Re-locking with it also moves the `sdk-tests/python` lock to lock revision 5, matching the scorecard lock.

### Validation performed on 2026-10-30

| Command or check | Result |
| --- | --- |
| `cargo check --workspace --all-targets --locked` | PASS |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo xtask lint` | PASS; lint reports 0 production violations |
| `cargo test -p xtask --locked` | PASS: 63 tests, including the grpc-rust notice exception for 0.14.9 |
| `cargo xtask release prepare aarch64-apple-darwin` with a local debug build | PASS: tonic-prost and tonic-prost-build 0.14.9 notices contain the reviewed LICENSE |
| `cargo test --locked --test grpc_foundation`, `cargo test --locked --lib grpc` | PASS: 2 and 44 tests |
| `bash scripts/test-rust.sh` | PASS: 49 test binaries and doctests, 1343 tests without failures or ignores |
| `bash scripts/sdk-go.sh --with-python --with-php` (HTTP) | PASS: Go suite; Python 3.15.2 permissive and strict suites (50 tests); PHP 8.5.12 self-check, migration, permissive and strict suites in the Composer 2.11.0 image. The V2 signed URL Go test skips by design outside HTTPS mode |
| `GCS_MIMIC_SDK_SCHEME=https bash scripts/sdk-go.sh --with-python --with-php` | PASS: the same Go, Python and PHP suites over HTTPS |
| `composer install` and `composer validate` in the Composer 2.11.0 image | PASS: both committed `composer.lock` files install unchanged |
| `bash scripts/check-docs.sh` | PASS |
| `cargo xtask dependencies check` | Exit 1: 68 of 69 inputs `CURRENT`; `docker library/composer:latest` `UPDATE_AVAILABLE` under the open exception |

The SDK suites ran with uv 0.13.6. Container images, AMD64 execution and the SDK scorecard were not run.
No benchmark, performance measurement, real-cloud test, remote CI, push, publication or release was performed.

## Refresh: 2026-10-31

The coordinator's pre-update `cargo +1.99.1 xtask dependencies check` exited 1.
All fifteen declared SDK manifests were inspected; Rust 1.99.1 and the
non-Composer direct packages and runtimes were `CURRENT`. The fixed
fake-gcs-server source remained `PINNED_REFERENCE`. Composer had a new stable
patch, so the earlier publication-lag exception alone could not justify keeping
2.11.0. This Composer update changes no package or lockfile graph. The separate
XML bucket slice adds quick-xml 0.42.0, as recorded in the dependency snapshot;
its parser checks and package notices require separate verification. Legacy
header signing also promotes the already resolved httpdate package as described
below; that direct edge adds no resolved package or version.

### HTTP-date parser direct edge

`httpdate` 1.0.3 is reused for legacy GOOG1/AWS header signature time checks.
The [official registry index](https://index.crates.io/ht/tp/httpdate) identifies
it as the latest non-yanked stable, and the
[publisher's package documentation](https://docs.rs/crate/httpdate/1.0.3)
records its 2023-08-13 release. The packaged manifest requires Rust 1.56,
declares `MIT OR Apache-2.0` and has no runtime dependencies. Both license
texts are packaged. Its compressed archive is **10,639 bytes**, with SHA-256
`df3b46402a9d5adb4c86a0cf463f42e19994e3ee891101b1841f30a545cb49a9`;
the documentation's 32.9 kB figure describes unpacked source, not that archive.

The manifest and root lockfile add the application's direct edge to the
existing Hyper dependency. The resolved package version and checksum do not
change. `cargo metadata --locked --offline` and
`CARGO_INCREMENTAL=0 cargo check -p xtask --all-targets --locked --offline`
pass after the edge is recorded. An accepted `+0000` date spelling is normalized
only for parsing; the canonical signature message retains the original bytes.
This package check does not establish complete legacy signature acceptance,
release-notice output or a post-update full freshness run.

### Composer inputs verified

The [official download page](https://getcomposer.org/download/) identifies
2.11.1, released 2026-10-30, as current stable. Its
[changelog](https://getcomposer.org/changelog/2.11.1) fixes GitLab registry
authentication, invalid platform-extension names, preservation of empty
manifest keys and invalid custom-header configuration. This repository uses
neither GitLab job-token authentication nor manifest-changing Composer commands.
The Composer license remains MIT; the official container source is
[revision 2af913cf6c428737e8eec2a3e9297d12d96eeac6](https://github.com/composer/docker/tree/2af913cf6c428737e8eec2a3e9297d12d96eeac6).

| Input | Verified digest |
| --- | --- |
| Adopted `composer:2.11.1` index | `sha256:537fb03057ed901ae06bde7ef25af348903485ae1acc7fc789b80d8bac666f35` |
| `composer:latest` index | `sha256:4ed71c38c6d788eb4e4e3747b5332f5b40d5b5a6fcadd5062a1a70986a118e0a` |
| Both indexes, linux/amd64 | `sha256:22844d23aacc7140fccf24992829ae98bc2c92e0240ccca3b35716bf5d82ed70` |
| Both indexes, linux/arm64 | `sha256:9c383fb6f07d2b2cbbf0f21133789b335a55996c4c857c0f2775d16f31922872` |
| Only `latest`, linux/riscv64 | `sha256:e6d3961eaef409a8425cb992665e1d48202c4a8f1cb967ac5e226131cc211db0` |

`docker buildx imagetools inspect composer:2.11.1` and the raw `latest` index
confirm these platform mappings. The exact-version index omits riscv64;
`latest` still points its riscv64 entry at Composer 2.10.3. The supported amd64
and arm64 manifests match each other across the two new indexes, but both
changed from the old 2.11.0 pin. The three PHP runner pins and the dependency
snapshot now use the exact 2.11.1 index. The existing
`composer-riscv64-publication-lag` exception retains its **2026-11-06** review
deadline; the exception does not hide the supported-platform update or extend
its deadline.

### Validation performed on 2026-10-31

All runtime commands below use
`composer:2.11.1@sha256:537fb03057ed901ae06bde7ef25af348903485ae1acc7fc789b80d8bac666f35`.
The host executes linux/arm64; amd64 was inspected, not executed.

| Command or check | Result |
| --- | --- |
| `cargo check -p xtask --all-targets --locked --offline` | PASS |
| `bash -n sdk-scorecard/run.sh sdk-scorecard/test-tls.sh sdk-tests/php/run.sh` | PASS |
| `docker pull` of the adopted index | PASS |
| `docker run --rm --network none IMAGE --version` | PASS: Composer 2.11.1, build time 2026-10-30 14:52:10 |
| `docker run --rm --network none IMAGE php --version` | PASS: PHP 8.5.12, Zend Engine 4.5.12 |
| `composer install --no-interaction --no-scripts --prefer-dist --no-progress` in both PHP projects | PASS: the locked platform graph is accepted; existing vendor trees need no package changes; autoload files regenerate |
| `docker run --rm --network none` with the read-only checkout and `php suite.php --self-check` | PASS: lifecycle-clear adapter wire check and local-origin rejection check, no emulator or external connection |

Lockfile SHA-256 values remain
`92736800893dff84c8baa4c4087f496441b9a1f55984dadaa2c7b6200195ab34`
for `sdk-scorecard/php/composer.lock` and
`68d4658fdcc5346a4a3200c60946a18de6d944fe715f1f88950f87cd2d26d2d1`
for `sdk-tests/php/composer.lock`.
Composer reports the existing root-package-version fallback and funding notices;
neither is suppressed. Historical 2.11.0 results above remain unchanged.

Full PHP API/TLS suites, a clean-vendor install, amd64 execution and a post-update
complete freshness run have not been executed at this checkpoint. The
coordinator owns final SDK/container checks for the accepted source. No
application image build, benchmark, real-cloud test, publication or release was
performed for this runtime update.

## Refresh: 2026-11-01

`cargo xtask dependencies check` reported `docker library/composer:latest:
UPDATE_AVAILABLE` (`sha256:4ed71c38c6d788eb4e4e3747b5332f5b40d5b5a6fcadd5062a1a70986a118e0a`
against the pinned `composer:2.11.1` index
`sha256:537fb03057ed901ae06bde7ef25af348903485ae1acc7fc789b80d8bac666f35`).
Inspection with `docker buildx imagetools inspect` showed no new Composer
release. The `2.11.1` tag index is unchanged; the `latest` index differs only by
a `linux/riscv64` entry that still carries Composer 2.10.3. The linux/amd64
(`sha256:22844d23aacc7140fccf24992829ae98bc2c92e0240ccca3b35716bf5d82ed70`) and
linux/arm64
(`sha256:9c383fb6f07d2b2cbbf0f21133789b335a55996c4c857c0f2775d16f31922872`)
manifests are identical in both indexes.

No single digest can equal both tag indexes, so the exact-index comparison could
never pass. The checker now compares a distinct moving tag only on the platforms
declared in the input's `platforms` map and prints platform differences outside
that set as `INFO` without failing; see the Docker platform scope paragraph in
the [dependency policy](../dependency-policy.md). Composer is used only by
development scripts that run on amd64 and arm64, both declared, so the
`composer-riscv64-publication-lag` exception no longer describes a freshness gap
and was removed. The pins in the three PHP runners and the snapshot are
unchanged. `docker/dockerfile` declares no platforms and keeps the exact
comparison because its tag and moving tag are the same.

The full `cargo xtask dependencies check` afterwards exited 0: Composer
`2.11.1` was `CURRENT`, Composer `latest` was `CURRENT on declared platforms
linux/amd64, linux/arm64` with `INFO: latest differs only on linux/riscv64`, and
the Rust, distroless, curl, buildkit and syft-scanner inputs were unchanged
`CURRENT` results.

## Refresh: 2026-11-01 distroless

The scheduled check at `2026-11-01T10:33Z` reported `docker
distroless/cc-debian13:nonroot: UPDATE_AVAILABLE`. `docker buildx imagetools
inspect gcr.io/distroless/cc-debian13:nonroot` showed a rebuilt index in which
both shipped runtime manifests changed; the tag still tracks Debian 13 and the
Debian stable codename is still `trixie`.

| Digest | Previous | Adopted |
| --- | --- | --- |
| Index | `sha256:3ee00291cf386ec52a552e6a858d555debd74776eb4bfa53fa3df2cd6677515e` | `sha256:08476c244888bfb425bae1ae4dd7c17f093e972aab8426883d97f3c6f280f7c1` |
| linux/amd64 | `sha256:732d2fe38bb1996cb47f8218b48dc840967684d73c5483894ff2ed638068c1b6` | `sha256:65af2e9e44e71de2df28245f6814301775d3ef04436b7d563f240d86fedf24aa` |
| linux/arm64 | `sha256:91e80685018de611a20450bed6b011c3d3242b3d9cc4452208121f342703ada0` | `sha256:1026089ebb266c264cfa1828860332f25160079615ee146d159a7d1f3a701bd3` |

The `Dockerfile` runtime stage and the
[snapshot](../../../compatibility/dependency-status.json) pin the adopted index.

### Validation performed on 2026-11-01

- `cargo xtask dependencies check` at `2026-11-01T13:33:30Z` exited 0: 118
  inputs were `CURRENT`, fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`, and
  Composer `latest` printed `INFO: latest differs only on linux/riscv64`.
- `just check-container linux/arm64` and `just check-container linux/amd64`
  exited 0: both images built from the adopted runtime and passed every smoke
  case.

## Refresh: 2026-11-03

The scheduled check at `2026-11-03T10:57Z` reported four `UPDATE_AVAILABLE`
inputs; a local rerun at `2026-11-03T13:02Z` also found the new BuildKit
release.

| Input | Previous | Adopted | Change |
| --- | --- | --- | --- |
| crc32c | 0.6.8 | 0.6.9 | SPDX license metadata, bundled license files, inlined x86_64 SSE 4.2 loops |
| actions/setup-dotnet | v6.0.0 `a98b56852c35b8e3190ac28c8c2271da59106c68` | v6.1.0 `0f4a354dd5547a28c70b7853dbd95d5b67886e73` | New optional inputs and dependency updates |
| moby/buildkit | v0.34.1 `sha256:99368f3e46177c6405b9740e4461d91cee004128daeecca78d4ceac50ec1da5c` | v0.34.2 `sha256:c5f8862f52499773af85bc07695b2379ef08e8002352b0df2c4864c91d78dabe` | Fixes GHSA-2fqp-xg6f-v7gj and GHSA-w26x-xg27-7qjc |
| composer:2.11.1 | `sha256:537fb03057ed901ae06bde7ef25af348903485ae1acc7fc789b80d8bac666f35` | `sha256:5190d9b445add2fa26090108273cb1ef1e1af98175201c737b85b3c4f90fbf7c` | linux/riscv64 manifest added; amd64 and arm64 unchanged |
| rust:1.99.1-slim-trixie | `sha256:b8e062b1c3a80183df83d9ba187cadd2b5ab84bc78d453dbfeb2fccd5f982247` | `sha256:9daf2b244ccc30523e55cafe32edf8465671ba567d0101620e5612ccb76ea1a7` | Only linux/riscv64 rebuilt; amd64 and arm64 unchanged |

BuildKit v0.34.2 platform digests are `sha256:97719ccb2ac86fb44fd36f330a6d302f63dddd5326f3ada24f9c05ccac0d9098`
(linux/amd64) and `sha256:92f93f25966c544549b88144406ce8cd9dcdf5df128250711031a4acd9149a8e`
(linux/arm64). Composer `latest` now resolves to the same index as `2.11.1`, so
the riscv64-only `INFO` line no longer appears. Because the Rust image's amd64
and arm64 manifests are unchanged, the socat Debian snapshot timestamp stays
`20261027T000000Z`.

crc32c 0.6.9 was published from upstream revision
`3098a6edd7b1cb28198e3048889907b7160043e4` (tag `v0.6.9`). It now ships
`LICENSE-MIT` and `LICENSE-APACHE`, and `src/combine.rs` is byte-identical to
0.6.8, including the zlib attribution. The release notice exception was
re-reviewed for 0.6.9: the crate's own license texts are retained instead of
supplying the project's Apache-2.0 text, `src/combine.rs` and `ZLIB.txt`
(now under `distribution/notices/crc32c-0.6.9/`) keep the zlib terms, and
0.6.8 or any other version fails closed. The SDK lockfiles that resolve
crc32c 0.6.8 transitively through google-cloud-storage are unchanged.

### Validation performed on 2026-11-03

- `cargo xtask dependencies check` at `2026-11-03T13:08:40Z` exited 0: 118
  inputs were `CURRENT` and fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.
- `just check` exited 0, including the production lint gate and every test
  binary (`xtask` 176 passed).
- `just check-container linux/arm64` exited 0: the image built from the adopted
  Rust index, generated release notices from crc32c 0.6.9 and passed every
  smoke case. linux/amd64 was not run locally; CI builds and smoke-tests it.
- The PHP suites were not rerun because the Composer amd64 and arm64 manifests
  are unchanged. The BuildKit pin is exercised only by the GHCR publication
  workflow.

## Refresh: 2026-11-04

A local check at `2026-11-04T10:19:23Z` reported four `UPDATE_AVAILABLE`
inputs. Two were adopted; the Rails pair is deferred under a visible exception.

| Input | Previous | Latest | Result |
| --- | --- | --- | --- |
| rust:1.99.1-slim-trixie | `sha256:9daf2b244ccc30523e55cafe32edf8465671ba567d0101620e5612ccb76ea1a7` | `sha256:ea0999ff67355d958b8799b6751c879a6d770076d26047dca66f6e51e77930d3` | Adopted; linux/amd64 and linux/arm64 rebuilt |
| google-auth-library | 11.3.2 | 11.3.3 | Adopted in the Node.js suite, scorecard and Testcontainers locks |
| activestorage | 8.1.4 | 8.1.4.1 | Deferred: `rails-8-1-4-1-gcs-direct-upload-content-length-range` |
| railties | 8.1.4 | 8.1.4.1 | Deferred with activestorage |

The rebuilt Rust index (docker-rust revision
`f6c59bee4a6e34a154c2122895ecd7833507f705`, created 2026-11-03) has new
platform digests `sha256:be49948243566aa0ae465ae2786c4bab8cb5597084873b01d3db50dcebc70b18`
(linux/amd64) and `sha256:a5b16f6cc783db8240559f7d2fe38a30e3885bed801db49e5e37d6b1223b68bf`
(linux/arm64). Both images still report `rustc 1.99.1 (58cf8f9c3 2026-10-13)`
and the Debian snapshot `20261027T000000Z` in
`/etc/apt/sources.list.d/debian.sources`, so the socat snapshot timestamp in
`sdk-scorecard/install-socat.sh` is unchanged. The Dockerfile,
`sdk-scorecard/run.sh` and `sdk-scorecard/test-tls.sh` pin the new index.

google-auth-library 11.3.3 (published 2026-11-03, Apache-2.0, 784,370 bytes
unpacked, Node.js >=22) replaces 11.3.2 as the suite's exact direct pin. The
scorecard and Testcontainers locks resolve it transitively through
`@google-cloud/storage`; each lock changes only this package's version,
tarball and integrity, and the suite and scorecard locks still resolve the
same package set.

### Rails 8.1.4.1 is deferred

Rails 8.1.4.1 is a security release. Two of its Active Storage changes alter
the GCS direct-upload contract
([release notes](https://github.com/rails/rails/releases/tag/v8.1.4.1)):

- GHSA-hfr4-8rjc-97m2: `url_for_direct_upload` and `headers_for_direct_upload`
  require `content_length:` and sign and send
  `x-goog-content-length-range: <size>,<size>`.
- GHSA-3w93-6hmw-whh4: direct-upload URLs are always signed with V2, including
  when `cache_control` is set.

With the suite's lockfile resolved to 8.1.4.1 (the lock also moved
nokogiri 1.19.4 to 1.19.7, loofah 2.25.2 to 2.25.3 and rails-html-sanitizer
1.7.1 to 1.7.2), `just check-active-storage` exited 1:

```text
Rails 8.1.4.1; googleauth 1.17.6
AS-DIRECT-UPLOAD: FAIL ArgumentError: missing keyword: :content_length
Summary: 1 PASS, 5 PASS_WITH_WORKAROUND, 2 FAIL
AS-EMULATOR-DIRECT-UPLOAD: FAIL RuntimeError: direct PUT failed: 400
AS-EMULATOR-DIRECT-UPLOAD-CORS: FAIL RuntimeError: preflight did not allow http://localhost:3000
AS-EMULATOR-V4-DIRECT-UPLOAD: FAIL RuntimeError: direct upload URL is not V4
Summary: 7 PASS, 3 FAIL
```

The direct PUT returned `400 InvalidArgument`: "gcs-mimic does not support XML
API x-goog-content-length-range". The same server binary with the committed
8.1.4 lockfile reported `1 PASS, 6 PASS_WITH_WORKAROUND, 1 FAIL` (the known
AS-DEFAULT-AUTH failure) and `10 PASS, 0 FAIL`. Adopting 8.1.4.1 therefore
needs emulator support for `x-goog-content-length-range` on XML uploads and
suite changes for the new keyword and V2-only signing, which is a feature
slice rather than a pin update. The exception in
[the snapshot](../../../compatibility/dependency-status.json) records the next
action and a 2026-11-11 review date.

### Validation performed on 2026-11-04

- `cargo xtask dependencies check` at `2026-11-04T10:26:17Z` exited 1: 116
  inputs were `CURRENT`, fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`, and
  only activestorage and railties reported `UPDATE_AVAILABLE` 8.1.4 -> 8.1.4.1.
- `just check-container linux/arm64` exited 0: the image built from the adopted
  Rust index and passed every smoke case. linux/amd64 was not run locally; CI
  builds and smoke-tests it.
- `bash scripts/sdk-go.sh --with-node` exited 0 over HTTP and over HTTPS
  (`GCS_MIMIC_SDK_SCHEME=https`), both run through
  `scripts/with-test-tmpdir.sh`. The Node.js files reported 7, 2, 24 and 27
  tests with 0 failures; the skips are the HTTPS-only cases over HTTP and the
  strict-only case on the permissive server.
- The Rails results above come from `just check-active-storage`. The strict
  Rails recipe was not run because the suite's pins are unchanged.

### Rails 8.1.4.1 adopted

XML object PUT now enforces `x-goog-content-length-range`
([slice](../slices/xml-content-length-range.md)), so the Rails Active Storage
suite adopts activestorage and railties 8.1.4.1 and the
`rails-8-1-4-1-gcs-direct-upload-content-length-range` exception is closed.
The lockfile resolves the same transitive changes as the deferred attempt:
nokogiri 1.19.4 to 1.19.7, loofah 2.25.2 to 2.25.3 and rails-html-sanitizer
1.7.1 to 1.7.2.

The suite follows the two Rails 8.1.4.1 contract changes:

- `scenario.rb` passes `content_length:` to `headers_for_direct_upload`. Blob
  methods already pass the blob's byte size.
- AS-EMULATOR-V4-DIRECT-UPLOAD becomes AS-EMULATOR-CACHE-CONTROL-DIRECT-UPLOAD:
  the `cache_control` entry now yields a V2 URL with an unsigned
  Cache-Control header.
- The new AS-EMULATOR-DIRECT-UPLOAD-SIZE sends the signed URL a larger and a
  smaller body and expects `EntityTooLarge` and `EntityTooSmall` with no object.
- `buckets.json` and the strict scenario's CORS rule allow
  `x-goog-content-length-range`, as the Rails guide at v8.1.4.1 does.
- The explicit `EmulatorGcs` V4 adapter requires `content_length:` and signs
  the range; the signing self-check fails when the range changes.

Validation on 2026-11-04:

- `cargo xtask dependencies check` at `2026-11-04T13:22:16Z` exited 0 with 118
  `CURRENT` inputs, including activestorage and railties 8.1.4.1;
  fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.
- `just check-active-storage` reported `Rails 8.1.4.1`, scenario
  `1 PASS, 6 PASS_WITH_WORKAROUND, 1 FAIL` (the known AS-DEFAULT-AUTH failure)
  and storage.yml recipe `11 PASS, 0 FAIL`, with AS-EMULATOR-PRODUCTION-NO-KEY
  passing. The command exits 1 because of AS-DEFAULT-AUTH, as before.
- `bash sdk-tests/ruby/active_storage/run-strict.sh` reported the signing
  self-check PASS and `3 PASS, 0 FAIL`.

## Refresh: 2026-11-05

The release-scope check on 2026-11-05 reported `UPDATE_AVAILABLE` for
`rust:1.99.1-slim-trixie`.

| Input | Previous | Adopted | Change |
| --- | --- | --- | --- |
| rust:1.99.1-slim-trixie | `sha256:ea0999ff67355d958b8799b6751c879a6d770076d26047dca66f6e51e77930d3` | `sha256:59f72d5265cfcf281fcfa4d990e75f09c53f911def9913c47a4a89dca690a887` | Only linux/riscv64 and its attestation rebuilt; amd64 and arm64 unchanged |

`slim-trixie` resolves to the same index. The linux/amd64
(`sha256:be49948243566aa0ae465ae2786c4bab8cb5597084873b01d3db50dcebc70b18`)
and linux/arm64
(`sha256:a5b16f6cc783db8240559f7d2fe38a30e3885bed801db49e5e37d6b1223b68bf`)
manifests are byte-identical to the previous pin, so the snapshot timestamp
`20261027T000000Z` in `scripts/install-musl-tools.sh` and
`sdk-scorecard/install-socat.sh` is unchanged. The Dockerfile,
`sdk-scorecard/run.sh` and `sdk-scorecard/test-tls.sh` pin the new index.

### Validation performed on 2026-11-05

- `cargo xtask dependencies check` at `2026-11-05T06:31:32Z` exited 1. Both Rust
  image tags, the Debian stable codename and the musl and socat packages were
  `CURRENT`, with 113 `CURRENT` lines in total and fake-gcs-server v1.56.1
  `PINNED_REFERENCE`. Three SDK-suite inputs released upstream the same day
  reported `UPDATE_AVAILABLE`: google.golang.org/api v0.310.0 -> v0.311.0
  (two manifests), google.golang.org/genproto
  v0.0.0-20261026165753-2ffab32bce7e -> v0.0.0-20261104224025-d1e00e9f33ab and
  bundler 4.0.23 -> 4.0.24 (two manifests). They are not adopted in this
  refresh.
- No container was rebuilt for this pin: the declared platform manifests the
  builds use are unchanged, and both architectures were built and smoke-tested
  from them the same day ([scratch runtime](scratch-runtime.md)).

## Refresh: 2026-11-05 SDK inputs

The three SDK-suite updates reported by the same check are adopted.

| Input | Previous | Adopted | Manifests |
| --- | --- | --- | --- |
| google.golang.org/api | v0.310.0 | v0.311.0 (published 2026-11-04, revision `2a8925bc33b378b7172830a4b2d154b7952055bf`) | `go/go.mod`, `sdk-tests/go/go.mod` |
| google.golang.org/genproto | v0.0.0-20261026165753-2ffab32bce7e | v0.0.0-20261104224025-d1e00e9f33ab | `sdk-tests/go/go.mod` |
| bundler | 4.0.23 | 4.0.24 (published 2026-11-05, SHA-256 `16ca64e20816a0cf151a948fb141d788602996d2b4d73577b74388fe84fa98bc`) | `sdk-tests/ruby/Gemfile.lock`, `sdk-tests/ruby/active_storage/Gemfile.lock` |

The API client release notes list regenerated Discovery clients only, and its
BSD-3-Clause LICENSE is byte-identical to v0.310.0; the module still requires
Go 1.26.0. `go get` and `go mod tidy` with Go 1.27.3 also raise, as indirect
requirements, cloud.google.com/go/auth/oauth2adapt to v0.3.1, golang.org/x/net
to v0.62.0 and genproto/googleapis/rpc to v0.0.0-20261026165753-2ffab32bce7e in
both modules. In `go/go.mod` they bring cel.dev/expr v0.25.3, the Envoy
pseudo-version and grpc v1.85.0, which `sdk-tests/go/go.mod` already resolved.
Bundler 4.0.24 fixes `bundle exec` paths with spaces, gemspec dependency groups
and platforms, lock checksums after platform changes and file locking; each
lockfile changes only its Bundler checksum and `BUNDLED WITH`.

`examples/go`, `examples/ruby`, `sdk-scorecard/go` and `sdk-scorecard/ruby` use
the same previous versions but are not tracked by the freshness check, so they
are unchanged here.

### Validation performed on 2026-11-05 for SDK inputs

- `cargo xtask dependencies check` at `2026-11-05T06:41:59Z` exited 0 with 118
  `CURRENT` inputs; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.
- `bash scripts/sdk-go.sh --with-ruby`, run through
  `scripts/with-test-tmpdir.sh`, exited 0: Go vet and 88 passing Go tests (the
  V2 signed URL test skips by design outside HTTPS mode) and every Ruby
  permissive and strict journey.
- `go test -race -tags integration ./...` in `go` with `GCS_MIMIC_BINARY` set
  as `scripts/sdk-go.sh` sets it, and `go test -race ./...` in
  `go/sourceexport`, passed.
- `just check-active-storage` reported `Rails 8.1.4.1`, scenario
  `1 PASS, 6 PASS_WITH_WORKAROUND, 1 FAIL` (the known AS-DEFAULT-AUTH failure)
  and storage.yml recipe `11 PASS, 0 FAIL`; it exits 1 because of
  AS-DEFAULT-AUTH, as before. `bash sdk-tests/ruby/active_storage/run-strict.sh`
  reported the signing self-check PASS and `3 PASS, 0 FAIL`.

## Refresh: 2026-11-06

The scheduled check on 2026-11-05 reported `UPDATE_AVAILABLE` for
`rust:1.99.1-slim-trixie`, and the check on 2026-11-06 also reported Composer and
the Java SDK inputs.

| Input | Previous | Adopted | Change |
| --- | --- | --- | --- |
| rust:1.99.1-slim-trixie | `sha256:59f72d5265cfcf281fcfa4d990e75f09c53f911def9913c47a4a89dca690a887` | `sha256:7eab7ce19273ce785e0ca7578bdf7bc1fcbae621775a8197379a04c9f6e03cd5` | linux/amd64 and linux/arm64 rebuilt; Rust stays 1.99.1 |
| Debian snapshot for musl and socat | `20261027T000000Z` | `20261104T212339Z` | Read from the new image; package versions unchanged |
| composer:2.11.1 | `sha256:5190d9b445add2fa26090108273cb1ef1e1af98175201c737b85b3c4f90fbf7c` | `sha256:3d1eb9437516b0ba88c46a0bb05826451a1ab178d29adacb5ded26dad0899ae4` | linux/amd64 and linux/arm64 rebuilt; still PHP 8.5.12 and Composer 2.11.1 |
| com.google.cloud:google-cloud-storage | 2.76.0 | 2.77.0 | `sdk-tests/java`, `sdk-scorecard/java` |
| com.google.auth:google-auth-library-oauth2-http | 1.55.0 | 1.56.0 | `sdk-scorecard/java` |

`examples/java` is not tracked by the freshness check and stays on 2.76.0.
Evidence recorded for the earlier Java versions keeps those versions.

The same run failed Foundation checks on external hosts: musl.libc.org timed out
during a TLS handshake, and on a re-run snapshot.debian.org answered 504 after
all eight apt attempts. The build now installs the same pinned musl version from
deb.debian.org when the snapshot stays unavailable, and uses the musl source
archive committed under `distribution/notices/musl-1.2.5`, whose SHA-256
`a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4` matched a
fresh download.

### Validation performed on 2026-11-06

- `cargo xtask dependencies check` at `2026-11-06T07:33:53Z` exited 0 with 118
  `CURRENT` inputs; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.
- With snapshot.debian.org mapped to an unreachable address, the install scripts
  installed musl 1.2.5-3.1~deb13u1 on linux/amd64 and linux/arm64 and socat
  1.8.0.3-1+deb13u1 on linux/amd64 from deb.debian.org. With deb.debian.org also
  unreachable, the musl script exited 100.
- `just check-containers` exited 0 on linux/amd64 and linux/arm64 with the new
  image pin and the committed musl archive.
- `scripts/sdk-go.sh --with-java --with-php`, run through
  `scripts/with-test-tmpdir.sh`, exited 0, including the Java HTTP scenario and
  the PHP strict HTTP cases.
- `mvn compile` in `sdk-scorecard/java` passed. The full scorecard, the Java
  Testcontainers scenario and the release archive workflow were not run locally.

### TCP keep-alive direct edge

`socket2` 0.6.5 is reused to enable TCP keep-alive on accepted sockets, which std
and Tokio do not expose. The [official registry index](https://index.crates.io/so/ck/socket2)
identifies it as the latest non-yanked stable and records Rust 1.70 as its minimum.
It declares `MIT OR Apache-2.0`, and its compressed archive is **60,031 bytes**, with
SHA-256 `c3d1e2c7f27f8d4cb10542a02c49005dbd6e93095799d6f3be745fae9f8fedd4`. The
[rust-lang repository](https://github.com/rust-lang/socket2) is not archived; its
last push was 2026-10-18.

The manifest and root lockfile add the application's direct edge to the package
Tokio already resolves. The resolved version and checksum do not change, and no
package is added.

A `cargo xtask dependencies check` run reported `socket2: CURRENT`. That run did not
finish: `proxy.golang.org` timed out with `CHECK_FAILED`, and it reported
`UPDATE_AVAILABLE` for flate2 1.1.11, adopted in the later refresh below.

### Later refresh on 2026-11-06

| Input | Before | After |
| --- | --- | --- |
| flate2 | 1.1.10 | 1.1.11, SHA-256 `626d4928326b646e70f65ed36fc7cf9f206bdb68a0019ee7c6b4709da4e084c4` |
| composer:2.11.1 | `sha256:3d1eb9437516b0ba88c46a0bb05826451a1ab178d29adacb5ded26dad0899ae4` | `sha256:8de2184c6de224f4689e8f80ed5f5edaf0030b6b8b7839a22a2bcb6722ac87d0` |

flate2 1.1.11 was published on 2026-11-06. The [official registry](https://crates.io/crates/flate2/1.1.11)
records `MIT OR Apache-2.0`, Rust 1.67 as its minimum and a compressed archive of **89,270 bytes**; the
[rust-lang repository](https://github.com/rust-lang/flate2-rs) is not archived. The lockfile changes only
its version and checksum, and no package is added.

The Composer index changed while its `linux/amd64` and `linux/arm64` manifests stayed at the recorded
digests, so the PHP suites run the same images.

`GITHUB_TOKEN=... cargo xtask dependencies check` at 2026-11-06T12:29:07Z exited 0 with 119 `CURRENT`
inputs; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE`. The gzip tests passed with the new flate2.

### Refresh before the 0.12.0 release

| Input | Before | After |
| --- | --- | --- |
| com.google.auth:google-auth-library-oauth2-http | 1.56.0 | 1.57.0, jar of **395,167 bytes**, `sdk-scorecard/java` only |

This scorecard probe is a development-only input and ships in no release artifact. Its lockfile changes only that version.

`GITHUB_TOKEN=... cargo xtask dependencies check` at 2026-11-06T17:28:50Z exited 0 with 119 `CURRENT` inputs; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE`. The Java suites run in the `just pre-push` recorded for the 0.12.0 release.

## Refresh: 2026-11-07

`cargo xtask dependencies check` reported `UPDATE_AVAILABLE` for the Java SDK in both Java manifests.

| Input | Previous | Adopted | Change |
| --- | --- | --- | --- |
| com.google.cloud:google-cloud-storage | 2.77.0 | 2.78.0, jar of **1,549,685 bytes** | `sdk-tests/java`, `sdk-scorecard/java` |

The [Maven Central metadata](https://repo1.maven.org/maven2/com/google/cloud/google-cloud-storage/maven-metadata.xml) names 2.78.0 as both the latest and the release version; its jar was published on 2026-11-06 and its POM declares Apache-2.0. Development continues in the [Google Cloud Java monorepo](https://github.com/googleapis/google-cloud-java/tree/main/java-storage), which is not archived; its last push was 2026-11-07.

Both lockfiles change only the Google libraries the SDK brings:

| Package | Previous | Adopted |
| --- | --- | --- |
| google-cloud-core, google-cloud-core-http, google-cloud-core-grpc | 2.79.0 | 2.80.0 |
| gax, gax-grpc, gax-httpjson | 2.89.0 | 2.90.0 |
| api-common | 2.72.0 | 2.73.0 |
| proto-google-iam-v1 | 1.75.0 | 1.76.0 |
| proto-google-common-protos | 2.80.0 | 2.81.0 |
| proto-, grpc- and gapic-google-cloud-storage-v2 | 2.77.0 | 2.78.0 |
| google-auth-library-credentials | 1.56.0 | 1.57.0 |
| google-auth-library-oauth2-http, `sdk-tests/java` only | 1.56.0 | 1.57.0 |

In `sdk-scorecard/java` the SDK now resolves google-auth-library-oauth2-http 1.57.0, the version the probe already pins for offline signing, so that pin stays. gRPC and protobuf are unchanged. `examples/java` is not tracked by the freshness check and stays on 2.76.0.

### musl allocator

`mimalloc` 0.1.52 and `libmimalloc-sys` 0.1.49 are new packages, resolved only for musl targets
through a `cfg(target_env = "musl")` dependency. The
[registry index](https://index.crates.io/mi/ma/mimalloc) identifies `mimalloc` 0.1.52 and the
[registry index](https://index.crates.io/li/bm/libmimalloc-sys) `libmimalloc-sys` 0.1.49 as the
latest non-yanked stable releases on 2026-11-07. Both declare MIT, and the
[repository](https://github.com/purpleprotocol/mimalloc_rust) is not archived; its last push was
2026-06-30.

| Package | Compressed archive bytes | SHA-256 |
| --- | --- | --- |
| `mimalloc` 0.1.52 | 5,382 | `2d4139bb28d14ad1facf21d5eb8825051b326e172d216b39f6d31df53cc97862` |
| `libmimalloc-sys` 0.1.49 | 500,217 | `6a45a52f43e1c16f667ccfe4dd8c85b7f7c204fd5e3bf46c5b0db9a5c3c0b8e9` |

The vendored allocator is Microsoft's, under its own MIT copyright, so `xtask release notices` also
copies `c_src/mimalloc/v3/LICENSE` and fails if a later version moves it. The default features
select allocator v3. Version 2 was tried and held about twice the idle memory at the same speed.

[Scratch runtime evidence](scratch-runtime.md#throughput) rejected an allocator dependency because
a trial build doubled resident memory. Two findings reverse that. The memory came mostly from
transparent huge pages, not the allocator: with them disabled for the process through
`prctl(PR_SET_THP_DISABLE)`, idle resident memory is about 8 MiB. And the catalog thread then capped
all reads, which hid most of what musl's allocator cost; see the
[read path measurement](read-path-performance.md).

### Validation performed on 2026-11-07

- `cargo xtask dependencies check` at `2026-11-07T11:40:05Z` exited 0 with 120 `CURRENT` inputs, `mimalloc` among them; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.
- `bash sdk-tests/java/run.sh --self-check` matched the lockfile, compiled and passed `java-origin-guard`. `bash sdk-scorecard/java/run.sh build` matched its lockfile and compiled.
- `scripts/sdk-go.sh --with-java`, run through `scripts/with-test-tmpdir.sh`, exited 0: 88 Go tests passed, the V2 signing test that needs the HTTPS profile was skipped, and the Java HTTP scenario passed.
- The Java Testcontainers scenario passed against an image built from the SDK update alone, before it joined the read path changes.
- The Java scorecard probe, run alone against this source's gcs-mimic with the scorecard's TLS front, gRPC listener and test CA, passed all 70 cases, the same cases as the recorded `2026-10-31-2` run. The full scorecard was not run, so no results directory is added.
- `cargo test -p xtask --locked` passed 222 tests, including the check of the actual Maven pins.

## Image digest refresh: 2026-11-09T03:43:55Z

`cargo xtask dependencies update-images` found these images rebuilt under an unchanged version tag. The checks of the pull request that adopts them are the validation; this record does not establish a result by itself.

| Input | Previous | Proposed | Changed manifests |
| --- | --- | --- | --- |
| rust:1.99.1-slim-trixie | `sha256:7eab7ce19273ce785e0ca7578bdf7bc1fcbae621775a8197379a04c9f6e03cd5` | `sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7` | None on the declared platforms |

## Refresh: 2026-11-09 Go modules

The two module updates reported by the full check before the 0.16.0 release are adopted. Neither is a release input, and `cargo xtask dependencies check --scope release` passed without them.

| Input | Previous | Adopted | Manifest |
| --- | --- | --- | --- |
| golang.org/x/oauth2 | v0.37.0 | v0.38.0 (published 2026-11-06, revision `0f01e8215572819016fac21b005f5f32ba407798`) | `sdk-tests/go/go.mod` |
| golang.org/x/sys | v0.49.0 | v0.50.0 (published 2026-11-06, revision `00227f1d192842e243cba7763c1f9a1fcb1c4344`) | `go/sourceexport/go.mod` |

Both releases still require Go 1.26.0 and retract nothing, and their BSD-3-Clause LICENSE files are byte-identical to the previous releases. oauth2 v0.38.0 has one change, which prevents a `NewTicker` panic. x/sys v0.50.0 has ten changes: Windows system call and structure corrections, a `ppc64x` syscall fix, a `wasm32` CPU architecture, `IoctlGetUint64`, rejection of a short `SCM_CREDENTIALS` payload, Linux directory entries with zero inodes and a FreeBSD/386 `sendfile` count. `go get` and `go mod tidy` with Go 1.27.3 change no other requirement.

Indirect requirements and the `examples/go` and `sdk-scorecard/go` modules are not tracked by the freshness check, so they are unchanged here.

### Validation performed on 2026-11-09 for Go modules

- `cargo xtask dependencies check` at `2026-11-09T14:28:30Z` exited 0 with 120 `CURRENT` inputs; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.
- `go test -race ./...` in `go/sourceexport` passed.
- `just pre-push`, which runs the Go SDK suite, passed on the 0.16.0 release source.

## Refresh: 2026-11-10 SDK test inputs

The three updates reported by the full check before the 0.17.0 release are adopted. None is a release input, and `cargo xtask dependencies check --scope release` exited 0 before them.

| Input | Previous | Adopted | Manifest |
| --- | --- | --- | --- |
| org.codehaus.mojo:exec-maven-plugin | 3.6.4 | 3.7.0 | `sdk-tests/java/pom.xml`, `sdk-scorecard/java/pom.xml` |
| google-auth-library | 11.3.3 | 11.3.4 (published 2026-11-09, Apache-2.0, 785,192 bytes unpacked, Node.js >=22) | `sdk-tests/node/package.json` |
| google.golang.org/genproto | v0.0.0-20261104224025-d1e00e9f33ab | v0.0.0-20261110000943-09e21b237f2c (revision `09e21b237f2ce1c513f82bf67a7740af8d8f6e03`, Go 1.26.0) | `sdk-tests/go/go.mod` |

The genproto update also raises `cloud.google.com/go/iam` to v1.15.1 and `genproto/googleapis/api` and `rpc` to v0.0.0-20261104224025-d1e00e9f33ab as indirect requirements of the Go SDK suite. Inputs outside the freshness check, such as `examples/java`, are unchanged.

### Validation performed on 2026-11-10 for SDK test inputs

- `cargo xtask dependencies check` at `2026-11-10T05:01:50Z` exited 0 with 120 `CURRENT` inputs; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.
- `just check-sdk` passed all eight SDK suites.
- `bash sdk-scorecard/java/run.sh build` passed.
- `go mod verify` in `sdk-tests/go` reported all modules verified.

## Refresh: 2026-11-11

`just check-dependencies` exited 1 with five kinds of drift. Four are adopted; the .NET SDK is a new major release and is not.

| Input | Previous | Adopted | Change |
| --- | --- | --- | --- |
| prost, prost-types | 0.14.4 | 0.14.5 (published 2026-11-10, Apache-2.0, 34,590 and 50,257 compressed bytes, Rust 1.85) | `Cargo.toml`, `Cargo.lock`; prost-derive follows to 0.14.5 |
| Composer image | 2.11.1 `sha256:8de2184c…` | 2.11.2 `sha256:5bcb28b8d0edc4091125f8218f9d088f998bdfc843f8fbb9a4beb4dcd8625684` | `sdk-tests/php/run.sh`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh` |
| Go toolchain | go1.27.3 | go1.27.4 | `sdk-tests/go`, `go` and `go/sourceexport` modules |
| google.golang.org/api | v0.311.0 | v0.312.0 (published 2026-11-10, revision `be503e8963ac11ca328020a6a42316b00b3d8601`, Go 1.26.0) | `sdk-tests/go/go.mod`, `go/go.mod` |
| .NET SDK | 10.0.403 | Not adopted: 11.0.100 | `sdk-tests/dotnet/global.json`, `sdk-scorecard/dotnet/global.json` unchanged |

prost 0.14.5 is a patch release of the same official tokio-rs family; prost-build stays 0.14.4 because only tonic-prost-build requires it, and the freshness check covers direct dependencies. Composer 2.11.2 is a security release: its changelog fixes command execution and credential exposure through crafted lock files, writes outside the package directory through symlinked zip entries, and `Authorization` and `Cookie` headers resent on cross-origin redirects. The image still reports PHP 8.5.12, and its linux/amd64 and linux/arm64 manifests (`sha256:c4a7ecd0…`, `sha256:d76824a7…`) equal those behind `latest`, which differs only in its linux/riscv64 entry. API v0.312.0 lists regenerated Discovery clients only, and its BSD-3-Clause LICENSE is byte-identical to v0.311.0. It raises enterprise-certificate-proxy to v0.3.25 and golang.org/x/sync to v0.25.0 indirectly; in the `go` facade `go get` also raises golang.org/x/oauth2 to v0.38.0 and genproto/googleapis/rpc to v0.0.0-20261104224025-d1e00e9f33ab, the versions the SDK suite already uses.

.NET 11.0.100 was released on 2026-11-10 as the first SDK of the 11.0 channel (STS). Moving the two `global.json` pins, which disable roll-forward, across a major SDK version is a migration of the .NET suite and scorecard, not a refresh, so it is left for a deliberate change; no exception is recorded, and the full check keeps failing until it lands. The 10.0 channel's own latest SDK is 10.0.404, released the same day; adopting it alone would not make the check pass.

### Validation performed on 2026-11-11

- `cargo check --workspace --all-targets --locked` passed and `cargo test --locked --lib grpc` passed 169 tests after the prost update.
- `cargo test -p xtask --locked` passed, including the check of the actual pins against the snapshot.
- In the Composer 2.11.2 image, `composer --version` reported Composer 2.11.2 with PHP 8.5.12, and `composer validate` and `composer check-platform-reqs --lock` passed for `sdk-tests/php` and `sdk-scorecard/php`. The PHP SDK suite itself was not run.
- `go mod tidy`, `go mod verify` and `go vet ./...` passed in all three Go modules with Go 1.27.4, `go vet -tags integration ./...` passed in `go`, and `go test -race ./...` passed in `go/sourceexport`. The Go SDK suite against a server was not run.
- `cargo xtask dependencies check` at `2026-11-11T00:59:44Z` exited 1 with 121 `CURRENT` inputs; only the .NET SDK reported `UPDATE_AVAILABLE` in both .NET manifests, and fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.

### .NET SDK 11 migration

With the project owner's approval the .NET SDK 11.0.100 is adopted after all, in a separate change. `global.json` in `sdk-tests/dotnet`, `sdk-scorecard/dotnet` and `examples/dotnet` pins 11.0.100 with roll-forward still disabled, and CI keeps reading it through `actions/setup-dotnet`.

| Project | Target frameworks | Reason |
| --- | --- | --- |
| `sdk-tests/dotnet` | `net10.0` and `net11.0` | Keep proving the long-term-support runtime while also running on the newest one |
| `sdk-scorecard/dotnet`, `examples/dotnet` | `net11.0` | The runtime SDK 11.0.100 installs |

SDK 11 installs only the .NET 11 runtime, and `actions/setup-dotnet` installs SDKs only, so the .NET 10 runtime comes from the exact LTS SDK pinned in `sdk-tests/dotnet/.dotnet-lts-sdk-version`: 10.0.403, carrying runtime 10.0.14, the version already installed on the development host. The client-tools action installs it beside the `global.json` SDK. `sdk-tests/dotnet/run.sh` runs every mode, `--container` included, once per target framework, prints the runtime each run used, and fails if either run fails or runs on another major runtime; `scripts/test-dotnet-frameworks.sh` checks that with a stub `dotnet`. On `net11.0` the lockfiles omit Microsoft.Extensions.DependencyInjection.Abstractions and Microsoft.Extensions.Logging.Abstractions, which the .NET 11 shared framework supplies; direct pins are unchanged.

The freshness check now reads `TargetFrameworks`, checks the lock of every target framework, requires every target to run on a pinned runtime, and compares the LTS SDK pin with the latest SDK of its own supported LTS channel. That comparison reports 10.0.404, the 10.0 channel's 2026-11-10 security release with runtime 10.0.15. It is not adopted: installing it on the development host awaits the owner's approval, and no exception is recorded.

- `bash sdk-tests/dotnet/run.sh --self-check` printed `dotnet-runtime: .NET 10.0.14` and `.NET 11.0.0` with `dotnet-origin-guard: PASS` for each target.
- `scripts/sdk-go.sh --with-dotnet`, run through `scripts/with-test-tmpdir.sh`, exited 0: 90 Go tests passed and the V2 signing test that needs the HTTPS profile was skipped; the .NET suite printed `dotnet-http: resumable, metadata, generation, conditions, read, list PASS` on .NET 10.0.14 and .NET 11.0.0 and `PASS: .NET SDK suite on net10.0 and net11.0`.
- `bash sdk-scorecard/dotnet/run.sh build` built the net11.0 probe with 0 warnings and 0 errors. The scorecard itself was not run.
- `bash scripts/test-dotnet-frameworks.sh` and `cargo test -p xtask --locked` (221 tests) passed.
- `cargo xtask dependencies check` at `2026-11-11T01:44:36Z` exited 1 with 123 `CURRENT` lines, the .NET SDK `CURRENT` at 11.0.100 in both .NET manifests; only `.NET LTS SDK: UPDATE_AVAILABLE current=10.0.403 latest=10.0.404` remained, and fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.

### LTS .NET SDK 10.0.404

With the owner's approval of the host install, the LTS SDK pin moves from 10.0.403 to 10.0.404, the 10.0 channel's 2026-11-10 security release, which carries runtime 10.0.15. SDK 10.0.403 stays installed on the development host beside it; `global.json` keeps SDK 11.0.100.

- `scripts/sdk-go.sh --with-dotnet`, run through `scripts/with-test-tmpdir.sh`, exited 0: 90 Go tests passed and the HTTPS-only V2 signing test was skipped; the .NET suite printed `dotnet-runtime: .NET 10.0.15` and `dotnet-runtime: .NET 11.0.0`, each followed by `dotnet-http: resumable, metadata, generation, conditions, read, list PASS`, and `PASS: .NET SDK suite on net10.0 and net11.0`.
- `just check` exited 0.
- `cargo xtask dependencies check` at `2026-11-11T01:49:28Z` exited 0 with 124 `CURRENT` lines, among them `.NET SDK: CURRENT current=11.0.100 latest=11.0.100` in both .NET manifests and `.NET LTS SDK: CURRENT current=10.0.404 latest=10.0.404`; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.

### Go 1.27.4 in the remaining modules

The two Go modules outside daily detection also move to the go1.27.4 toolchain. `sdk-scorecard/go/go.mod` joins detection, like the .NET scorecard probe, so its requirements move to the versions the SDK suite already uses: IAM v1.15.1, OAuth2 v0.38.0, API v0.312.0 and genproto v0.0.0-20261110000943-09e21b237f2c. `go mod tidy` then marks OAuth2, genproto, gRPC and protobuf indirect, because no package of the module imports them, leaving IAM, Storage and API as its direct requirements, and raises oauth2adapt, enterprise-certificate-proxy, x/net, x/sync and genproto/googleapis/api and rpc. `examples/go` changes only its toolchain and stays outside detection, like `examples/dotnet`. CI keeps reading the Go version from `sdk-tests/go/go.mod`; no Dockerfile, script or workflow names a Go version directly.

- `go build` of the probe and of `./cmd/tls-front`, `go vet ./...` and `go test ./...` passed in `sdk-scorecard/go` with go1.27.4; `go build` and `go vet ./...` passed in `examples/go`, and `go mod verify` passed in both. Neither the scorecard nor the example was run against a server.
- `cargo test -p xtask --locked` passed every test binary (221, 11, 3 and 1 tests), including the declared-manifest checks that now require the scorecard module, its scope and its `go.sum` in the snapshot.
- `cargo xtask dependencies check` at `2026-11-11T02:20:01Z` exited 0 with 129 `CURRENT` lines, the Go toolchain `CURRENT` at 1.27.4 in all four checked Go modules; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.

### rusqlite 0.42.0

The 2026-11-11 refresh adopts rusqlite 0.42.0 and its required
libsqlite3-sys 0.40.0. Only those two package records change in Cargo.lock;
application code, SQL, catalog schema and feature statuses are unchanged.
There is no new direct dependency or additional enabled feature.

The official [Cargo index](https://index.crates.io/ru/sq/rusqlite) selected
0.42.0 as the highest numeric non-yanked stable release at
`2026-11-11T08:43:45Z`. The [publisher release](https://github.com/rusqlite/rusqlite/releases/tag/v0.42.0)
was published at `2026-11-11T06:47:37Z`; both archives record source revision
`812d63147ebea21c9c3de4db9e556f2e4e9f8161`. The publisher repository remains
unarchived, with its last push at `2026-11-11T06:47:36Z`.
Official downloaded archives match both index checksums and Cargo's cached archives.

| Package | Previous | Adopted | License | Compressed bytes | Declared Rust | SHA-256 |
| --- | --- | --- | --- | --- | --- | --- |
| rusqlite | 0.41.1 | 0.42.0 | MIT | 184,670 | 1.89.0 | `a4edff0039f148731aee2fd80f76dbfeb12d204ab3d1c544838d34e02151049b` |
| libsqlite3-sys | 0.39.1 | 0.40.0 | MIT | 2,759,453 | 1.88.0 | `b06e69070b7e12262b0cd90832f0a7396f142a2b330181255562decf9f0c6215` |

Sources: [rusqlite archive](https://static.crates.io/crates/rusqlite/rusqlite-0.42.0.crate),
[binding index](https://index.crates.io/li/bs/libsqlite3-sys),
[binding archive](https://static.crates.io/crates/libsqlite3-sys/libsqlite3-sys-0.40.0.crate).
Both distributed manifests retain edition 2024 and fit the pinned Rust 1.99.1.
Sizes describe source archives, not binary growth or runtime memory.

#### Source compatibility comparison

Comparing the previous and adopted distributed `Cargo.toml.orig` files shows
unchanged definitions for the three enabled features: `bundled` selects the
bundled C library and `modern_sqlite` (prebuilt bundled bindings), `cache`
selects hashlink, and `fallible_uint` enables checked unsigned integer
conversions without adding a dependency. `src/cache.rs`,
`src/types/to_sql.rs` and `src/types/from_sql.rs` are byte-identical between
rusqlite 0.41.1 and 0.42.0. Unsigned writes still reject values above
`i64::MAX`, and unsigned reads still reject negative integers.
`cargo tree --locked --offline -e features -i rusqlite` confirms the same
three explicit features, implied `modern_sqlite` and hashlink, with defaults disabled.

Between libsqlite3-sys 0.39.1 and 0.40.0, the SQLite amalgamation, header,
prebuilt bundled bindings and complete `build.rs` are byte-identical:

| File | SHA-256 in both releases |
| --- | --- |
| `sqlite3/sqlite3.c` | `0c657666d819f261cc4007526ad57e1669de9949df7a8ea847aa284a2bf0ee52` |
| `sqlite3/sqlite3.h` | `d6c84557261893439b341d2e6c35187ae3ea24fbfd843ad94616f72d89242b8c` |
| `sqlite3/bindgen_bundled_version.rs` | `a25057a06d8cb5053a61c8f0ff746cc3d81b3bd778fbd3199ba12c8a6ee2945d` |
| `build.rs` | `769b31370a41aa722e1d5a530012432c985bb142eab34d095481ffd1a3436e1b` |

SQLite remains **3.54.1**, source ID
`2026-10-16 14:45:20 555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76`.
The unchanged build retains `SQLITE_THREADSAFE=1`, API armor and default foreign
keys, along with the same extension and platform flags. No synchronization or
durability setting changes. Existing catalog tests cover WAL, synchronous FULL,
foreign keys, bounded caches, disabled mmap, busy timeout and checked SQL values.

The release repairs callback ownership and allocation failure handling, extends
SQLCipher support and adds `RawValue`. Session, function, collation and SQLCipher
features remain disabled; the application does not adopt the new type. No API
migration is required. Both packaged MIT license texts remain byte-identical
(SHA-256 `c10c1f27337546471e5f7e4e97fdd398b35b9d4e126115dcd22de8d8e65abf6f`),
as does SQLite's public-domain notice. Release packaging discovers the resolved
crate versions and copies these notices automatically; there is no rusqlite
version-specific notice exception to update.

#### Freshness result

`cargo xtask dependencies check` at `2026-11-11T08:46:02Z` exited 0 with
129 `CURRENT` lines, zero updates and zero check errors. The following relevant
lines are verbatim; the pinned migration reference is intentionally not an
updatable dependency, and the Composer informational difference concerns only
an undeclared platform:

```text
rusqlite: CURRENT current=0.42.0 latest=0.42.0
docker library/composer:latest: CURRENT on declared platforms linux/amd64, linux/arm64
INFO: latest differs only on linux/riscv64
github.com/fsouza/fake-gcs-server: PINNED_REFERENCE current=v1.56.1 latest=v1.56.1; migration contract is revision 896ece51e49eed0946089f3089f6343855c0d106
```

#### Validation performed for rusqlite 0.42.0

| Command/check | Result |
| --- | --- |
| `cargo update -p rusqlite --precise 0.42.0 --offline` | PASS: only rusqlite and libsqlite3-sys change |
| `cargo check --locked --tests` | PASS |
| `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` | PASS |
| `cargo xtask lint` | PASS: 0 new production violations; 0 ratcheted findings |
| `cargo test --locked --lib` | PASS with local socket/watch permissions: 2,042 passed, 0 failed, 0 ignored |
| `cargo test --locked --test it_import_seed` | PASS: 94 passed, 0 failed, 0 ignored |
| Native `cargo xtask release prepare aarch64-apple-darwin target/debug/gcs-mimic <output>` | PASS: generated notices include rusqlite 0.42.0 and libsqlite3-sys 0.40.0 MIT texts and SQLite's public-domain text |
| `npx --yes markdownlint-cli2 docs/en/dependency-policy.md docs/en/development.md docs/en/evidence/dependency-refresh.md` | PASS: 0 issues |
| `cargo xtask dependencies check` | PASS: exit 0, 129 CURRENT lines; verbatim relevant output above |

The import/seed target includes
`every_supported_release_has_a_fixture` and
`supported_release_data_directories_upgrade_without_changing_resources`.
It opens the fixtures from releases 0.8.0 through 0.17.1, compares metadata and
object bytes through HTTP, and reopens each upgraded directory a second time.
The native notice check packages a debug binary only; it is not a release build
or publication. `<output>` stands for an external temporary directory.

The initial sandbox library run exited 101 with
`test result: FAILED. 1824 passed; 218 failed; 0 ignored; 0 measured; 0 filtered out; finished in 233.97s`;
local socket creation reported
`Os { code: 1, kind: PermissionDenied, message: "Operation not permitted" }`
and native observation was unavailable. The same command was then rerun once
with those local permissions, producing the passing result above without source
or test changes. The initial network-limited freshness and Markdown checks also
failed on DNS resolution; their authorized network runs passed.

After rebasing onto `371c8e5a`, the type check, workspace Clippy, production lint
and all 94 import/seed integration tests passed again. The 2,042-test library
result precedes that rebase; it was not repeated because the integrated CLI
changes do not alter the adopted dependency graph or storage implementation.

The full test suite, SDK suites, container builds, Linux/Windows
runtime checks, benchmarks and remote CI were not run. Final combined validation
belongs to integration. No feature-ledger or generated-matrix change is required;
Japanese companion guides contain no corresponding version sentence to update.

## Refresh: 2026-11-12

The v0.19.0 tag publication ([run 43126574525](https://github.com/shiroemons/gcs-mimic/actions/runs/43126574525)) stopped in `validate`, before any job that publishes: the release-scoped check reported `docker moby/buildkit:latest: UPDATE_AVAILABLE on linux/amd64, linux/arm64`. BuildKit v0.35.0 had been released at `2026-11-11T20:12:10Z`, after the v0.19.0 dry run. BuildKit is a release input, so it is adopted before the release.

| Input | Previous | Adopted | Change |
| --- | --- | --- | --- |
| moby/buildkit | v0.34.2 `sha256:c5f8862f52499773af85bc07695b2379ef08e8002352b0df2c4864c91d78dabe` | v0.35.0 `sha256:aa632b921ef07411d2cb77292cd34213d4f7b384001d6fceef1e1f25bf9752bb` | Built-in Dockerfile frontend 1.29.0, retries for HTTP sources, refreshed registry credentials, and fixes for races in build progress, cache access, provenance and exporters |

BuildKit v0.35.0 platform digests are `sha256:a521fc1fd903a46c611c733dd692548512232fba2e0386d6055846a903d05a71` (linux/amd64) and `sha256:7dc61a9fab7c7f5a50b1cdbbefa4180829e68c6c0172206eb54ad934de097ddf` (linux/arm64), and `latest` resolves to the same index. The [release notes](https://github.com/moby/buildkit/releases/tag/v0.35.0) list no removed option and no change to the attestation formats. The release `Dockerfile` names its frontend by the pinned `docker/dockerfile:1` digest, so the built-in frontend update does not change how it is parsed. Dockerfile frontend 1.29.0 was released at the same time, but `docker/dockerfile:1` still resolved to the pinned digest in the checks below.

The same full check reports development-only updates, which are not adopted in this change:

| Input | Current | Latest | Where |
| --- | --- | --- | --- |
| google.golang.org/api | v0.312.0 | v0.313.0 | Three of the four checked Go modules |
| google-cloud-auth | 1.18.0 | 1.19.0 | `sdk-tests/rust`, `sdk-scorecard/rust` |
| google-cloud-storage (Rust) | 1.21.0 | 1.22.0 | `sdk-tests/rust`, `sdk-scorecard/rust` |
| google-cloud-wkt | 1.10.0 | 1.11.0 | `sdk-scorecard/rust` |
| node:24-trixie-slim | `sha256:0820eaa8…` | `sha256:462ec7f2…` on linux/amd64 | Moving tag; the pinned `node:24.22.2-trixie-slim` stays `CURRENT` |

Under the [release-scope rule](../dependency-policy.md#ci-lanes) they do not block publishing artifacts that do not contain them. They stay visible in the daily check until they are adopted or recorded as exceptions; no exception is recorded.

### Validation performed on 2026-11-12

- `cargo test -p xtask --locked` passed every test binary (221, 11, 3 and 1 tests), including the check of the actual pins against the snapshot.
- `cargo xtask dependencies check --scope release` at `2026-11-12T00:28:24Z` exited 0 with 41 `CURRENT` lines, among them `docker moby/buildkit:v0.35.0: CURRENT` and `docker moby/buildkit:latest: CURRENT`, both at `sha256:aa632b921ef07411d2cb77292cd34213d4f7b384001d6fceef1e1f25bf9752bb`.
- `cargo xtask dependencies check` at `2026-11-12T00:26:46Z` exited 1 with 120 `CURRENT` lines; every `UPDATE_AVAILABLE` line names one of the development-only inputs above, and fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`.
- On macOS (Apple Silicon), a `docker-container` Buildx builder started from the adopted pinned image reported `BuildKit version: v0.35.0`. With it, the release `Dockerfile` at the v0.19.0 source built for linux/arm64 with `--load`, and `bash scripts/smoke-containers.sh --image <image> linux/arm64` printed seven `PASS` lines, the strict local recipe and the full application example included. The same build exported as OCI with `--provenance=mode=max` and the pinned SBOM generator passed the checks `scripts/container-release.sh` applies to a pushed platform index: one linux/arm64 manifest plus its attestation manifest, an `SPDX-2.3` SBOM, and SLSA v1 provenance whose `buildType` is the BuildKit attestation definitions document. linux/amd64 was not built with v0.35.0 locally; the GHCR workflow builds it natively.

### Development-only updates adopted

The development-only updates listed above are adopted later the same day. While they were being verified, RubyGems published Ruby `google-cloud-storage` 1.62.2 at `2026-11-12T01:44:25Z`, and the next full check reported it in both Ruby manifests, so it is adopted too.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| google.golang.org/api | v0.312.0 | v0.313.0 (published 2026-11-11, revision `bfc6507921ffcc3a1b3971105b621e441ecf9fa0`, Go 1.26.0, 52,749,023-byte module zip) | `go`, `sdk-scorecard/go`, `sdk-tests/go` |
| google-cloud-storage (Rust) | 1.21.0 | 1.22.0 (538,861 bytes, Rust 1.91.0) | `sdk-tests/rust`, `sdk-scorecard/rust`, `examples/rust` |
| google-cloud-auth | 1.18.0 | 1.19.0 (193,915 bytes) | the same three Rust manifests |
| google-cloud-wkt | 1.10.0 | 1.11.0 (113,973 bytes) | `sdk-scorecard/rust`; resolved transitively in the other two |
| node:24-trixie-slim selector | `node:24.22.2-trixie-slim` | `node:24.22.3-trixie-slim` `sha256:af02d57b57719b9657a45199a79264a9437940cd55b3c7b3fc99615654f124a0` | `scripts/strict-recipe-browser.sh` |
| google-cloud-storage (Ruby) | 1.62.1 | 1.62.2 (`sha256:4605fe7946575a0df5ce9809324b966a49c153cf305ce6e592e432219ff0bfa2`) | `sdk-tests/ruby`, `sdk-tests/ruby/active_storage`, `sdk-scorecard/ruby`, `examples/ruby` |

API v0.313.0 lists regenerated Discovery clients only, its BSD-3-Clause LICENSE is byte-identical to v0.312.0, and `go mod tidy` changes no other requirement. The Rust crates come from the 2026-11-11 google-cloud-rust release: Storage accepts `Into<Bytes>` in appendable writes, adds parallel-upload request types, rejects an excess persisted size and fails bidi reads on an unexpected server OK; auth and wkt carry fixes. Cargo also moves google-cloud-gax-internal to 0.7.22 and google-cloud-lro to 1.12.0 in each lockfile. Storage 1.22.0 still has no public API for bucket notifications, HMAC keys, the project service account or V2 signed URLs, and its client builder options match 1.21.0, so it still builds its own reqwest client; the scorecard reasons keep their wording with the new version. Node 24.22.3 is the 2026-11-11 security release (HTTP/2 and TLS fixes); its image names the same `20261104T212339Z` Debian snapshot, so the pinned Chromium install is unchanged. Ruby 1.62.2 differs from 1.62.1 only in `version.rb`, the changelog and one comment in `bucket.rb`, with the same gemspec dependencies; a conservative `bundle lock --update google-cloud-storage --conservative` changes no other gem in the four lockfiles.

#### Validation performed for the development-only updates

- `just check-sdk` exited 0 with the new Go and Rust inputs: the Go suite, `official-rust-http` and `arrow-object-store` passed, as did the Ruby, Node.js, Python, PHP, Java and .NET suites.
- After the Ruby update, `bash scripts/sdk-go.sh --with-ruby`, run through `scripts/with-test-tmpdir.sh`, exited 0 and printed `Ruby 4.0.9; google-cloud-storage 1.62.2`.
- `just check-active-storage-strict` exited 0 with `10 PASS, 0 FAIL`. `just check-active-storage` exited 1 with the documented default-authentication result, `1 PASS, 6 PASS_WITH_WORKAROUND, 1 FAIL`, and its storage.yml recipe printed `11 PASS, 0 FAIL` and a passing production case.
- `GCSM_IMAGE=ghcr.io/shiroemons/gcs-mimic:0.19.0 bash scripts/strict-recipe-browser.sh` printed `PASS: strict local recipe browser check completed` with Node 24.22.3.
- `cargo clippy --locked --all-targets -- -D warnings` passed in `sdk-scorecard/rust` and `examples/rust`; `go vet ./...` and `go build ./...` passed in `sdk-scorecard/go` and `examples/go`, and `go test ./...` passed in `sdk-scorecard/go`. The scorecard itself was not run.
- `cargo xtask dependencies check` at `2026-11-12T02:18:23Z` exited 0 with 129 `CURRENT` lines; fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE`, and Composer `latest` differed only on linux/riscv64. The release-scoped check exited 0 with 41 `CURRENT` lines.

## Rust 1.100.0

Rust 1.100.0 was released on 2026-11-12 ([announcement](https://blog.rust-lang.org/2026/11/12/Rust-1.100.0/)). The official stable channel manifest, dated 2026-11-12, names `1.100.0 (0ef1bc386 2026-11-09)`. No new edition was released, so the crates stay on edition 2024.

| Input | Previous | Adopted |
| --- | --- | --- |
| Toolchain (`rust-toolchain.toml`) | 1.99.1 | 1.100.0, with rustfmt and clippy |
| `rust-version` of the application, `sdk-tests/rust`, `sdk-scorecard/rust` and `examples/rust` | 1.99.1 | 1.100.0 |
| Build image `rust:<version>-slim-trixie` (`Dockerfile`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh`) | 1.99.1, index `sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7` | 1.100.0, index `sha256:e9d95b74296f7126a83ae3d041aeaba1ff4c478f13abc5cc034fcf7c131c3d4a`; linux/amd64 `sha256:4b68057dc8c103af4fa66b5cd29f21b18afec79fadfcd8fb91e295e939f0690c`, linux/arm64 `sha256:11acfd0f07018a7c60d33b5e95618275feb39e465c4fbc9a73b438b1ee1e43ce` |
| musl guard in `xtask/src/release.rs` | `rustc 1.99.1` | `rustc 1.100.0` |

### Inputs reviewed

- Both platform images of the new tag are also those of `slim-trixie`, report `rustc 1.100.0 (0ef1bc386 2026-11-09)` and `cargo 1.100.0 (3acc79c0c 2026-11-05)`, and record the Debian snapshot `20261104T212339Z`, so the musl and socat pins stay the same.
- `src/ci/docker/scripts/musl.sh` sets `MUSL=musl-1.2.5` at both the `1.99.1` and the `1.100.0` tags of rust-lang/rust. The bundled musl source archive and notices therefore stay the same, and only the toolchain guard advances.
- Clippy 1.100.0 found four clones in test code whose originals were not used again (`redundant_clone`, which the project already denies); they are removed. Production code needed no change, and the production lint gate reports no new or ratcheted finding.
- `sdk-tests/rust/run.sh` and `examples/rust/run.sh` built with whatever `RUSTUP_TOOLCHAIN` the caller set, unlike the other builds, which drop it so that `rust-toolchain.toml` decides. A global override of 1.99.1 made the Rust SDK suite fail against the new `rust-version`; both runners now drop the variable.

### Validation performed

| Command or check | Result |
| --- | --- |
| `cargo clippy --locked --workspace --all-targets` | PASS after the clone removals |
| `cargo xtask lint` | PASS: 0 new production violations, 0 ratcheted findings |
| `just pre-push`, Rust and shell checks | PASS in 11m58s: 3423 Rust tests in 16 binaries, 0 failed, 1 ignored; formatting, Clippy and the production lint gate on the host and on `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl`; documentation and script checks |
| `just check-sdk` | PASS: Go, Ruby, Node.js, Python, PHP, Java, .NET (net10.0 and net11.0) and Rust; the Rust suite built with 1.100.0 and `official-rust-http` and `arrow-object-store` passed. Skipped by their own conditions: Go V2 RSA signing and two Node.js cases need HTTPS, and one Node.js case runs in the strict profile only |
| `just check-containers` | PASS: `linux/amd64` and `linux/arm64` images built from the new build image, and each passed all seven smoke checks |
| `cargo clippy --locked --all-targets -- -D warnings` in `sdk-tests/rust`, `sdk-scorecard/rust` and `examples/rust` | PASS |
| `cargo test --locked -p xtask` | PASS: 236 tests |
| `cargo xtask dependencies check` at `2026-11-13T00:24:39Z` | Exit 1 with 121 `CURRENT` lines. `rust` and both Rust image tags are `CURRENT`; `slim-trixie` differs from the pinned index only on linux/riscv64 |
| `cargo xtask dependencies check --scope release` at `2026-11-13T00:25:58Z` | Exit 1 with 39 `CURRENT` lines |

Both checks still report updates that this refresh does not adopt: the release inputs prost and prost-types 0.14.5 → 0.14.6, and the development-only google.golang.org/api v0.313.0 → v0.314.0 in three Go modules and @google-cloud/storage 8.4.0 → 9.0.0, a major release, in three npm manifests. No exception is recorded.

`just pre-push` first stopped in the Rust SDK suite, because the global toolchain override described above selected 1.99.1; after the runner fix, `just check-sdk` and `just check-containers` were rerun separately rather than as one `just pre-push`. The `examples/rust` program was not run against a server, and the release builds of the eight native archives run only on a release tag.

## prost 0.14.6

The release-scoped check after the Rust update still reported prost and prost-types 0.14.6, released on 2026-11-12, and a tag publication runs that check. [v0.14.6](https://github.com/tokio-rs/prost/releases/tag/v0.14.6) contains one change: decoding rejects a map field with a wire type other than length-delimited. gcs-mimic decodes Storage v2 and v1 requests with prost, so the fix applies to client input.

| Input | Previous | Adopted |
| --- | --- | --- |
| prost | 0.14.5 | 0.14.6 (`3ef0b569d1d907ab3a28596aee62cf1f61dacb0529a4bedcd8e7460e2d5228b4`, 34,593 bytes) |
| prost-types | 0.14.5 | 0.14.6 (`f29a7c4c7a84cef41a53d338a2d10d4f1b043ea5c3dde26db22ee2c9c1b1c75b`, 50,256 bytes) |
| prost-derive (transitive) | 0.14.5 | 0.14.6 (`1ad9c5423459fa2f729b8d9235fab810aa29628b171467744fc86d21460ad70d`) |

All three keep the Apache-2.0 license and declare Rust 1.85. `cargo update` changed no other package.

| Command or check | Result |
| --- | --- |
| `cargo clippy --locked --workspace --all-targets` | PASS |
| `bash scripts/test-grpc-codegen.sh` | PASS: the generated code still matches, and changed protos and stale output are rejected |
| `cargo test --locked --lib grpc` | PASS: 171 tests |
| `cargo xtask dependencies check --scope release` at `2026-11-13T01:10:47Z` | Exit 0 with 41 `CURRENT` lines |
| `cargo xtask dependencies check` at `2026-11-13T01:11:14Z` | Exit 1 with 123 `CURRENT` lines; only google.golang.org/api v0.314.0 in three Go modules and @google-cloud/storage 9.0.0 in three npm manifests remain, both development-only |

The complete gates for the release source are recorded with the 0.20.0 release.

## Node.js Storage 9.0.0

The full check after the 0.20.0 release still reported two development-only updates: google.golang.org/api v0.313.0 → v0.314.0 in three Go modules and `@google-cloud/storage` 8.4.0 → 9.0.0, a major release, in three npm manifests. Both are adopted. The Node.js SDK suite now runs every stage with 9.0.0 and with 8.4.0, so gcs-mimic keeps both major lines working.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| google.golang.org/api | v0.313.0 | v0.314.0 (published 2026-11-12, revision `f66baba1fd76977b8c782563f8ee3e8d1a86fbb1`, Go 1.26.0, 52,755,419-byte module zip) | `go`, `sdk-scorecard/go`, `sdk-tests/go` |
| `@google-cloud/storage` | 8.4.0 | 9.0.0 (published 2026-11-12, `sha512-fjUzqzbxgkItIjEFjs/j/NrjQ9RZ3yWhMqmOdJB4AjdMu03vvpa88RvJEkZ5cjvSZAF+cBNCovw3fmERarOHFA==`, 1,633,490 bytes unpacked, Node.js >=22) | `sdk-tests/node`, `sdk-scorecard/node`, `sdk-tests/testcontainers/node` |
| `@google-cloud/storage` 8.x line | — | 8.4.0, in the new `sdk-tests/node/storage-8` manifest and lockfile | `GCSM_NODE_STORAGE=8` runs of the Node.js suite |
| `google-auth-library` (direct edge) | transitive | 11.3.4, already resolved | `sdk-scorecard/node`, `sdk-tests/testcontainers/node`, `examples/node` |

API v0.314.0 lists regenerated Discovery clients only, its BSD-3-Clause LICENSE is byte-identical to v0.313.0, and `go mod tidy` changes no other requirement.

[Storage 9.0.0](https://github.com/googleapis/google-cloud-node/releases/tag/storage-v9.0.0) replaces teeny-request with gaxios 8, returns WHATWG `Headers`, replaces `ApiError` with `GaxiosError` and moves low-level request options to gaxios names. Its lockfiles drop teeny-request, retry-request, `@google-cloud/projectify`, html-entities, abort-controller, event-target-shim, http-proxy-agent, stream-events, stubs and two nested gaxios 7 copies, and add no package. `examples/node` stays on 8.4.0 while it targets the published 0.20.0 image, which answers 400 to the parameters described below.

### Behavior changes found

| 9.0.0 behavior | Effect on gcs-mimic | Resolution |
| --- | --- | --- |
| Every JSON request goes through the auth client, even for a custom `apiEndpoint` without `useAuthWithCustomEndpoint` | An anonymous `Storage` fails with `Could not load the default credentials`; with `credentials`, the SDK first exchanges the key at `oauth2.googleapis.com`, which the scorecard's socket guard stopped | Anonymous clients pass `authClient: new PassThroughClient()` from google-auth-library, which also works on 8.x. The scorecard signs with a separate client that sends no request. The user guides show the same setup |
| `File#delete` sends `responseType=text` and the source of its `validateStatus` function as query parameters | objects.delete answered 400 `Unknown query parameter` | Recorded against Cloud Storage: case `obj-delete-undeclared-query` deleted the object with them and with `projection=noAcl`. objects.delete now ignores undeclared parameters in both profiles; fake-gcs-server v1.56.1 reads only `generation` there |
| `Bucket#getFiles` sends `autoPaginate` | objects.list answered 400 | Recorded: case `obj-list-undeclared-query` listed the objects with `autoPaginate=false` and `unknown=value`. objects.list now ignores undeclared parameters in both profiles |
| A `userProject` given to `storage.bucket()` is not sent on `getFiles` | The fail-fast case got 200 instead of the expected 400 | The case passes `userProject` per call |
| `getFiles` returns the HTTP response as its third value, with the listing under `data` | The scorecard read `prefixes` from the wrong object | The probe reads `data` when present |

Recognized but unsupported standard parameters such as `userProject` are still rejected on both methods, and the other object methods keep the 400 for an undeclared name (SPEC-JSON-UNKNOWN-QUERY-OBJECTS stays open for them).

### Cloud Storage runs

Both cases were recorded with `cargo xtask differential run --filter <case> --record` against a disposable `us-central1` STANDARD bucket with soft delete off, which the harness deleted after the case; 15 and 12 requests reached the live service, with no 429 retry, and `cargo xtask differential sweep` found no leftover bucket. The recordings were merged into `compatibility/differential/reference/gcs.json`.

A probe also ran the SDK itself against Cloud Storage with both lines, in its own disposable bucket, which it deleted:

| Step | 9.0.0 | 8.4.0 |
| --- | --- | --- |
| `file.delete()` | Succeeded; query `responseType=text&validateStatus=...`; object gone | Succeeded; no query |
| `storage.bucket(name, {userProject}).getFiles()` | Succeeded; no `userProject` sent | Succeeded; `userProject` sent |
| `bucket.getFiles({userProject})` | Succeeded; `userProject` sent | Succeeded; `userProject` sent |

### Validation performed on 2026-11-13

| Command or check | Result |
| --- | --- |
| `cargo xtask differential run --reference compatibility/differential/reference/gcs.json` | All 75 cases match, including the two new ones |
| `bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-node` | Go suite PASS with API v0.314.0; Node.js self-check 7, migration 2, permissive 22 (2 skipped) and strict 26 (1 skipped) PASS on 9.0.0 and on 8.4.0 |
| Node.js scorecard probe against a local permissive server | 51 of 51 PASS with 9.0.0 |
| `examples/node/run.sh` against a local server | PASS with 8.4.0 and `PassThroughClient` |
| `cargo test --locked --lib json::`; `cargo test --locked --test it_protocol wire_parity` | 139 and 17 PASS |
| `cargo test --locked -p xtask` | PASS, including the major-line selection |
| `go test -race -count=1 ./fakestorage` in `go`; `go vet`, `go build` and `go test` in `sdk-scorecard/go`; `go vet` in `sdk-tests/go` | PASS |
| `cargo xtask dependencies check` at `2026-11-13T03:18:27Z` | Exit 0 with 132 `CURRENT` lines; `npm:@google-cloud/storage (sdk-tests/node/storage-8/package.json, major 8): CURRENT current=8.4.0 latest=8.4.0` |
| `cargo xtask dependencies check --scope release` at `2026-11-13T03:19:15Z` | Exit 0 with 41 `CURRENT` lines |
| `just pre-push` on the final source | PASS in 16m14s: 16 Rust test binaries and doctests, Clippy and the production lint gate on the host and the three cross targets, documentation checks; all eight SDK suites, the Node.js suite on 9.0.0 and 8.4.0; both container architectures with seven smoke checks each |
| `GCSM_SDK_COMPAT_PROFILE=fake-gcs-server bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-node` | PASS: the Go suite and the same Node.js counts on both lines |
| `node scenario.mjs` in `sdk-tests/testcontainers/node` with the arm64 image `just pre-push` built | PASS with 9.0.0: start, health, mapped Location, resumable upload, bytes and cleanup |

Three integration tests asserted the old 400 for an undeclared name on objects.delete or objects.list. They now expect the recorded success for those methods and keep the 400 for object GET and PATCH; the unsupported-request case that deleted with `projection=noAcl` now deletes with `userProject`, which is still rejected with `badRequest` and leaves the object unchanged.

## Refresh: 2026-11-14

The scheduled freshness check on 2026-11-14 ([run 43585836427](https://github.com/shiroemons/gcs-mimic/actions/runs/43585836427)) exited 1 with two development-only updates. Both are adopted.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| google.golang.org/api | v0.314.0 | v0.315.0 (published 2026-11-13, revision `e57561c6cb4ee7f6f9ec9a9008bf4c7a0c1ef2e4`, Go 1.26.0, 52,768,719-byte module zip) | `go`, `sdk-scorecard/go`, `sdk-tests/go` |
| com.google.auth:google-auth-library-oauth2-http | 1.57.0 | 1.58.0 (published 2026-11-13, jar of **397,393 bytes**) | `sdk-scorecard/java` only |

[API v0.315.0](https://github.com/googleapis/google-api-go-client/releases/tag/v0.315.0) lists regenerated Discovery clients and one fix, an ES256 signature length check in the `idtoken` package, which none of the three modules imports. Its go.mod and BSD-3-Clause LICENSE are byte-identical to v0.314.0, and `go mod tidy` changes no other requirement.

The Java scorecard pins google-auth-library-oauth2-http for offline RSA signing. 1.58.0 is one release ahead of the 1.57.0 that google-cloud-storage 2.78.0 resolves. The regenerated `dependencies.lock` changes only that line: google-auth-library-credentials stays at the SDK's 1.57.0, and the newer Guava, api-common and jspecify that the 1.58.0 parent POM names do not replace the versions the SDK graph selects. The Java SDK suite does not pin the library and still resolves 1.57.0 through the SDK.

### Validation performed on 2026-11-14

| Command or check | Result |
| --- | --- |
| `bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh` | Go suite PASS with API v0.315.0: 92 tests passed; `TestV2RSASignedTransfers` skipped because it needs HTTPS |
| `go test -race -count=1 ./fakestorage` in `go`; `go vet`, `go build` and `go test` in `sdk-scorecard/go`; `go vet` in `sdk-tests/go` | PASS |
| `bash sdk-scorecard/java/run.sh build` | PASS: the resolved graph matches `dependencies.lock`, and the classpath holds google-auth-library-oauth2-http 1.58.0 and google-auth-library-credentials 1.57.0 |
| Go and Java scorecard probes against a local permissive debug build behind the scorecard TLS front | Go 57 of 57 and Java 70 of 70 PASS, the same as the 2026-11-12 results |
| `cargo test -p xtask --locked` | PASS: 234, 13, 3 and 1 tests, including the check of the actual pins against the snapshot |
| `cargo xtask dependencies check` at `2026-11-14T14:01:53Z` | Exit 0 with 132 `CURRENT` lines; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE`, and Composer `latest` and Rust `slim-trixie` differ only on linux/riscv64 |
| `cargo xtask dependencies check --scope release` at `2026-11-14T14:01:26Z` | Exit 0 with 41 `CURRENT` lines |

## Refresh: 2026-11-15

The scheduled freshness check on 2026-11-15 ([run 43706923390](https://github.com/shiroemons/gcs-mimic/actions/runs/43706923390)) exited 1 with one release input, `rusqlite: UPDATE_AVAILABLE current=0.42.0 latest=0.43.0`. It is adopted.

### rusqlite 0.43.0

The refresh adopts rusqlite 0.43.0. Only its package record changes in
Cargo.lock; libsqlite3-sys stays 0.40.0, and no dependency or enabled feature
is added. Application code, SQL, catalog schema and feature statuses are
unchanged.

The official [Cargo index](https://index.crates.io/ru/sq/rusqlite) selected
0.43.0 as the highest non-yanked stable release at `2026-11-15T12:22:15Z`,
with libsqlite3-sys 0.40.0 still the latest binding. The
[publisher release](https://github.com/rusqlite/rusqlite/releases/tag/v0.43.0)
was published at `2026-11-15T09:45:02Z`; the tag and the archive's
`.cargo_vcs_info.json` both record revision
`43326c07c018323d9c0ed0b7cd68c35f5b9a3c28`. The publisher repository remains
unarchived, with its last push at `2026-11-15T09:45:02Z`. The downloaded
[archive](https://static.crates.io/crates/rusqlite/rusqlite-0.43.0.crate)
matches the index checksum and Cargo's cached archive.

| Package | Previous | Adopted | License | Compressed bytes | Declared Rust | SHA-256 |
| --- | --- | --- | --- | --- | --- | --- |
| rusqlite | 0.42.0 | 0.43.0 | MIT | 184,812 | 1.89.0 | `f172c4812a19b26d1c23cdb0070e69db335503dfa378b910eb857386e5b8beba` |

#### Upstream changes

The release notes list five changes:

| Change | Effect on gcs-mimic |
| --- | --- |
| Preparing empty or comment-only SQL fails with the new `Error::Empty` ([#1956](https://github.com/rusqlite/rusqlite/pull/1956)) | None. Production code prepares only static statements, which `text::format_sql` keeps from being built at run time, and none is empty. `execute_batch`, which runs the catalog schema, still skips empty and comment-only parts. |
| Use-after-free fixes in `ChangesetIter::start_strm`, `Connection::column_metadata` and `Filter::in_values` | None. The `session`, `column_metadata` and `vtab` features stay disabled. |
| `time::OffsetDateTime` panicked on TEXT shorter than 8 characters | None. The `time` feature stays disabled. |

Comparing the distributed sources of 0.42.0 and 0.43.0, the `[features]`
table of `Cargo.toml.orig` and every dependency are unchanged, as are
`src/types/to_sql.rs` and `src/types/from_sql.rs`, so `fallible_uint` still
rejects unsigned writes above `i64::MAX` and negative unsigned reads. In
`src/cache.rs` only the branch that returned an empty statement to the cache
is gone, because `prepare_cached` now fails for empty SQL first. The packaged
MIT text keeps SHA-256
`c10c1f27337546471e5f7e4e97fdd398b35b9d4e126115dcd22de8d8e65abf6f`. The SQLite
amalgamation, build options and durability settings come from the unchanged
libsqlite3-sys 0.40.0, so SQLite remains 3.54.1.

### Validation performed on 2026-11-15

| Command or check | Result |
| --- | --- |
| `cargo update -p rusqlite --precise 0.43.0` | PASS: only the rusqlite record changes in Cargo.lock |
| `cargo check --locked --workspace --all-targets` | PASS |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS |
| `cargo xtask lint` | PASS: 0 new production violations; 0 ratcheted findings |
| `cargo test --locked --lib` | PASS: 2,303 passed, 0 failed, 0 ignored |
| `cargo test --locked --test it_import_seed` | PASS: 95 passed, 0 failed, 0 ignored, including the upgrade of every supported release's data directory |
| `cargo test -p xtask --locked` | PASS: 259, 13, 3 and 1 tests, including the check of the actual pins against the snapshot |
| Native `cargo xtask release prepare aarch64-apple-darwin target/debug/gcs-mimic <output>` | PASS: the notice index lists rusqlite 0.43.0 (MIT) and libsqlite3-sys 0.40.0 (MIT, with SQLite's public-domain text) |
| `cargo xtask dependencies check` at `2026-11-15T12:20:06Z` | Exit 0 with 142 `CURRENT` lines, among them `rusqlite: CURRENT current=0.43.0 latest=0.43.0`; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE`, and Composer `latest` and Rust `slim-trixie` differ only on linux/riscv64 |
| `cargo xtask dependencies check --scope release` at `2026-11-15T12:21:17Z` | Exit 0 with 41 `CURRENT` lines |

`<output>` stands for an external temporary directory; the notice check
packages a debug binary only. `just check` exited 0 at the refresh commit.
After rebasing onto `11d8a8c1`, which adds customer-supplied keys over Storage
v2 gRPC and their catalog code, the workspace type check, Clippy, the
production lint, the 95 import/seed tests and the library tests (now 2,339)
passed again. SDK suites, container builds and the scorecard were not run for
this refresh.

## Refresh: 2026-11-15, before 0.23.0

The full freshness check run before tagging 0.23.0 on 2026-11-15 exited 1
with one development-only toolchain, reported for both Java projects:
`Maven toolchain: UPDATE_AVAILABLE current=3.10.0 latest=3.10.1`. It is
adopted. The release-scoped check, which does not cover Maven, passed.

### Maven 3.10.1

Maven builds only `sdk-tests/java` and `sdk-scorecard/java`; no release input
or container uses it. Locally it is the developer's Maven; in CI the
`client-tools` action downloads the version in `sdk-tests/java/.maven-version`
from Maven Central for the `sdk-go` and `testcontainers` jobs and accepts it
only with the SHA-512 written in the action. Both `.maven-version` files, that
SHA-512 and the dependency status move to 3.10.1, and the Java READMEs name it.
The first push of the pin without the action's checksum failed both jobs at the
checksum; the downloaded 3.10.1 archive matches the published SHA-512 below.
After 0.23.0 the Temurin and Maven checksums moved out of the action into
`sdk-tests/java/.java-sha256` and `.maven-sha512` beside the version pins, and
`cargo xtask dependencies check` compares each with the publisher's, so the
same slip now fails that check before a push: with 3.10.0's SHA-512 in
`.maven-sha512` it reports `CHECK_FAILED: .maven-sha512 does not match the
published checksum of Maven 3.10.1`, and with the current pins it exits 0 with
142 `CURRENT` lines. An xtask test keeps literal digests out of the action.
The pinned plugins (maven-compiler-plugin 3.16.0, exec-maven-plugin 3.7.0,
maven-dependency-plugin 3.11.0), the dependencies and both recorded graphs are
unchanged.

The [Maven Central binary](https://repo.maven.apache.org/maven2/org/apache/maven/apache-maven/3.10.1/apache-maven-3.10.1-bin.tar.gz)
was last modified `2026-11-11T22:33:36Z` and is 9,271,464 bytes, with the
published SHA-512
`8af2fcc48ee6b8f8fc0b21054226e14404b88500df6483cdeb3ae603408f6de27b1397ac591a9fb0d98fee64f4f624fee1383efd25b8998786cda1598fb9ea39`.
`mvn -v` reports revision `3afd8084b5629f80b97750906a719879ed4cd283`. The
repository metadata's newest version, 4.0.0-rc-7, is a release candidate,
which the check excludes.

### Validation performed on 2026-11-15, before 0.23.0

| Command or check | Result |
| --- | --- |
| `bash sdk-scorecard/java/run.sh build` with Maven 3.10.1 | PASS: the recorded dependency graph is unchanged |
| `just check-sdk` with Maven 3.10.1 | PASS, including the Java HTTP suite's multipart, PATCH override, resumable, generation, read and list scenarios |
| `cargo test --locked -p xtask` | PASS: 260, 13, 3 and 1 tests, including the check of the actual pins against the snapshot |
| `cargo xtask dependencies check` at `2026-11-15T14:56:34Z` | Exit 0 with 142 `CURRENT` lines, among them both `Maven toolchain: CURRENT current=3.10.1 latest=3.10.1`; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE`, and Composer `latest` and Rust `slim-trixie` differ only on linux/riscv64 |
| `cargo xtask dependencies check --scope release` at `2026-11-15T14:57:26Z` | Exit 0 with 41 `CURRENT` lines |

The two checks ran with a GitHub token, because the anonymous GitHub API limit
had been reached. `just pre-push` and `scripts/check-cross.sh` passed on the
same source before the Maven pins changed.

## Terminal prompts for buckets new

`gcs-mimic buckets new` asks on a terminal with `inquire` 0.9.4, a new direct dependency built with `default-features = false` and only its `crossterm` feature, so neither fuzzy search nor its macros are compiled. `cargo search` and `cargo info` identified 0.9.4 as the latest non-yanked stable release, published 2026-02-24, with `rust-version` 1.80.0. It declares MIT, and the [repository](https://github.com/mikaelmello/inquire) is not archived; its last push was 2026-11-09. The repository has unreleased fixes since 0.9.4; the policy selects the latest release, not a revision. `dialoguer` was the smaller alternative, but its cursor stays hidden after an interrupted prompt, which callers have to restore themselves.

The resolution added 21 locked packages, 152 to 173, all MIT or MIT OR Apache-2.0: `inquire`, `crossterm` 0.29.0 and `crossterm_winapi`, `derive_more` and `derive_more-impl` 2.1.1, `convert_case`, `document-features`, `dyn-clone`, `litrs`, `lock_api`, `parking_lot`, `parking_lot_core`, `redox_syscall`, `scopeguard`, `signal-hook`, `signal-hook-mio`, `unicode-segmentation`, `unicode-width`, `winapi` and its two `windows-gnu` helper crates, which no release target resolves.

| Package | Compressed archive bytes | SHA-256 |
| --- | --- | --- |
| `inquire` 0.9.4 | 101,235 | `6654738b8024300cf062d04a1c13c10c8e2cea598ec1c47dc9b6641159429756` |
| `crossterm` 0.29.0 | 136,635 | `d8b9f2e4c67f833b660cdb0a3523065869fb35570177239812ed4c905aeff87b` |

The published `inquire` crate has no license file. `xtask release notices` now takes the license texts of crates published without one from a reviewed table, which gives `inquire` 0.9.4 the repository-root `LICENSE` at `3d5b65422a247acc773d767558e34fcb69ab04bf`, the revision its `.cargo_vcs_info.json` names; the checked-in copy has that file's git blob ID, `dcb70e308455116431c23bb976e9215c37070db6`. A later version fails the notices until it is reviewed again, as `tonic-prost` does.

`winapi-i686-pc-windows-gnu` and `winapi-x86_64-pc-windows-gnu` 0.4.0, which `crossterm` reaches through `winapi` for windows-gnu targets only, also ship no license file. No release target links them, but the notices cover every locked package, and the first container build of this source stopped at `no license notices for winapi-i686-pc-windows-gnu`. Both declare MIT/Apache-2.0 and predate `.cargo_vcs_info.json`; their published manifests equal `i686/Cargo.toml` and `x86_64/Cargo.toml` at winapi-rs `9497609ef44cc9bcd16cd2411c0ee6ccaf5483aa`, the commit that set 0.4.0, and the crates gained license files only in a later commit. They receive that revision's repository-root `LICENSE-MIT`, git blob `796e929aa550bcf4840b199500b7c5bf96edcb75`. With them, every locked registry package either ships a notice file or is in the reviewed table.

A release build of the commit that adds the prompts against its parent, both with the release profile on aarch64-apple-darwin, grew from 22,956,128 to 23,416,064 bytes, and from 18,677,296 to 19,050,576 bytes stripped (373,280 bytes, 2.0%). The difference also holds the prompt code itself.

### Validation performed on 2026-11-16

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-15T18:00:57Z` | Exit 0 with 143 `CURRENT` lines, among them `inquire: CURRENT current=0.9.4 latest=0.9.4`; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo test --locked -p xtask` | PASS, including the supplied-license tests for both crates |

`xtask release notices` itself was not run end to end: on macOS the container target needs the GCC copyright file that only the release build environment provides.

## Refresh: 2026-11-16, before 0.24.0

The full freshness check run before preparing 0.24.0 exited 1 with one release
input, `inquire: UPDATE_AVAILABLE current=0.9.4 latest=0.9.5`. After it was
adopted, a second full check reported the development-only Bundler 4.1.0,
released 2026-11-16T01:41:02Z, in all three Ruby manifests:
`bundler: UPDATE_AVAILABLE current=4.0.24 latest=4.1.0`. Both are adopted.
Two intermediate runs ended in `CHECK_FAILED` on a proxy.golang.org timeout and
on the anonymous GitHub API limit, and the later runs used a GitHub token.

### inquire 0.9.5

`inquire` 0.9.5 was published 2026-11-15T23:38:26Z from release commit
`023440088395341392b6245d1601df23f44c1ce2`, the revision its
`.cargo_vcs_info.json` names. It declares MIT and `rust-version` 1.85.0, and
the repository is not archived. Its fixes measure tabs and grapheme clusters
such as emoji with variation selectors when redrawing, keep ANSI escape codes
from matching when `Select` filters, and, in the `console` backend that
gcs-mimic does not build, return `OperationInterrupted` on Ctrl+C and
`NotTTY` without a terminal. Only `inquire` and its checksum change in
Cargo.lock; no package is added.

| Package | Compressed archive bytes | SHA-256 |
| --- | --- | --- |
| `inquire` 0.9.5 | 111,995 | `e8740906750ed5eebb24721bc5261928ed39ac9fb3b7ac78d2d2486f8037c8ab` |

The published crate still has no license file. The repository-root `LICENSE`
at the new revision has the same git blob ID,
`dcb70e308455116431c23bb976e9215c37070db6`, as at 0.9.4's
`3d5b65422a247acc773d767558e34fcb69ab04bf`, so the reviewed table moves to
0.9.5 and that revision, and the checked-in copy moves unchanged to
`distribution/notices/inquire-02344008/LICENSE`. The snapshot now lists
`inquire` among the direct dependencies, which it had left out when the
dependency was added.

### Bundler 4.1.0

Bundler 4.1.0 is MIT, requires Ruby 3.2.0 and RubyGems 3.4.1 or later, and
its 421,888-byte gem has SHA-256
`d7b7a797b988e544a0677a9c6ed78146f2f63d05ae1af8bc7d9426cf88b46377`, as the
RubyGems metadata records. The minor release reuses RubyGems' index client,
resolver and serializers, records overrides in an `OVERRIDES` section and
locks the `ruby` platform variant of gems that publish platform variants.
`bundle _4.1.0_ update --bundler=4.1.0` with Ruby 4.0.9 changed only the
Bundler checksum and `BUNDLED WITH` in `sdk-tests/ruby/Gemfile.lock` and
`sdk-scorecard/ruby/Gemfile.lock`. `sdk-tests/ruby/active_storage/Gemfile.lock`
also gained the `ruby` variants of the already locked nokogiri 1.19.7 and
sqlite3 2.10.2, with mini_portile2 2.8.9 (MIT), which those variants need to
compile; the platform-specific variants and every other gem are unchanged.
`examples/ruby` stays on the Bundler it was written with, as it is not tracked
by the freshness check.

### Validation performed on 2026-11-16, before 0.24.0

| Command or check | Result |
| --- | --- |
| `cargo test --locked -p xtask` | PASS: 264, 13, 3 and 1 tests, including the supplied-license tests and the check of the actual pins against the snapshot |
| `docker buildx build --platform linux/arm64` | PASS: the image's `xtask release notices` covered `inquire` 0.9.5 with the supplied text |
| `gcs-mimic buckets new` questions | PASS through a macOS tmux terminal and `docker run --rm -it` with that image, as recorded in [bucket initialization](../slices/bucket-initialization.md#writing-a-document-with-buckets-new) |
| `BUNDLE_FROZEN=true bundle install` in the three Ruby projects, and `bundle exec ruby https.rb --self-check` | PASS with Bundler 4.1.0 |
| `cargo xtask dependencies check` at `2026-11-16T02:00:14Z` | Exit 0 with 143 `CURRENT` lines, among them `inquire: CURRENT current=0.9.5 latest=0.9.5` and three `bundler: CURRENT current=4.1.0 latest=4.1.0`; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE`, and Composer `latest` and Rust `slim-trixie` differ only on linux/riscv64 |
| `cargo xtask dependencies check --scope release` at `2026-11-16T02:01:08Z` | Exit 0 with 42 `CURRENT` lines, `inquire` now among them |

The Ruby SDK and Active Storage suites themselves run in `just pre-push` on the release source.

## Refresh: 2026-11-16, before 0.25.0

The full freshness check before 0.25.0 reported two development-only updates; the release-scoped check was current. Both are adopted.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| cloud.google.com/go/storage | v1.70.0 | v1.71.0 (changelog dated 2026-11-14, published to the Go proxy 2026-11-16T06:36:23Z, revision `20a33852bdd96c8dc0e07c76e45ff4c085cbd0ce`, Go 1.26.0, 1,106,090-byte module zip) | `go`, `sdk-scorecard/go`, `sdk-tests/go` |
| composer:2.11.2 index | `sha256:5bcb28b8…` | `sha256:0c8e663f14c94d07b3c45b175c51f5a14718508f21fe4dd7e54f09488dd0ed71` | `sdk-tests/php/run.sh`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh` |

[Storage v1.71.0](https://github.com/googleapis/google-cloud-go/releases/tag/storage%2Fv1.71.0) adds OpenTelemetry spans and attributes, a default buffer pool for gRPC parallel uploads and `ReaderObjectAttrs.Unfinalized`. Its fixes include URL-safe base64 for the feature tracking header, more validation of REST requests, keeping seen bytes on a 206 during reader reopen, and a read stall timeout on the MultiRangeDownloader's initial stream. Its LICENSE is byte-identical to v1.70.0. `go get` and `go mod tidy` raise only indirect requirements to the module's new minimums, among them `cloud.google.com/go/auth` v0.24.4, the OpenTelemetry contrib instrumentation v0.72.0 and detectors v1.47.0, the operations exporter v0.62.0, `go-jose` v4.1.6 and genproto `v0.0.0-20261110000943-09e21b237f2c`, and drop the GCP resource detector the module no longer requires. In `sdk-scorecard/go` the tidy also marks `google.golang.org/grpc` v1.85.0 direct: the probe has imported `grpc/codes` and `grpc/status` since its gRPC cases were added on 2026-11-15, and the snapshot now lists it. `examples/go` stays on v1.70.0, as it is not tracked by the freshness check.

The composer:2.11.2 index was rebuilt to add a linux/riscv64 manifest. Its linux/amd64 (`sha256:c4a7ecd0…`) and linux/arm64 (`sha256:d76824a7…`) manifests and every other platform manifest are unchanged, and `latest` resolves to the same index.

### Validation performed on 2026-11-16, before 0.25.0

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-16T08:15:14Z` | Exit 0 with 144 `CURRENT` lines; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE`, and Rust `slim-trixie` differs only on the undeclared linux/riscv64 platform |
| `cargo xtask dependencies check --scope release` at `2026-11-16T08:13:50Z` | Exit 0 with 42 `CURRENT` lines |

The Go and PHP SDK suites and the Go module's tests run in `just pre-push` on the release source.

## Refresh: 2026-11-17

The scheduled freshness check on 2026-11-17 reported four development-only updates; the release-scoped check was current. All four are adopted.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| actions/setup-go | v7.0.0 (`b7ad1dad31e06c5925ef5d2fc7ad053ef454303e`) | v7.1.0 (`d8cbb8045d7f43706b9177cceb36c1f91a6644d5`, released 2026-11-17T03:01:17Z) | `.github/workflows/ci.yaml` |
| google.golang.org/genproto | v0.0.0-20261110000943-09e21b237f2c | v0.0.0-20261116203732-fd2c7689a808 (revision `fd2c7689a80894d782f5bb941a953b6cc9eff5b9`, the proxy's `@latest`) | `sdk-tests/go` |
| Testcontainers (NuGet) | 4.16.0 | 4.17.0 (1,537,560-byte nupkg, SHA-256 `004cd9318bb285845475ec0d826cf9339c48fc6269d23689d2c6812c9df75698`) | `sdk-tests/dotnet` |
| google-cloud-cpp | v3.13.0 | v3.14.0 (released 2026-11-16T20:17:21Z; 19,320,778-byte tag archive, SHA-256 `2f5648f6c1c57532d9146b2c22b649f5f68bdcb50932e3610d6885d5a8b6efc8`) | `sdk-scorecard/cpp/Dockerfile` |

[setup-go v7.1.0](https://github.com/actions/setup-go/releases/tag/v7.1.0) exposes Go environment variables as outputs, accepts native Go version syntax and rc/beta versions in `go.mod`, and updates its bundled dependencies; it still runs on node24, and its LICENSE is unchanged. The new genproto revision changes only the module's CI workflow, `go.mod` and `go.sum`: no file under `googleapis/storage`, which holds the legacy Storage v1 stubs the suite imports, differs, its LICENSE is unchanged and its `go.mod` still requires Go 1.26.0. `go mod tidy` changes no other requirement; `go/`, `sdk-scorecard/go` and `go/sourceexport` hold genproto only as an indirect requirement and keep it. Testcontainers 4.17.0 keeps the MIT license and the same dependency set, so the lock file changes only its own entry in both target frameworks. [google-cloud-cpp v3.14.0](https://github.com/googleapis/google-cloud-cpp/releases/tag/v3.14.0) changes Storage only to lock a mutex before reading metadata in `ObjectDescriptorImpl::Read`; its common libraries enforce REST path encoding. Its storage client still has no public API for restoring a soft-deleted bucket, so the probe's unsupported reason for `bucket.soft_delete_restore`, the shared case catalog and the documents that name the current version now give 3.14.0. Earlier records that name the version a run used keep it.

### Validation performed on 2026-11-17

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-17T13:01:15Z` | Exit 0 with 144 `CURRENT` lines; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE`, and Rust `slim-trixie` differs only on the undeclared linux/riscv64 platform |
| `cargo xtask dependencies check --scope release` at `2026-11-17T13:02:13Z` | Exit 0 with 42 `CURRENT` lines |
| `cargo test --locked -p xtask` | 290 passed, 0 failed |
| `go vet ./...` in `sdk-tests/go` | Passed |
| `bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-dotnet` | Go suite: 92 passed, the HTTPS-only V2 signing test skipped; .NET suite passed on net10.0 and net11.0 |
| `bash sdk-scorecard/run.sh --out <dir> gcs-mimic` | The C++ probe built from the v3.14.0 archive and passed 61 of 61 cases (1 n/a). The other SDKs passed every case except the .NET `sdk.update_object_implicit_preconditions`, which expects 412 for a stale UpdateObject that sends no query condition: since metadata writes ignore If-Match (2026-11-17), the stale body's `etag` is refused as an unsupported setting instead. The .NET probe uses none of the updated inputs |
| `GCSM_IMAGE=<image> bash sdk-tests/dotnet/run.sh --container` against Docker Desktop 29.9.3 | Passed on net10.0 and net11.0 with Testcontainers 4.17.0. Another local Docker-compatible runtime let the start-container call Docker.DotNet sends time out after 100 seconds with 4.16.0 and 4.17.0 alike, with and without the Ryuk reaper, so that failure belongs to the runtime |

Both checks ran with `GITHUB_TOKEN` set, as the scheduled workflow does: an earlier unauthenticated run in the same hour reached GitHub's 60-request limit and stopped at HTTP 403.

## Refresh: 2026-11-18, before 0.26.0

The 0.26.0 dry run passed on 2026-11-17, but the `validate` job of the tag run at 2026-11-18T00:10Z stopped in the release-scoped check, because two release inputs had changed since the dry run. The tag run published nothing. Both inputs are adopted.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| bytes | 1.12.1 | 1.12.2 (released 2026-11-17T20:58:59Z; 79,024-byte crate, SHA-256 `776dfebd015e2d8732c684a2c71003674ccb49457b539b9e82151ba38e96dd7c`) | `Cargo.toml`, `Cargo.lock` |
| rust:1.100.0-slim-trixie | index `sha256:e9d95b74296f7126a83ae3d041aeaba1ff4c478f13abc5cc034fcf7c131c3d4a` | index `sha256:6f14b2b4b278ec0d50aa1d69541c304ce0f95e0f6268487aa9924af1c2e9aebe` | `Dockerfile`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh` |

[bytes 1.12.2](https://github.com/tokio-rs/bytes/blob/v1.12.2/CHANGELOG.md) fixes sign extension in `try_get_int` and `try_get_int_le`, releases the shared reference when `Bytes` is truncated to zero length and keeps the buffer order in `Chain::chunks_vectored`; its other changes speed up `BytesMut` writes. It keeps the MIT license and Rust 1.57, the application still enables only its `std` feature, and `cargo update` changed no other package.

The rebuilt index adds a linux/riscv64 image and its attestation. Its linux/amd64 (`sha256:4b68057dc8c103af4fa66b5cd29f21b18afec79fadfcd8fb91e295e939f0690c`) and linux/arm64 (`sha256:11acfd0f07018a7c60d33b5e95618275feb39e465c4fbc9a73b438b1ee1e43ce`) manifests and every other platform manifest are unchanged, so the build stage and the musl and socat snapshot timestamps stay the same.

The full check also reported four development-only updates, which are not adopted before the release: google.golang.org/api v0.316.0 in three Go modules, bytes 1.12.2 in the Rust SDK suite and scorecard, google-cloud-storage 2.79.0 in the Java SDK suite and scorecard, and google/cloud-storage 2.7.0 in the PHP SDK suite and scorecard. When the check first reported google-cloud-storage 2.79.0, at 2026-11-17T16:57:28Z, Maven Central did not yet serve the proto-google-iam-v1 1.77.0, proto-google-common-protos 2.82.0 and proto-google-cloud-storage-v2 2.79.0 artifacts its POM requires, so its graph did not resolve; all three were served by 2026-11-18T00:30Z.

### Validation performed on 2026-11-18, before 0.26.0

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check --scope release` at `2026-11-18T00:36:06Z` | Exit 0 with 42 `CURRENT` lines |
| `cargo xtask dependencies check` at `2026-11-18T00:36:22Z` | Exit 1 with 135 `CURRENT` lines; only the four development-only updates above remain, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo check --locked` | Passed |

Both checks ran with `GITHUB_TOKEN` set. The complete gates for the release source are recorded with the 0.26.0 release.

## Refresh: 2026-11-18, after 0.26.0

After the 0.26.0 release, the full check still reported the four development-only updates the release did not adopt, and no other update. All four are adopted.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| google.golang.org/api | v0.315.0 | v0.316.0 (published to the Go proxy 2026-11-17T21:10:46Z, revision `35ecdc15145627852c05bf9d5f4ee6161f356bc7`, Go 1.26.0, 52,792,091-byte module zip) | `go`, `sdk-scorecard/go`, `sdk-tests/go` |
| bytes | 1.12.1 | 1.12.2 (79,024-byte crate, SHA-256 `776dfebd015e2d8732c684a2c71003674ccb49457b539b9e82151ba38e96dd7c`) | `sdk-tests/rust`, `sdk-scorecard/rust` |
| com.google.cloud:google-cloud-storage | 2.78.0 | 2.79.0 (published to Maven Central 2026-11-17T16:46:11Z; 1,568,401-byte jar, SHA-256 `4cfbe2cc321d2bdd5d6aa02bd602cb57f1479ddaa9e85cced53f1563d6505c4f`) | `sdk-tests/java`, `sdk-scorecard/java` |
| google/cloud-storage (Composer) | 2.6.1 | 2.7.0 (tagged 2026-11-17T00:25:19Z, published on Packagist 2026-11-17T19:18:02Z, revision `2ad43074f03edcb8b867b1627e57edcce06b2095`) | `sdk-tests/php`, `sdk-scorecard/php` |

[API v0.316.0](https://github.com/googleapis/google-api-go-client/releases/tag/v0.316.0) lists regenerated Discovery clients only. In `storage/v1` the Discovery revision moves from 20261107 to 20261111 and adds the output-only `Object.zonalAvailabilityInfo`, the zones that hold a Rapid Cache Ultra copy of the object. gcs-mimic does not return that field, and its pinned Discovery revision stays 20261013. The module's go.mod and BSD-3-Clause LICENSE are byte-identical to v0.315.0, and `go mod tidy` changes no other requirement in the three modules.

The Rust SDK suite and scorecard pin bytes exactly and move to the 1.12.2 that the application adopted [before 0.26.0](#refresh-2026-11-18-before-0260). `cargo update -p bytes` changes no other package in either lockfile.

The [Maven Central metadata](https://repo1.maven.org/maven2/com/google/cloud/google-cloud-storage/maven-metadata.xml) names 2.79.0 as both the latest and the release version, and its POM declares Apache-2.0. It is the Storage library of [google-cloud-java v1.97.0](https://github.com/googleapis/google-cloud-java/releases/tag/v1.97.0), whose Storage changes add operation metrics (an error type mapper, a metrics context, and metrics wired into retries and `StorageOptions`) and Rapid Cache samples; gax 2.91.0 in the same release implements resumable upload session resumption. `javap` shows the same public `Storage` interface as in 2.78.0, so `Storage.restore` still takes only a `BlobId`. The probe's unsupported reason for `bucket.soft_delete_restore`, the shared case catalog and the documents that name the current version now give 2.79.0; earlier records that name the version a run used keep it.

Both lockfiles change only versions; no package is added or removed and no scope changes:

| Package | Previous | Adopted |
| --- | --- | --- |
| google-cloud-core, google-cloud-core-http, google-cloud-core-grpc | 2.80.0 | 2.81.0 |
| gax, gax-grpc, gax-httpjson | 2.90.0 | 2.91.0 |
| api-common | 2.73.0 | 2.74.0 |
| proto-google-iam-v1 | 1.76.0 | 1.77.0 |
| proto-google-common-protos | 2.81.0 | 2.82.0 |
| proto-, grpc- and gapic-google-cloud-storage-v2 | 2.78.0 | 2.79.0 |
| google-auth-library-credentials | 1.57.0 | 1.58.0 |
| google-auth-library-oauth2-http, `sdk-tests/java` only | 1.57.0 | 1.58.0 |
| gRPC Java (17 `io.grpc` artifacts) | 1.83.0 | 1.85.1 |
| OpenTelemetry Java (9 `io.opentelemetry` artifacts) | 1.62.0 | 1.67.0 |
| Guava | 33.6.0-jre | 33.7.2-jre |
| conscrypt-openjdk-uber | 2.6.2 | 2.8.0 |
| CEL runtime, common and protobuf | 0.13.0 | 0.13.1 |
| jspecify | 1.0.0 | 1.0.1 |

The SDK now resolves google-auth-library-oauth2-http 1.58.0, the version the scorecard already pins for offline signing, so that pin stays. `examples/java` is not tracked by the freshness check and stays on 2.76.0.

The check first reported 2.79.0 before Maven Central served every artifact its POM requires ([see above](#refresh-2026-11-18-before-0260)). A local Maven repository that tried to resolve it then keeps those artifacts cached as not found: `dependency:tree` writes a tree from the incomplete POMs, in which grpc-netty-shaded appears as a runtime dependency, and compilation cannot resolve the jars. Running `dependency:tree` and `dependency:resolve` with `mvn -U` checks the repository again; the committed trees come from complete POMs.

[google/cloud-storage 2.7.0](https://github.com/googleapis/google-cloud-php-storage/releases/tag/v2.7.0) adds a `stat_permission_check` stream context option that lets `StreamWrapper` skip the bucket permission check when it reports file modes. Its only other source change is the version constant, so `Bucket::object()` still drops its documented `softDeleted` option and the suite keeps passing it to `StorageObject::info()`. The release keeps Apache-2.0 and the same requirements (PHP `^8.2`, google/cloud-core `^1.72.0`, ramsey/uuid `^4.2.3`). `composer update google/cloud-storage` in the digest-pinned composer:2.11.2 image changes only that package; the lockfiles also gain the `published-time` field and plugin API version 2.11.0 that Composer 2.11.2 writes. The two lockfiles still hold the same 26-package graph and differ only in their content hash. `examples/php` is not tracked by the freshness check and stays on 2.6.1.

The application's `bytes` entry in the dependency snapshot now links the 1.12.2 registry metadata, and the development guide names bytes 1.12.2, Storage v1.71.0 and API v0.316.0; earlier refreshes had left those references at older versions.

### Validation performed on 2026-11-18, after 0.26.0

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-18T02:19:39Z` | Exit 0 with 144 `CURRENT` lines; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-18T02:20:34Z` | Exit 0 with 42 `CURRENT` lines |
| `cargo test --locked -p xtask` | 290 passed, 0 failed |
| `bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-php --with-java --with-rust` | Go suite: 92 passed, the HTTPS-only V2 signing test skipped. PHP suite: every permissive and strict HTTP case passed with 2.7.0. The Java suite then stopped on the stale Maven cache described above, before the Rust suite ran |
| `bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-clients`, after `mvn -U` | Go suite as above; the `go/` module's race and integration tests and its `go vet` and tests on Go 1.26.0 passed. The Java HTTP scenario passed, the .NET suite passed on net10.0 and net11.0, and the official Rust SDK and Arrow `object_store` scenarios passed |
| `bash sdk-scorecard/test-score.sh` | Passed |
| `bash sdk-scorecard/run.sh --out <dir> gcs-mimic` | Every SDK passed every case it supports, for a score of 100 and a core score of 100: Go 66/66, Ruby 57/57, Node.js 59/59, PHP 60/60, Python 63/63, Java 79/79, .NET 72/72, Rust 54/54 and C++ 61/61. The n/a cases are the catalog's unsupported cases, and the Java one reports the 2.79.0 reason. The run covered gcs-mimic only, so no results directory is added |
| `bash scripts/check-docs.sh` | Passed |
| `markdownlint-cli2` on the changed Markdown files | 0 issues in 11 files |

Both freshness checks ran with `GITHUB_TOKEN` set.

## Refresh: 2026-11-19

The full freshness check on 2026-11-19 reported three development-only updates and no other: the Temurin toolchain of both Java manifests, the Ruby toolchain of the three Ruby manifests, and the `google.golang.org/genproto` pseudo-version in the Go SDK suite. Ruby and genproto are adopted; Temurin is deferred under a recorded exception.

| Input | Previous | Latest | Outcome | Where |
| --- | --- | --- | --- | --- |
| Temurin | 27.0.1.0.2+1 | 27.0.1.1+4 (released 2026-11-18T10:08:11Z; linux/x64 archive 142,746,421 bytes, SHA-256 `005e57ee860978acfeeff1be2b30f770664fe2b941e9b803c61c76992086d107`) | Deferred | `sdk-tests/java`, `sdk-scorecard/java` |
| Ruby | 4.0.9 | 4.0.10 (released 2026-11-18; `ruby-4.0.10.tar.gz`, SHA-256 `b53eef3371fa5d3e3b74340edcd015f06d5d8853968d4e539a5264fce41ed9f1`) | Adopted | `examples/ruby`, `sdk-tests/ruby`, `sdk-tests/ruby/active_storage`, `sdk-scorecard/ruby` |
| google.golang.org/genproto | v0.0.0-20261116203732-fd2c7689a808 | v0.0.0-20261118221215-c8830f628b3f (revision `c8830f628b3f225f093d4aa49c037516334a5501`, the proxy's `@latest`) | Adopted | `sdk-tests/go` |

[Temurin 27.0.1.1+4](https://github.com/adoptium/temurin27-binaries/releases/tag/jdk-27.0.1.1%2B4) is the newest GA release in the Adoptium API's release names, but it is not adopted yet. On 2026-11-19 its release held only the linux/x64 and alpine-linux/x64 archives: no macOS archive existed, so the development host could not install it and the Java scorecard probe could not run on it. The Java SDK suite did pass on it in a linux/amd64 container, so this is an availability gap rather than a failing test. Both `.java-version` files and `sdk-tests/java/.java-sha256` stay at 27.0.1.0.2+1, and `compatibility/dependency-status.json` records the exception with a review date of 2026-11-26. Until then the full freshness check reports the Temurin toolchain of both Java manifests as `UPDATE_AVAILABLE` and exits 1.

[Ruby 4.0.10](https://www.ruby-lang.org/en/news/2026/11/18/ruby-4-0-10-released/) is a security release for multiple vulnerabilities in Regexp and String case conversion. The four `.ruby-version` files and the `RUBY VERSION` stanza of the four lockfiles move to it. `bundle _4.1.0_ lock` (`bundle _4.0.23_ lock --local` in `examples/ruby`) with Ruby 4.0.10 changes only that stanza in each lock; no gem, checksum or Bundler version changes. Bundler 4.1.0 and 4.0.23 had to be installed for the new Ruby first, because its default Bundler is 4.0.20. `bundle lock --local` is not suitable for the Active Storage lock: it drops the locked `ruby` platform variants of nokogiri and sqlite3 with mini_portile2, which the remote `bundle lock` keeps. The parser fixtures in `xtask` that name 4.0.9 or 27.0.1.0.2+1 are sample responses for the parsers and stay unchanged.

The new genproto revision changes no file under `googleapis/storage`, which holds the legacy Storage v1 stubs the suite imports. Its other changes are `googleapis/chromeos/moblab/v1beta1`, the go.mod and go.sum of `googleapis/api` and `googleapis/bytestream`, `go.work.sum` and `regen.txt`. The root LICENSE and go.mod are byte-identical to the previous revision. `go get` and `go mod tidy` change only the genproto requirement and its `go.sum` lines.

### Validation performed on 2026-11-19

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-19T03:03:32Z` | Exit 1 with 142 `CURRENT` lines and no check errors. Only the deferred Temurin toolchain reports `UPDATE_AVAILABLE`, in both Java manifests; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-19T03:05:03Z` | Exit 0 with 42 `CURRENT` lines |
| `cargo test --locked -p xtask` | 290 passed (277 and 13), 0 failed |
| `cargo xtask compatibility check` | Validated 610 feature rows |
| `bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-ruby` | `go vet` passed. Go suite: 95 top-level tests passed, the HTTPS-only V2 signing test skipped. The Ruby HTTP/HTTPS self-check, migration scenario and every journey passed on Ruby 4.0.10 |
| `bash scripts/sdk-active-storage.sh` | The 11 attachment cases and the production no-key case passed. The scenario run reports 1 PASS, 6 PASS_WITH_WORKAROUND and 1 FAIL (AS-DEFAULT-AUTH) and exits 1, as the [Active Storage scenario](../slices/sdk-active-storage-scenario.md) documents |
| `bash scripts/test-pinned-ruby.sh` | Passed |
| `GCSM_ENDPOINT=<local endpoint> bash examples/ruby/run.sh` | Created, listed, downloaded and deleted an object on Ruby 4.0.10 |
| `bash sdk-tests/java/run.sh` in a linux/amd64 container with the not yet adopted Temurin 27.0.1.1+4 and Maven 3.10.1, against a container built from the checkout's Dockerfile | The dependency graph matched `dependencies.lock` and the HTTP scenario passed |
| `bash sdk-scorecard/test-score.sh` | Passed |
| `bash sdk-scorecard/run.sh --out <dir> gcs-mimic` | Score 100 and core score 100: Go 66/66, Ruby 57/57 on Ruby 4.0.10, Node.js 59/59, PHP 60/60, Python 63/63, Java 79/79, .NET 72/72, Rust 54/54 and C++ 61/61. The Java probe ran on the pinned Temurin 27.0.1.0.2+1 |
| `bash scripts/check-docs.sh` | Passed |
| `markdownlint-cli2` on the changed Markdown files | 0 issues in 10 files |

Both freshness checks ran with `GITHUB_TOKEN` set.

Later that day the check began to apply recorded exceptions. The full check at `2026-11-19T05:05:09Z` exited 0 with 142 `CURRENT` lines: both Temurin lines read `DEFERRED` with `review_by=2026-11-26`, and the run ended with the `DEFERRED` summary that dependencies are not all current. See [dependency freshness exceptions](dependency-exceptions.md).

## Refresh: 2026-11-24, before 0.28.0

Before the 0.28.0 dry run, the release-scoped check reported three release inputs published since the 2026-11-19 refresh. All three are adopted.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| hyper | 1.12.0 | 1.13.0 (released 2026-11-23T21:22:31Z; 176,883-byte crate, SHA-256 `229c6ff5584df4c6becbfe00567128bac768c8cd32ebc8a8366bd81ed072e8f3`) | `Cargo.toml`, `Cargo.lock` |
| moby/buildkit | v0.35.0, index `sha256:aa632b921ef07411d2cb77292cd34213d4f7b384001d6fceef1e1f25bf9752bb` | v0.35.1 (released 2026-11-19T20:35:45Z), index `sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c`; linux/amd64 `sha256:7583a0667093d941826bcd1d2878d6a360dfd08a82c93e6d6a6f6cce78801e12`, linux/arm64 `sha256:dcd3c9ec3a20b8a38ef81bd2cc09e7e89d47d48b6dc29145755e18cc2c9cca26` | `.github/workflows/ghcr.yaml` |
| docker/dockerfile:1 | `sha256:4edf897a3ffa55b89f906fc8cc78afdb3f1834cc9c7083565e611a8a7d5fe99e` (the 1.27.1 index) | `sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183` (the 1.29.0 index, released 2026-11-11T20:12:32Z) | `Dockerfile`, `examples/cpp/Dockerfile`, `sdk-scorecard/cpp/Dockerfile` |

[hyper 1.13.0](https://github.com/hyperium/hyper/blob/v1.13.0/CHANGELOG.md) fixes HTTP/1 framing and shutdown: a final body chunk shorter than `content-length` is an error, a response with `Transfer-Encoding` drops `Content-Length`, a 101 response gets no `connection: close`, and in-flight requests drain before the dispatcher shuts down. For HTTP/2 it strips every header that a `Connection` header names, reports a zero size hint for HEAD responses, keeps the connection open after it rejects CONNECT and fixes a hang during concurrent connection shutdown. It also fixes client readiness and parked HTTP/2 requests and adds an executor getter. It keeps the MIT license and minimum Rust 1.63, and the lockfile changes no other package.

[BuildKit v0.35.1](https://github.com/moby/buildkit/releases/tag/v0.35.1) skips empty attestation manifests, allows snapshot key names shared with `docker pull` again and fixes errors from large filesync pattern lists; it has no dependency changes. The `1` tag of the [Dockerfile frontend](https://github.com/moby/buildkit/releases/tag/dockerfile%2F1.29.0) now selects 1.29.0, which adds Git command tracing and the `BUILDKIT_DISABLE_ONBUILD` build argument for every stage, recognizes `PSW` tokens in secret checks, and fixes `COPY --chown` with numeric IDs above 2147483647, `EXPOSE` history entries and unknown flags on `ARG` and `STOPSIGNAL` that were silently ignored.

The full check also reported development-only updates, which are not adopted before the release: the composer:2.11.2 index rebuilt on PHP 8.5.13, Debian's chromium 156.0.8078.79 for the strict recipe check, `url` 2.5.9 in the Rust SDK suite and scorecard, Maven 3.10.2 in the Java SDK suite and scorecard, google-cloud-cpp v3.14.1 and CMake v4.5.1 in the C++ scorecard probe, Testcontainers 12.2.2 in the Node.js Testcontainers check, Python google-cloud-storage 3.17.2 in the SDK suite and scorecard, and genproto 20261123 in the Go SDK suite. Temurin 27.0.1.1+4 stays deferred under its recorded exception.

### Validation performed on 2026-11-24, before 0.28.0

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check --scope release` at `2026-11-24T05:21:23Z` | Exit 0 with 42 `CURRENT` lines |
| `cargo xtask dependencies check` at `2026-11-24T05:21:46Z` | Exit 1 with 129 `CURRENT` lines and no check errors; only the development-only updates above report `UPDATE_AVAILABLE`, both Temurin lines stay `DEFERRED` with `review_by=2026-11-26`, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo check --locked --all-targets` | Passed |

Both checks ran with `GITHUB_TOKEN` set. The complete gates for the release source are recorded with the 0.28.0 release.

## Refresh: 2026-11-24, after 0.28.0

After the 0.28.0 release this refresh adopts the development-only updates that the full check reported before the release, the Temurin toolchain whose exception it closes, and the rust:1.100.0-slim-trixie index that Docker Hub rebuilt on Debian 13.8 later that morning. The `node:24-trixie-slim` rebuild, first published for linux/amd64 only and recorded as an exception, is adopted later that day once both platforms are rebuilt, which closes the exception.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| url | 2.5.8 | 2.5.9 (released 2026-11-20T23:03:07Z; 89,968-byte crate, SHA-256 `f00cd2407bb42c0ef17be88d4cf020f5cceffd121665bac9b8b9493a369b3b1a`) | `sdk-tests/rust`, `sdk-scorecard/rust` |
| testcontainers (npm) | 12.2.1 | 12.2.2 (released 2026-11-19T15:05:17Z; 56,930-byte tarball) | `sdk-tests/testcontainers/node` |
| google-cloud-storage (Python) | 3.17.1 | 3.17.2 (wheel uploaded 2026-11-23T18:19:54Z; 346,718 bytes) | `sdk-tests/python`, `sdk-scorecard/python` |
| google.golang.org/genproto | v0.0.0-20261118221215-c8830f628b3f | v0.0.0-20261123191846-1e707ab9fbc2 (revision `1e707ab9fbc26630607a0175aa95099c0c55c936`, committed 2026-11-23) | `sdk-tests/go` |
| google-cloud-cpp | v3.14.0 | v3.14.1 (released 2026-11-22T00:11:59Z; source archive SHA-256 `e8ed19ddb68755332262b613dea3f98d2a044fceecd7a60d862523b6eba84daf`) | `sdk-scorecard/cpp/Dockerfile` |
| CMake | v4.5.0 | v4.5.1 (released 2026-11-19T16:16:22Z; linux-aarch64 SHA-256 `3bec208f11ed96c173032eeaf97937c54dd246acefee22acd7794a6b4e70d536`, linux-x86_64 SHA-256 `83b71181fb62b4fe8f26067a9321448572e7a43bd04ff6c7f54a24c33698f16d`) | `sdk-scorecard/cpp/Dockerfile` |
| Temurin | 27.0.1.0.2+1 | 27.0.1.1+4 (macOS aarch64 archive published 2026-11-19T16:57:56Z, 138,176,968 bytes; linux/x64 archive SHA-256 `005e57ee860978acfeeff1be2b30f770664fe2b941e9b803c61c76992086d107`) | `sdk-tests/java`, `sdk-scorecard/java` |
| Maven | 3.10.1 | 3.10.2 (published 2026-11-18; `apache-maven-3.10.2-bin.tar.gz`, 9,283,057 bytes) | `sdk-tests/java`, `sdk-scorecard/java` |
| composer:2.11.2 | index `sha256:0c8e663f14c94d07b3c45b175c51f5a14718508f21fe4dd7e54f09488dd0ed71` (PHP 8.5.12) | index `sha256:cd3a90dc5624c59a2f9ddf80dad08569f06416db31de519024f249d63bca554b` (PHP 8.5.13, released 2026-11-19; Composer 2.11.2 unchanged) | `sdk-tests/php/run.sh`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh` |
| rust:1.100.0-slim-trixie | index `sha256:6f14b2b4b278ec0d50aa1d69541c304ce0f95e0f6268487aa9924af1c2e9aebe` | index `sha256:86993c97389ebb5487eb09e88168e2a00b0de29aa08dff9ae896049b9be96ed9`; linux/amd64 `sha256:6014030547c3168bb80e700b7aaf653fbb92e5ac1e2712c49a1c9ec1beea49d8`, linux/arm64 `sha256:a4a93336fc1d0e50059899e760e2d214ce8efc1beec7b38f634c4217c94dc8ec` | `Dockerfile`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh` |
| Debian snapshot of musl, socat and chromium | `20261104T212339Z` | `20261123T000000Z`, read from the rebuilt Rust image | `scripts/install-musl-tools.sh`, `sdk-scorecard/install-socat.sh`, `scripts/install-chromium.sh` |
| chromium | 150.0.7871.181-1~deb13u1 | 156.0.8078.79-1~deb13u1, the version the new snapshot's trixie suite carries | `scripts/install-chromium.sh` |
| node:24.22.3-trixie-slim | index `sha256:af02d57b57719b9657a45199a79264a9437940cd55b3c7b3fc99615654f124a0` | index `sha256:e50d187fecf517dca835935aa69788d79a2e737b8801c616c6da87423896ddc5`; linux/amd64 `sha256:6709bf854652e2d21610e952df82ff9c0b98cc7315acdce75236bbb66bd8aa06`, linux/arm64 `sha256:629460a37a6998cb0c884021fee010c4af081115a2af984c85a09cd9e3de572e` | `scripts/strict-recipe-browser.sh` |

[url 2.5.9](https://github.com/servo/rust-url/compare/v2.5.8...v2.5.9) is the first release since 2.5.8 in January. Its 18 commits percent-encode `^` in paths, keep the host of `file:` URLs with drive letters, follow the URL Standard for the origin of `blob:` URLs, fix a panic in `Serializer::for_suffix` and move the IDNA test data to Unicode 18. It keeps the MIT OR Apache-2.0 license and Rust 1.63; both lockfiles also move form_urlencoded to 1.2.3 and change no other package. [Testcontainers 12.2.2](https://github.com/testcontainers/testcontainers-node/releases/tag/v12.2.2) is a bug-fix release, among others for Dockerfile `FROM` parsing, duplicate environment entries and a crash when a container connects to an exposed host port with nothing listening. [google-cloud-storage 3.17.2](https://github.com/googleapis/google-cloud-python/releases/tag/google-cloud-storage-v3.17.2) supports `universe_domain` in gRPC clients; the suites use the JSON API and resolve no other new package.

The new genproto revision changes no file under `googleapis/storage`, which holds the legacy v1 stubs the Go suite imports. Its root `go.mod` raises cloud.google.com/go/bigquery to v1.86.3, spanner to v1.96.2, grpc to v1.85.0, golang.org/x/net to v0.62.0 and genproto/googleapis/api and rpc to v0.0.0-20261118221215-c8830f628b3f. The suite already requires that grpc and x/net and does not use bigquery or spanner, so `go get` and `go mod tidy` change only the requirements and `go.sum` lines of genproto and genproto/googleapis/api and rpc. The root LICENSE is byte-identical. [google-cloud-cpp v3.14.1](https://github.com/googleapis/google-cloud-cpp/releases/tag/v3.14.1) updates gRPC to v1.85.4 for Bazel builds; the probe builds the storage library with CMake and needs no other change. [CMake 4.5.1](https://cmake.org/cmake/help/latest/release/4.5.html) reverts the 4.5.0 change that made the `CUDA::` targets of FindCUDAToolkit aliases.

Temurin 27.0.1.1+4 published its macOS aarch64 archive on 2026-11-19T16:57:56Z, after the 2026-11-19 refresh deferred it, so the development host runs it and the exception closes before its review date. [Maven 3.10.2](https://maven.apache.org/docs/3.10.2/release-notes.html) fixes regressions reported after 3.10.1, backports fixes from Maven 4 and ships Maven Resolver 2.0.26. The rebuilt composer:2.11.2 index carries PHP 8.5.13, whose linux/amd64 and linux/arm64 images were built on 2026-11-20.

Docker Hub rebuilt rust:1.100.0-slim-trixie on Debian 13.8: the linux/amd64 and linux/arm64 images were created at 05:04Z and 05:19Z on 2026-11-24, still carry Rust 1.100.0 and name the snapshot `20261123T000000Z` in `/etc/apt/sources.list.d/debian.sources`. `cargo xtask dependencies update-images` adopted the index and moved the three snapshot pins to it. That snapshot keeps musl 1.2.5-3.1~deb13u1 and socat 1.8.0.3-1+deb13u1, and its trixie suite carries chromium 156.0.8078.79-1~deb13u1 rather than the pinned 150.0.7871.181-1~deb13u1, so the browser pin moves with it. The pinned gcc:16.2.0-trixie image of the C++ probe is unchanged and still built from `20261104T212339Z`; `sdk-scorecard/install-socat.sh` installs socat over it from the new snapshot.

The `node:24-trixie-slim` rebuild arrived in two steps. At the 08:03Z check its index held a linux/amd64 image rebuilt on Debian 13.8 while its linux/arm64 image was still the 2026-11-11 build that the pinned index also held, and the exact tag node:24.22.3-trixie-slim that `scripts/strict-recipe-browser.sh` pins still resolved to the pinned index, so `compatibility/dependency-status.json` recorded an exception with a review date of 2026-12-01 and that check reported the input as `DEFERRED`. By 09:22Z both node:24-trixie-slim and node:24.22.3-trixie-slim resolved to the index above, whose linux/amd64 and linux/arm64 images were created at 04:43Z and 04:47Z on 2026-11-24 and still carry Node 24.22.3. `cargo xtask dependencies update-images` moved the browser pin and the ledger to it, and the exception is removed.

### Validation performed on 2026-11-24, after 0.28.0

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-24T09:25:37Z`, after the node adoption | Exit 0 with 144 `CURRENT` lines and no updates or check errors; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-24T09:26:34Z` | Exit 0 with 42 `CURRENT` lines |
| `cargo xtask dependencies check` at `2026-11-24T08:03:22Z`, before the node adoption | Exit 0 with 143 `CURRENT` lines and no check errors. The `node:24-trixie-slim` moving tag read `DEFERRED` on linux/amd64 with `review_by=2026-12-01`, the run ended with the `DEFERRED` summary that dependencies were not all current, and fake-gcs-server v1.56.1 stayed `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-24T08:04:17Z` | Exit 0 with 42 `CURRENT` lines |
| `cargo test --locked -p xtask` | 312 passed (295, 13, 3 and 1), 0 failed |
| `cargo xtask compatibility check` | Validated 610 feature rows |
| `mise exec java@temurin-27.0.1.1+4 maven@3.10.2 -- bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-clients --with-python --with-php` | Passed. `go vet` passed and the Go suite passed 95 top-level tests, with the HTTPS-only V2 signing test skipped. The Java HTTP scenario passed on Temurin 27.0.1.1+4 and Maven 3.10.2, the .NET suite on net10.0 and net11.0, the Rust official SDK and Arrow `object_store` scenarios on url 2.5.9, the Python suites on google-cloud-storage 3.17.2 (permissive and strict) and the PHP suites on PHP 8.5.13 (permissive and strict) |
| `bash sdk-tests/java/run.sh --container` (under the same `mise exec`), `bash sdk-tests/dotnet/run.sh --container` and `node scenario.mjs` in `sdk-tests/testcontainers/node`, with `GCSM_IMAGE` set to an image built from the checkout before the Rust image refresh | The Java, .NET and Node.js Testcontainers scenarios passed, the last on Testcontainers 12.2.2 |
| `docker buildx build --platform linux/arm64 --load` from the final checkout, then `bash scripts/smoke-containers.sh --image <image> linux/arm64` | The image built in 216 s on the rebuilt Rust image and the `20261123T000000Z` snapshot, and the container smoke passed |
| `GCSM_IMAGE=<that image> bash scripts/strict-recipe-browser.sh`, on the earlier node index | Passed. Chromium 156.0.8078.79 installed from the snapshot without the live-mirror fallback |
| `GCSM_IMAGE=ghcr.io/shiroemons/gcs-mimic:0.28.0 bash scripts/strict-recipe-browser.sh` on the adopted node index; this refresh changes no server source | Passed in 62 s with 69 `PASS` lines: Node 24.22.3 and Chromium 156.0.8078.79 installed from the snapshot without the live-mirror fallback |
| `bash sdk-scorecard/test-score.sh` | Passed |
| `bash sdk-scorecard/run.sh gcs-mimic` under `mise exec java@temurin-27.0.1.1+4 maven@3.10.2 --` | Passed in 400 s with 100 for both the required and the overall score: Go 66/66, Ruby 57/57, Node.js 59/59, PHP 60/60, Python 63/63, Java 79/79, .NET 72/72, Rust 54/54 and C++ 61/61, with 10 checks not applicable. The Java probe ran on Temurin 27.0.1.1 |
| `bash sdk-scorecard/test-tls.sh` on the final checkout | Passed: the Rust and C++ probes reject the wrong-host certificate, and 32 client CA, SAN and origin transport cases pass |
| `bash scripts/check-docs.sh` | Passed |
| `markdownlint-cli2` on the changed Markdown files | 0 issues in 11 files |

All four freshness checks ran with `GITHUB_TOKEN` set.

## Refresh: 2026-11-25

The full check on 2026-11-25 reported only development-only inputs behind their current releases, and this refresh adopts every one of them. Three are images rebuilt under unchanged tags, which `cargo xtask dependencies update-images` rewrote at `2026-11-25T04:05:47Z`. The daily workflow had proposed the 2026-11-24 rebuilds with an earlier gcc:16.2.0-trixie index (`sha256:e39cfa939c18b4dcb1bcf77cdae11a2d8b2dcfbee0eb531c24694334047509f8`), which Docker Hub has since replaced, so this refresh pins the newer index.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| google.golang.org/api | v0.316.0 | v0.317.0 (published 2026-11-24T21:06:32Z; revision `02c388d20cd4c8f3b07f7430d13ba1850a24daa9`; 52,722,505-byte module zip) | `go`, `sdk-tests/go`, `sdk-scorecard/go` |
| Bundler | 4.1.0 | 4.1.1 (released 2026-11-25T01:09:18Z; 423,936-byte gem, SHA-256 `7a76aebebc2e476cbc1e11314200d7fe83c7398d6930f1d048e4d3dd2d0e93e3`) | `sdk-tests/ruby`, `sdk-tests/ruby/active_storage`, `sdk-scorecard/ruby` |
| google-cloud-cpp | v3.14.1 | v3.14.2 (released 2026-11-24T15:58:11Z; source archive SHA-256 `156895c3d3c11c78eac4881454715fef01837889bb2d19226b94d66545f53519`, 19,323,769 bytes) | `sdk-scorecard/cpp/Dockerfile` |
| composer | composer:2.11.2 index `sha256:cd3a90dc5624c59a2f9ddf80dad08569f06416db31de519024f249d63bca554b` (PHP 8.5.13) | composer:2.11.3 index `sha256:4e5f671c4a5784b422c20fcb993a38da96529438889dbce40be27c452d18dd6d` (Composer 2.11.3, released 2026-11-24, PHP 8.5.13); linux/amd64 `sha256:00c34bf107ea859ce808b598ac1edad6ad3879136fc4425c8c8ab3cfb45b1b83`, linux/arm64 `sha256:272b76325f09d97d4db42ea83936a60fbdd98423c1e600ae7d2d6036b34ed62f` | `sdk-tests/php/run.sh`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh` |
| node:24.22.3-trixie-slim | index `sha256:e50d187fecf517dca835935aa69788d79a2e737b8801c616c6da87423896ddc5` | index `sha256:4d00acb4bcc42c454c4eb801526f7ad7f772ea3bd4fd168c5cc2e384abcbb9d4`; the linux/amd64 and linux/arm64 manifests are unchanged | `scripts/strict-recipe-browser.sh` |
| rust:1.100.0-slim-trixie | index `sha256:86993c97389ebb5487eb09e88168e2a00b0de29aa08dff9ae896049b9be96ed9` | index `sha256:3b199fd6db7d709274df56565b8f4003f9e30d7bfcff9d53148c86053b7855e2`; the linux/amd64 and linux/arm64 manifests are unchanged, so the Debian snapshot stays `20261123T000000Z` | `Dockerfile`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh` |
| gcc:16.2.0-trixie | index `sha256:5c2f83335c97e233c80d2bc754bd5c46b2d9c32f236a765a4ac40a59f216c064` | index `sha256:b560ecf8f694944afa8137ba7462a73f75bb799880535fcd7e0dfc890ba8b27a`; linux/amd64 `sha256:9af0ba1a5281cac2a79aa718b6d21af8670322cf4378198ee306efd5acc1955f` and linux/arm64 `sha256:637f514ad9995c33a0901e2bfb842e6071fb201ab6070b32fc730b4f677db661`, both built 2026-11-24 | `sdk-scorecard/cpp/Dockerfile`, `examples/cpp/Dockerfile` |

[google.golang.org/api v0.317.0](https://github.com/googleapis/google-api-go-client/releases/tag/v0.317.0) regenerates Discovery clients, adds `UnsafeResolver.ResolvedUniverseDomain` to `option/internaloption` and improves DirectPath detection in `transport`. It leaves `storage/v1` unchanged at Discovery revision 20261111, keeps the BSD-3-Clause LICENSE byte for byte and still requires Go 1.26.0, the facade's `go` directive. `go get` and `go mod tidy` raise golang.org/x/crypto to v0.59.0, x/net to v0.63.0, x/sys to v0.50.0 and x/text to v0.44.0 indirectly in all three modules, and genproto/googleapis/rpc to v0.0.0-20261118221215-c8830f628b3f in the facade and the scorecard probe; the SDK suite already required that revision.

[Bundler 4.1.1](https://github.com/ruby/rubygems/releases/tag/v4.1.1) is MIT and requires Ruby 3.2.0 and RubyGems 3.4.1 or later, unchanged from 4.1.0. The patch release fixes resolution, locking and frozen-install defects, among them requiring a digest on every content-addressed row of a checksummed lockfile. `bundle _4.1.1_ update --bundler=4.1.1` with Ruby 4.0.10 changed only the Bundler checksum row and `BUNDLED WITH` in each of the three lockfiles.

[google-cloud-cpp v3.14.2](https://github.com/googleapis/google-cloud-cpp/releases/tag/v3.14.2) changes only Bigtable, whose DirectPath configuration now honors the universe domain and custom endpoints; the storage client still has no public API to restore a soft-deleted bucket, so only the version in that n/a reason changes. [Composer 2.11.3](https://github.com/composer/composer/releases/tag/2.11.3) is a security release: it fixes code execution in a directory whose `composer.json` and vendor directory an attacker prepared (GHSA-374h-4mh9-7rpm), package metadata rendered as console markup and credentials shown in download errors. Its image keeps PHP 8.5.13. The 2.11.3 index has no linux/riscv64 manifest yet while `latest` does, so the check prints `INFO: latest differs only on linux/riscv64`. `examples/cpp/Dockerfile` shares the gcc pin but no check builds it; the scorecard probe builds on the same index.

### Validation performed on 2026-11-25

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-25T04:15:04Z` | Exit 0 with 144 `CURRENT` lines and no updates or check errors; composer:latest differs from the pinned index only on linux/riscv64, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-25T04:16:11Z` | Exit 0 with 42 `CURRENT` lines |
| `just check-sdk` | Passed in 106 s. `go vet` passed and the Go suite passed 95 top-level tests, with the HTTPS-only V2 signing test skipped. The Ruby suite on Bundler 4.1.1, the Node.js suites, the Python suites, the permissive and strict PHP suites on Composer 2.11.3, the Java HTTP scenario, the .NET suite on net10.0 and net11.0 and the Rust suite passed |
| `just check-sdk-clients` | Passed in 84 s: the Go facade under `go test -race -tags integration`, its `go vet` and tests on Go 1.26.0, `go/sourceexport`, and the Java, .NET and Rust clients |
| `just check-active-storage` and `just check-active-storage-strict` on Bundler 4.1.1 | The default scenario reports only its known `AS-DEFAULT-AUTH` failure, in which the guard refuses the request to `oauth2.googleapis.com`, and the emulator recipe passes 11 cases; the strict runs pass 9, 10 and 10 cases |
| `just check-containers` | The linux/amd64 and linux/arm64 images built on the adopted Rust index and every container smoke passed, in 652 s |
| `docker buildx build --platform linux/arm64 --load` from the final checkout, then `GCSM_IMAGE=<image> bash scripts/strict-recipe-browser.sh` | Passed in 138 s with 69 `PASS` lines: Node 24.22.3 from the adopted index and Chromium 156.0.8078.79 |
| `bash sdk-scorecard/run.sh --out <dir> gcs-mimic` | Passed in 751 s with Score and Core both 100: Go 66/66, Ruby 57/57, Node.js 59/59, PHP 60/60, Python 63/63, Java 79/79, .NET 72/72, Rust 54/54 and C++ 61/61, with 10 checks not applicable. The C++ probe built google-cloud-cpp 3.14.2 on the adopted gcc index |
| `bash sdk-scorecard/test-score.sh` | Passed |
| `bash sdk-scorecard/test-tls.sh` on the final checkout | Passed in 153 s: every probe, the Rust and C++ probes among them, rejects the wrong-host certificate, and 32 client CA, SAN and origin transport cases pass |
| `bash scripts/check-docs.sh` | Passed |
| `just check-markdown` | 427 Markdown files and 2 generated views have no lint issues |
| `GCSM_DOCKER_NETWORK=container:<emulator> bash examples/cpp/run.sh` against the `ghcr.io/shiroemons/gcs-mimic:0.28.0` image, after the refresh was merged | The example image built google-cloud-cpp 3.13.0 for linux/arm64 on the adopted gcc index in 110 s, and the example created a bucket, uploaded, listed, downloaded and deleted an object and deleted the bucket |

All freshness checks ran with `GITHUB_TOKEN` set.

## memchr direct edge (2026-11-26)

Multipart and batch parsing reuse `memmem::Finder` from the already locked
`memchr` 2.8.3. The application selects `std` explicitly with default features
disabled. The resolved package, version and checksum are unchanged.

The [Cargo index](https://index.crates.io/me/mc/memchr) listed 2.8.3, published
2026-07-08, as the latest non-yanked stable release. Its minimum Rust version
is 1.61 and its license is Unlicense OR MIT. The [crate archive](https://static.crates.io/crates/memchr/memchr-2.8.3.crate)
is 99,165 bytes, SHA-256 `cf8baf1c55e62ffcace7a9f06f4bd9cd3f0c4beb022d3b367256b91b87513d98`.
The [upstream repository](https://github.com/BurntSushi/memchr) showed activity on 2026-08-10.

At `2026-11-26T10:41:50Z`, `cargo xtask dependencies check` reported
`memchr: CURRENT current=2.8.3 latest=2.8.3` and 142 `CURRENT` lines in all.
It exited 1 because three Go module checks reported `cloud.google.com/go/storage`
v1.71.1 available for their v1.71.0 pins. The run used unauthenticated registry requests.

## Typed errors on 2026-11-26

The [Cargo index](https://index.crates.io/th/is/thiserror) lists 2.0.21 as
the newest stable, non-yanked thiserror release. It was published on
2026-09-23. Both packages specify Rust 1.77 and the MIT or Apache-2.0
license. The [publisher's source](https://github.com/dtolnay/thiserror/tree/b1827ee06f81a7d7f954e676771e19a97f9f8e3b)
implements the derive with a matching procedural macro. That macro uses the
workspace's existing proc-macro2, quote and syn versions.

| Package | Compressed bytes | Archive SHA-256 |
| --- | ---: | --- |
| thiserror 2.0.21 | 29,021 | `09e52cb86a36cede5cb101bf8908837b3e4c6e5e59fe7fd85c23fb56200d189e` |
| thiserror-impl 2.0.21 | 21,637 | `fe5197923287db20a58125f0bc85c062f7f2c892de97b18c356f9efb14b28524` |

At 10:29:38 UTC, `cargo xtask dependencies check` reported thiserror 2.0.21
as `CURRENT`. It exited 1 because the Go facade, SDK suite and scorecard
each pin cloud.google.com/go/storage v1.71.0 and v1.71.1 is available.
At 10:35:45 UTC, `cargo xtask dependencies check --scope release` exited 0.

With both thiserror and memchr declared directly, the release-scoped check at
11:16:40 UTC exited 0 with 44 `CURRENT` lines. The full check at 11:18:32 UTC
reported 143 `CURRENT` lines, including both crates, and exited 1 for the same
three Go module updates.

## Catalog cancellation on 2026-11-26

The Cargo index listed `tokio-util` 0.7.20 as the latest stable, non-yanked
release. The MIT-licensed registry archive was 149,783 bytes and its SHA-256
matched the existing lockfile. The direct dependency disables default features
and enables no optional features.

`cargo xtask dependencies check --scope release` at 16:29:39 UTC exited 0 with
45 `CURRENT` lines. The full check at 16:25:20 UTC reported 144 `CURRENT`
lines, including `tokio-util`, and exited 1 because the three development Go
modules still pinned cloud.google.com/go/storage v1.71.0 while v1.71.1 was
available.

## Refresh: 2026-11-27

The scheduled full check on 2026-11-26 and a local full check on 2026-11-27 reported one development-only update, in three Go modules; the release-scoped check was current. This refresh adopts it.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| cloud.google.com/go/storage | v1.71.0 | v1.71.1 (changelog dated 2026-11-25, published to the Go proxy 2026-11-26T05:12:56Z, revision `84f687f56b6b7a30c2f0fc3ca77a2ae41f06aceb`, Go 1.26.0, 1,133,951-byte module zip) | `go`, `sdk-tests/go`, `sdk-scorecard/go` |

[Storage v1.71.1](https://github.com/googleapis/google-cloud-go/releases/tag/storage%2Fv1.71.1) contains only bug fixes. Among them, parallel composite uploads set a `DoesNotExist` precondition on their intermediate composes and fix part naming, generation pinning and encryption key handling; the HTTP writer honors `maxAttempts` and `RetryNever`; `SignedURL`, `GenerateSignedPostPolicyV4` and the default `SignBlob` honor the universe domain; and `DownloadDirectory` is confined with `os.Root` and rejects escaping or absolute symlinks. The others refine metrics and forward the universe domain and credentials to the Cloud Monitoring exporters. The release keeps its retraction of v1.25.0 through v1.27.0, still requires Go 1.26.0, the facade's `go` directive, and its LICENSE is byte-identical to v1.71.0. `go get` and `go mod tidy` raise only indirect requirements to the module's new minimums: `cloud.google.com/go/monitoring` to v1.31.0 and the `GoogleCloudPlatform/opentelemetry-operations-go` `exporter/metric` and `internal/resourcemapping` modules to v0.63.0 in all three modules, and genproto/googleapis/api to `v0.0.0-20261118221215-c8830f628b3f` in the facade and the scorecard probe; the SDK suite already required that revision. `go mod verify` passed in all three modules. `examples/go` stays on v1.70.0, as it is not tracked by the freshness check.

### Validation performed on 2026-11-27

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-27T02:40:14Z` | Exit 0 with 147 `CURRENT` lines and no updates or check errors, the three `cloud.google.com/go/storage` lines among them; composer:latest differs from the pinned index only on linux/riscv64, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-27T02:41:19Z` | Exit 0 with 45 `CURRENT` lines |
| `just check-sdk-clients` | Passed in 177 s. `go vet` passed and the Go suite passed 95 top-level tests on Storage v1.71.1, with the HTTPS-only V2 signing test skipped. The Go facade under `go test -race -tags integration`, its `go vet` and tests on Go 1.26.0, `go/sourceexport`, and the Java, .NET and Rust clients passed |
| `go vet ./...` and `go test -count=1 ./...` in `sdk-scorecard/go` | Passed |
| `bash sdk-scorecard/run.sh --out <dir> gcs-mimic` | Passed in 698 s with Score and Core both 100: Go 66/66 on Storage v1.71.1, among them `sdk.parallel_composite_upload`, Ruby 57/57, Node.js 59/59, PHP 60/60, Python 63/63, Java 79/79, .NET 72/72, Rust 54/54 and C++ 61/61, with 10 checks not applicable |
| `bash sdk-scorecard/test-tls.sh` | Passed in 103 s: every probe rejects the wrong-host certificate, and 32 client CA, SAN and origin transport cases pass |
| `just check` | Passed in 723 s, the host lint and the cross-target lint for x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu and x86_64-unknown-linux-musl reporting no new production violation |

The change touches no Rust source, container input or non-Go SDK input, so `just check-containers` and the Ruby, Node.js, Python and PHP SDK suites were not rerun. Both freshness checks ran with `GITHUB_TOKEN` set.

## Composer 2.11.3 index (2026-11-27)

After the Go refresh was pushed, the full check that the Dependency freshness workflow ran on it at 03:29 UTC reported the composer:2.11.3 index rebuilt under its unchanged tag; the tag still resolved to the previous index when the local check ran at 02:40 UTC. The workflow's `propose-image-refresh` job proposed the same rewrite in pull request 4. `cargo xtask dependencies update-images --checked-at 2026-11-27T03:31:00Z` rewrote the pins in `sdk-tests/php/run.sh`, `sdk-tests/php/README.md`, `sdk-scorecard/run.sh` and `sdk-scorecard/test-tls.sh` and the snapshot.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| composer:2.11.3 | index `sha256:4e5f671c4a5784b422c20fcb993a38da96529438889dbce40be27c452d18dd6d` | index `sha256:5b2137f112f939a92788ceb5e55f54859d9dbf467a44037cf7760bdda949f365`; it adds a linux/riscv64 manifest (`sha256:61fbed345f52b11c3318f00ee7a3f5cb9c67f4e1dba3805e9101dce8c0a00d1b`, built 2026-11-27T01:46:18Z), and every other platform manifest, linux/amd64 `sha256:00c34bf1…` and linux/arm64 `sha256:272b7632…` among them, is unchanged | `sdk-tests/php/run.sh`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh` |

composer:latest now resolves to the same index, so the check no longer prints the linux/riscv64 `INFO` line for it.

### Validation performed on 2026-11-27, for the Composer index

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-27T03:33:43Z` | Exit 0 with 147 `CURRENT` lines and no updates or check errors; composer:2.11.3 and composer:latest both report the adopted index, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-27T03:34:37Z` | Exit 0 with 45 `CURRENT` lines |
| `bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-php` | Passed. It pulled the adopted index; the PHP origin self-check, the migration scenario and the permissive and strict suites on PHP 8.5.13 with google/cloud-storage 2.7.0 passed, and the Go suite passed 95 top-level tests with the HTTPS-only V2 signing test skipped |
| `bash sdk-scorecard/test-tls.sh` | Passed in 117 s, the PHP probe among those that trust the fixture CA and reject the wrong-host certificate |

Both freshness checks ran with `GITHUB_TOKEN` set.

## Rust build image lookup (2026-11-29)

The scheduled full check has reported Rust 1.100.1 since 2026-11-28, and the Dockerfile cannot adopt it before the official `library/rust` image for it is published. The check now looks that image up after a Rust update: it replaces the version in the pinned tag, asks the registry for the index under the new tag, and prints whether the index is published on every declared platform. The new line does not change the exit code. Before any network access, the check also requires the pinned tag to start with the toolchain pin.

This change adopts no update and records no exception.

### Validation performed on 2026-11-29

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-29T05:32:56Z` | Exit 1 with 145 `CURRENT` lines. `rust: UPDATE_AVAILABLE current=1.100.0 latest=1.100.1` is followed by `rust 1.100.1 build image library/rust:1.100.1-slim-trixie: NOT_PUBLISHED`. The second update is the `library/rust:1.100.0-slim-trixie` index, rebuilt under its unchanged tag at 2026-11-28T16:44:47Z: `sha256:3b199fd6…` pinned, `sha256:24516ae4…` published. fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-29T05:34:08Z` | Exit 1 with 43 `CURRENT` lines, the same two updates and the same `NOT_PUBLISHED` line |
| Docker Hub registry, by hand | `registry-1.docker.io/v2/library/rust/manifests/1.100.1-slim-trixie` answered 404 with `MANIFEST_UNKNOWN`, and `1.100.0-slim-trixie` answered 200; the tag listing named no `1.100.1` tag |
| `cargo test --locked -p xtask` | Passed 209 library tests, with 13 `compatibility` and 3 `dependencies` integration tests |
| `cargo clippy --locked -p xtask --all-targets -- -D warnings` | Passed |
| `just check` | Passed in 340 s, with this section uncommitted. The host lint and the cross-target lint for x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu and x86_64-unknown-linux-musl reported no new production violation, and all 15 test binaries and the doctests passed |

The full check ran without `GITHUB_TOKEN`. A release-scoped run without it at `2026-11-29T05:33:50Z` exited 2 on an HTTP 403 from the GitHub API, the unauthenticated rate limit, so the recorded release-scoped run had `GITHUB_TOKEN` set.

## Rust 1.100.1 publication lag (2026-11-29)

Rust 1.100.1 was released on 2026-11-27 ([release](https://github.com/rust-lang/rust/releases/tag/1.100.1)), and the scheduled full check has reported it since 2026-11-28. It is not adopted, because Docker Hub has no `library/rust` image for it yet: the check reports `rust 1.100.1 build image library/rust:1.100.1-slim-trixie: NOT_PUBLISHED`, and the registry answers 404 with `MANIFEST_UNKNOWN` for that tag. The Dockerfile builds with the `library/rust` image whose tag names the pinned toolchain, and the check fails when the two differ, so `rust-toolchain.toml` cannot move on its own.

The exception in the [dependency snapshot](../../../compatibility/dependency-status.json) defers the `rust` input of `rust-toolchain.toml`, `1.100.0` to `1.100.1`, until its review date of 2026-12-06. It changes no pin.

Rust is a release input, so `--scope release` refuses the exception. The tag workflow runs that check before it builds, so no release can be published until 1.100.1 is adopted. Adoption waits for the build image line to report `PUBLISHED` with both declared platforms. It then moves the toolchain pin, the `rust-version` of the application, the Rust SDK suite, the scorecard and the example, and the build image with its index digest, and runs the suites on the new compiler.

The full check also reports the `library/rust:1.100.0-slim-trixie` index, rebuilt under its unchanged tag, and this change does not adopt it either. `cargo xtask dependencies update-images` rewrites that pin and its Debian snapshot, and the scheduled workflow proposes the rewrite.

### Validation performed on 2026-11-29, for the Rust exception

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-11-29T06:04:26Z` | Exit 1 with 145 `CURRENT` lines. `rust: DEFERRED current=1.100.0 latest=1.100.1 review_by=2026-12-06 manifest=rust-toolchain.toml` is followed by the `NOT_PUBLISHED` line, and the run ends with `DEFERRED: 1 updates deferred by recorded exceptions, earliest review_by 2026-12-06; dependencies are not all current`. The exit status comes from the rebuilt `library/rust:1.100.0-slim-trixie` index (`sha256:3b199fd6…` → `sha256:24516ae4…`). fake-gcs-server stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-11-29T06:05:26Z` | Exit 1 with 43 `CURRENT` lines. `rust: UPDATE_AVAILABLE current=1.100.0 latest=1.100.1` is followed by `EXCEPTION_REFUSED: rust in rust-toolchain.toml: an exception cannot defer a release input under --scope release; adopt 1.100.1 before releasing`, the same `NOT_PUBLISHED` line and the rebuilt index |
| `cargo test --locked -p xtask` | Passed 209 library tests, among them `dependencies::exceptions::tests::committed_exceptions_parse_and_name_manifests_the_check_reports`, which parses the committed exception, with 13 `compatibility` and 3 `dependencies` integration tests |

Both freshness checks ran with `GITHUB_TOKEN` set. A full check without it at `2026-11-29T06:04:13Z` stopped with exit 2 on an HTTP 403 from the GitHub API, the unauthenticated rate limit, after it had already printed the same `DEFERRED` line.

## Image digest refresh: 2026-11-29T12:03:33Z

`cargo xtask dependencies update-images` found these images rebuilt under an unchanged version tag. The checks of the pull request that adopts them are the validation; this record does not establish a result by itself.

| Input | Previous | Proposed | Changed manifests |
| --- | --- | --- | --- |
| rust:1.100.0-slim-trixie | `sha256:3b199fd6db7d709274df56565b8f4003f9e30d7bfcff9d53148c86053b7855e2` | `sha256:24516ae4487ab804e3db145c93f7240e58e225587ab9b7c62ea31a218727bf67` | None on the declared platforms |

## Rust 1.100.1

Rust 1.100.1 was released on 2026-11-27 ([announcement](https://blog.rust-lang.org/2026/11/27/Rust-1.100.1/)). The official stable channel manifest, dated 2026-11-27, names `1.100.1 (20ddd0171 2026-11-25)`. Its only listed change fixes a regression in which some types were not inferred as implementing `Iterator` ([rust-lang/rust#166229](https://github.com/rust-lang/rust/issues/166229)). Docker Hub published `library/rust:1.100.1-slim-trixie` at 2026-11-30T22:46Z, and the full check on 2026-12-01 reported `rust 1.100.1 build image library/rust:1.100.1-slim-trixie: PUBLISHED digest=sha256:67cf051fdb723de30d10e8814b77dcbf8b4cb4ed9db58c2b7f9ffe2c3a4c1322`. This change adopts it and removes the exception recorded in [Rust 1.100.1 publication lag](#rust-11001-publication-lag-2026-11-29).

| Input | Previous | Adopted |
| --- | --- | --- |
| Toolchain (`rust-toolchain.toml`) | 1.100.0 | 1.100.1, with rustfmt and clippy |
| `rust-version` of the application, `sdk-tests/rust`, `sdk-scorecard/rust` and `examples/rust` | 1.100.0 | 1.100.1 |
| Build image `rust:<version>-slim-trixie` (`Dockerfile`, `sdk-scorecard/run.sh`, `sdk-scorecard/test-tls.sh`) | 1.100.0, index `sha256:24516ae4487ab804e3db145c93f7240e58e225587ab9b7c62ea31a218727bf67` | 1.100.1, index `sha256:67cf051fdb723de30d10e8814b77dcbf8b4cb4ed9db58c2b7f9ffe2c3a4c1322`; linux/amd64 `sha256:6a8589f7477584a6dc4e8a573a3469fd8ce973e6c8124089da5bf37820d1c780`, linux/arm64 `sha256:4e4881bdd28ccff20817061dbc2a2d40c1086887ef3a28f9255020012b9a241c` |
| musl guard in `xtask/src/release.rs` | `rustc 1.100.0` | `rustc 1.100.1` |

### Inputs reviewed for Rust 1.100.1

- The linux/amd64 and linux/arm64 manifests of the new tag are also those of `slim-trixie`. Both images report `rustc 1.100.1 (20ddd0171 2026-11-25)` and `cargo 1.100.1 (3acc79c0c 2026-11-05)` and record the Debian snapshot `20261123T000000Z`, the one already pinned, so the musl, socat and chromium pins stay the same.
- The new index has no linux/riscv64 image yet, while `slim-trixie` has one. The project declares only linux/amd64 and linux/arm64, so the check reports `slim-trixie` as `CURRENT` on the declared platforms with an `INFO` line for linux/riscv64. If a later rebuild under the same tag adds linux/riscv64, the scheduled image refresh proposes the new index.
- `src/ci/docker/scripts/musl.sh` sets `MUSL=musl-1.2.5` at both the `1.100.0` and the `1.100.1` tags of rust-lang/rust. The bundled musl source archive and notices therefore stay the same, and only the toolchain guard advances.
- rustup installed 1.100.1 for aarch64-apple-darwin, with the x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu and x86_64-unknown-linux-musl targets for the cross-target lint, so the pin runs on the development host. No edition was released, so the crates stay on edition 2024.

### Validation performed on 2026-12-01

| Command or check | Result |
| --- | --- |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Passed on rustc 1.100.1 with no warning; no source change was needed |
| `cargo clippy --locked --all-targets -- -D warnings` in `sdk-tests/rust`, `sdk-scorecard/rust` and `examples/rust` | Passed |
| `just pre-push` | Passed in 16m55s in one invocation. The Rust and shell checks took 9m52s: 4260 Rust tests in 15 binaries and the doctests, 0 failed, 1 ignored, and the production lint gate reported 0 new production violations and 0 ratcheted findings on the host and on `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl`. The SDK suites took 54 s: Go, Ruby, Node.js (9.x and 8.x), Python, PHP, Java, .NET (net10.0 and net11.0) and Rust passed; the Rust suite compiled with 1.100.1, and `official-rust-http` and `arrow-object-store` passed. Skipped by their own conditions: Go `TestV2RSASignedTransfers` and Node.js `node-https-trust-and-hostname` need HTTPS, and `node-strict-authorization` runs in the strict profile only. The container checks took 6m09s: the `linux/amd64` and `linux/arm64` images built from the new build image, and each passed all seven smoke checks |
| `bash sdk-scorecard/test-tls.sh` | Passed in 80 s. The Rust probe built in the new image and installed socat there from the pinned snapshot; every probe rejected the wrong-host certificate, and 32 client CA, SAN and origin transport cases passed |
| `cargo xtask dependencies check` at `2026-12-01T00:50:00Z` | Exit 1 with 143 `CURRENT` lines. `rust: CURRENT current=1.100.1 latest=1.100.1`, `library/rust:1.100.1-slim-trixie` is `CURRENT`, and `slim-trixie` is `CURRENT` on the declared platforms, differing only on linux/riscv64. No input is `DEFERRED`. fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-12-01T00:50:49Z` | Exit 1 with 44 `CURRENT` lines, rust and both Rust image tags among them |

Both checks report updates that this change does not adopt. The release input windows-sys 0.61.2 → 0.101.0, published 2026-11-30T18:04Z after the 2026-11-29 checks, is a new minor series of a 0.x crate; it is the only update in the release-scoped check. The full check also reports the development-only exec-maven-plugin 3.7.0 → 3.8.0 in both Java manifests and google.golang.org/genproto v0.0.0-20261123191846-1e707ab9fbc2 → v0.0.0-20261130183617-828f6ef09496 in the Go SDK suite. No exception is recorded for them.

The host's global tool manager sets `RUSTUP_TOOLCHAIN` to 1.100.0 in its shims, which `env -u RUSTUP_TOOLCHAIN` in the recipes does not undo, so the runs above put the rustup proxies first on `PATH`; every Rust build printed or required 1.100.1. Both freshness checks ran with `GITHUB_TOKEN` set. The `examples/rust` program was not run against a server, the full scorecard was not run, and the release builds of the eight native archives run only on a release tag.

## Refresh: 2026-12-01

After Rust 1.100.1, the full check reported three updates, one of them a release input. This refresh adopts all three.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| windows-sys | 0.61.2 | 0.101.0 (published 2026-11-30T18:04:42Z, MIT OR Apache-2.0, 2,520,717 compressed bytes, Rust 1.85) | `Cargo.toml`, `Cargo.lock` |
| org.codehaus.mojo:exec-maven-plugin | 3.7.0 | 3.8.0 (released 2026-11-29) | `sdk-tests/java/pom.xml`, `sdk-scorecard/java/pom.xml` |
| google.golang.org/genproto | v0.0.0-20261123191846-1e707ab9fbc2 | v0.0.0-20261130183617-828f6ef09496 (revision `828f6ef094965b75d6d5d3b968c268f363746e60`, published to the Go proxy 2026-11-30T18:36:17Z, Go 1.26.0) | `sdk-tests/go/go.mod` |

[windows-rs release 101](https://github.com/microsoft/windows-rs/releases/tag/101) gives every crate of the project the same version, which is why windows-sys jumps from 0.61 to 0.101. For windows-sys the release lists regenerated raw bindings with updated linking support and edition 2024 on the previous metadata baseline, and raises the minimum Rust to 1.85. The application uses only constants, flags and functions from `Win32::Foundation` and `Win32::Storage::FileSystem`, and its Windows tests use `Win32::System::Console` and `Win32::System::Threading`; the Windows target type-checks against the new bindings without a source change. windows-sys 0.101.0 depends on windows-link 0.101.0 (MIT OR Apache-2.0, 7,084 compressed bytes, Rust 1.85), so Cargo.lock gains both packages for the application's direct edge. tokio, mio, socket2, rustix and errno still require windows-sys 0.61, which keeps 0.61.2 with windows-link 0.2.1, and ring keeps 0.52.0. Both archives match the checksums Cargo.lock records.

[exec-maven-plugin 3.8.0](https://github.com/mojohaus/exec-maven-plugin/releases/tag/3.8.0) adds a background mode and a stop goal for `exec:java`, an argument file for `exec:exec`, and stops calling `Thread.stop()`; it keeps the Maven 3.9.0 and Java 8 minimums. The Java suite runs its program with `exec:exec` and sets none of the changed options; the scorecard declares the plugin but starts its probe with `java` directly. `dependencies.lock` records only the dependency graph, so it does not change. `examples/java`, which the freshness check does not track, stays on 3.6.4.

`go get` and `go mod tidy` in `sdk-tests/go` raise only `genproto/googleapis/api` and `rpc` to `v0.0.0-20261123191846-1e707ab9fbc2`, as indirect requirements. The other Go modules require genproto only indirectly and are not tracked for it, so they are unchanged.

### Validation performed on 2026-12-01, for the refresh

| Command or check | Result |
| --- | --- |
| `cargo clippy --workspace --all-targets --locked --offline --target x86_64-pc-windows-msvc -- -D warnings`, as `scripts/check-cross.sh` runs it | Passed against windows-sys 0.101.0 with no warning |
| `go mod verify` in `sdk-tests/go` | All modules verified |
| `just check` | Passed in 510 s: 4260 Rust tests in 15 binaries and the doctests, 0 failed, 1 ignored; the production lint gate reported 0 new production violations and 0 ratcheted findings on the host and on `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl` |
| `just check-sdk` | Passed in 31 s. The Go suite passed on the new genproto, with the HTTPS-only `TestV2RSASignedTransfers` skipped; the Java suite ran `exec:3.8.0:exec`; the Ruby, Node.js, Python, PHP, .NET and Rust suites also passed |
| `bash sdk-scorecard/java/run.sh build` | Passed |
| `cargo xtask dependencies check` at `2026-12-01T01:36:02Z` | Exit 0 with 147 `CURRENT` lines and no updates, deferrals or check errors; `slim-trixie` differs from the pinned index only on linux/riscv64, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-12-01T01:36:55Z` | Exit 0 with 45 `CURRENT` lines |

Windows code is only type-checked on the development host; the tests and the link against the new bindings run natively in the Foundation checks' portability job on `windows-2025`. The Cargo.lock change reaches only Windows targets, so `just check-containers` was not rerun after this refresh. Both freshness checks ran with `GITHUB_TOKEN` set.

## Image digest refresh: 2026-12-01T02:07:26Z

`cargo xtask dependencies update-images` found these images rebuilt under an unchanged version tag. The checks of the pull request that adopts them are the validation; this record does not establish a result by itself.

| Input | Previous | Proposed | Changed manifests |
| --- | --- | --- | --- |
| rust:1.100.1-slim-trixie | `sha256:67cf051fdb723de30d10e8814b77dcbf8b4cb4ed9db58c2b7f9ffe2c3a4c1322` | `sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578` | None on the declared platforms |

### Validation performed on 2026-12-01, for the Rust index

After the refresh above was pushed, the Dependency freshness workflow reported at 01:50:19 UTC that `library/rust:1.100.1-slim-trixie` resolved to a new index; the local full check had matched the pinned index at 01:36 UTC. The new index adds a linux/riscv64 manifest (`sha256:fa2c221d20722d670a386396b469212eb96f3ff7497a6c5ce0bfc002e3d2c79c`), and every other platform manifest, linux/amd64 `sha256:6a8589f7…` and linux/arm64 `sha256:4e4881bd…` among them, is unchanged. The images that `just pre-push` built and smoke-tested earlier that day are therefore the ones this index selects on the declared platforms. `slim-trixie` names the same index, so the check no longer prints the linux/riscv64 `INFO` line for it, and the Debian snapshot read from the image stays `20261123T000000Z`.

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-12-01T02:07:50Z` | Exit 0 with 147 `CURRENT` lines and no updates, deferrals or check errors; fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-12-01T02:08:43Z` | Exit 0 with 45 `CURRENT` lines |

Both freshness checks ran with `GITHUB_TOKEN` set.

## Node 24.23.0 (2026-12-01)

Before 1.0.0 was tagged, the full check reported the `node:24-trixie-slim` moving tag as `UPDATE_AVAILABLE` on linux/amd64 and linux/arm64, while the pinned `node:24.22.3-trixie-slim` index stayed `CURRENT`. The release-scoped check, which skips this development-only input, exited 0. The tag had moved to [Node 24.23.0](https://github.com/nodejs/node/releases/tag/v24.23.0), the LTS minor release published 2026-11-30T23:07:40Z, which is not a security release. This refresh adopts it as the strict recipe browser's base in `scripts/strict-recipe-browser.sh`.

| Input | Previous | Adopted |
| --- | --- | --- |
| node:24.22.3-trixie-slim → node:24.23.0-trixie-slim | `sha256:4d00acb4bcc42c454c4eb801526f7ad7f772ea3bd4fd168c5cc2e384abcbb9d4` | `sha256:83079001d4ca6bf276035aa1c7b819b9542fc87a858a4fdc52ccc014bbf92143`: linux/amd64 `sha256:efb444a6c8b45a1ebdd70974912147dc2be917714174f52334e236aa23c0e3a6`, linux/arm64 `sha256:e15e72fc8f40ddf1deb29db954332e0adb07315af71fcccbeb5d252381d1840a` |

Both platform images were built on 2026-12-01 from docker-node revision `124c15078a1583bc7507428f416af056abb0ee2b`, and `24.23.0-trixie-slim` and `24-trixie-slim` name the same index. The linux/arm64 image reports `v24.23.0` and Debian 13.8, and its apt sources name the snapshot `20261123T000000Z`, the one `scripts/install-chromium.sh` reads, so the pinned Chromium 156.0.8078.79-1~deb13u1 does not change. The strict recipe browser check is the only user of this image; it runs as part of the 1.0.0 release gates on the commit that adopts the image.

### Validation performed on 2026-12-01, for the Node image

| Command or check | Result |
| --- | --- |
| `cargo xtask dependencies check` at `2026-12-01T03:53:12Z` | Exit 0 with 147 `CURRENT` lines and no updates, deferrals or check errors; `node:24.23.0-trixie-slim` and `node:24-trixie-slim` resolve to the pinned index, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-12-01T03:54:06Z` | Exit 0 with 45 `CURRENT` lines |

Both freshness checks ran with `GITHUB_TOKEN` set.

## Image digest refresh: 2026-12-05T11:57:08Z

`cargo xtask dependencies update-images` found these images rebuilt under an unchanged version tag. The checks of the pull request that adopts them are the validation; this record does not establish a result by itself.

| Input | Previous | Proposed | Changed manifests |
| --- | --- | --- | --- |
| gcc:16.2.0-trixie | `sha256:b560ecf8f694944afa8137ba7462a73f75bb799880535fcd7e0dfc890ba8b27a` | `sha256:05005d4d1cb504925eb8241930b9fb8c8ade4b09d031b14943781391d6086cde` | linux/amd64, linux/arm64 |

## Refresh: 2026-12-06

The scheduled Dependency freshness run of 2026-12-05 (run 47517041684) failed with `UPDATE_AVAILABLE` for the buildkit-syft-scanner and gcc indexes and for development-only SDK pins, and the local full check on 2026-12-06 added memchr 2.8.4, published at 02:05 UTC that day. This refresh adopts every update except the two Java ones, which Maven cannot resolve yet and which are recorded as exceptions. The gcc index is the [image digest refresh above](#image-digest-refresh-2026-12-05t115708z), taken from its pull request. The refresh also updates the locked Rust graphs within their requirements and fixes the 107 open [Dependabot alerts](security-advisory-alerts.md#first-alerts-2026-12-06).

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| memchr | 2.8.3 | 2.8.4 (published 2026-12-06T02:05:54Z, Unlicense OR MIT, 99,413 compressed bytes, revision `9a179612d1a5`) | `Cargo.toml`, `Cargo.lock` |
| docker/buildkit-syft-scanner:stable-1 | `sha256:873a7458c3c8ac8e32c7b796c10e1600b07b963d2aa000a72a2d97aaaa2d6315` | `sha256:a190379321cf51fba8c284a1834555b55e7bf58d577d574db23370461defc430`, buildkit-syft-scanner 1.13.0 of 2026-11-24 on Syft v1.57.2 | `.github/workflows/ghcr.yaml` |
| Google.Cloud.Storage.V1 | 5.0.0 | 5.1.0 (published 2026-12-03, Apache-2.0, 295,772 nupkg bytes) | `sdk-tests/dotnet`, `sdk-scorecard/dotnet` |
| google-cloud-storage (PyPI) | 3.17.2 | 3.17.3 (uploaded 2026-12-04, Apache-2.0, 349,397 wheel bytes) | `sdk-tests/python`, `sdk-scorecard/python` |
| cryptography | 50.0.2 | 51.0.1 (uploaded 2026-12-04, Apache-2.0 OR BSD-3-Clause) | `sdk-tests/python`, `sdk-scorecard/python` |
| google-cloud-storage (RubyGems) | 1.62.2 | 1.63.0 (published 2026-12-03, Apache-2.0, 113,664 compressed bytes) | `sdk-tests/ruby`, `sdk-tests/ruby/active_storage`, `sdk-scorecard/ruby` |
| google-apis-iamcredentials_v1 | 0.28.0 | 0.29.0 (published 2026-12-05, Apache-2.0) | `sdk-tests/ruby/active_storage` |
| google.golang.org/genproto | v0.0.0-20261130183617-828f6ef09496 | v0.0.0-20261202194610-22e8acf14972 (revision `22e8acf14972b1e77276d9d96f73e5d7924eda28`, published to the Go proxy 2026-12-02T19:46:10Z, Go 1.26.0) | `sdk-tests/go/go.mod` |

memchr 2.8.4 refactors the SIMD vector layer under the memmem finder that multipart and batch parsing use. buildkit-syft-scanner 1.13.0 moves to Syft v1.57.2; its linux/amd64 and linux/arm64 manifests were created on 2026-11-24.

Google.Cloud.Storage.V1 5.1.0 lists one change, which sets the universe domain from the credentials in `UrlSigner`; the suites sign with explicit local credentials and the default universe. The two lockfiles change only that package.

google-cloud-storage 3.17.3 honors `GOOGLE_CLOUD_UNIVERSE_DOMAIN` in the REST client, passes `universe_domain` in `generate_signed_post_policy_v4` and sends gRPC keepalive pings on `AsyncGrpcClient` channels. cryptography 51.0.0 compiles its wheels with OpenSSL 4.1.1, deprecates DSA, rejects overlapping buffers in the `*_into` methods and requires CFFI 2.1.1 on Python 3.15, which the locks already hold; 51.0.1 fixes two Fernet regressions of 51.0.0. The suites use cryptography only through google-auth's RSA signer. `uv lock --upgrade` also moves certifi, charset-normalizer, google-api-core 2.45.0, google-auth 2.63.3, google-crc32c 1.9.1, idna, opentelemetry-api 1.46.1 and, in the scorecard, grpcio and grpcio-status 1.86.0.

google-cloud-storage 1.63.0 for Ruby adds bucket IP filter support, forwards `copy_source_acl` in `Bucket#restore_file`, resolves `create_bucket` `default_acl` and streams gzip decompression on download; its gemspec dependencies match 1.62.2, and `Bucket#update` still sends a PUT, which `sdk-tests/ruby/https.rb` checks. google-apis-iamcredentials_v1 0.29.0 is regenerated from discovery revision 20260630 with generator 0.19.3. `bundle lock --update` resolves the three Gemfiles to the newest releases their pins allow, among them addressable 2.10.0, googleauth 1.17.10, json 3.2.0, jwt 3.4.0 and, for Active Storage, rack 3.2.9 and prism 2.1.0.

The two genproto regenerations since the previous pin touch `googleapis/chromeos/moblab` and leave `googleapis/storage/v1`, which the Go suite imports, unchanged; `go mod tidy` keeps genproto/googleapis/api and rpc at v0.0.0-20261123191846-1e707ab9fbc2.

### Locked Rust graphs

`cargo update` resolves the application workspace, the Rust SDK suite, the scorecard probe and the example to the newest versions their requirements allow; no manifest changes. In the application lock it moves 31 packages and adds prettyplease 0.3.0, which prost-build 0.14.6 uses beside the 0.2.37 that tonic-build and tonic-prost-build keep; among the moved packages are rustls 0.23.46 → 0.23.48, rustls-webpki 0.103.17, rustls-pki-types 1.16.0, http 1.5.0 → 1.6.0, h2 0.4.21, mio 1.2.5, cc 1.13.0, regex 1.13.2, prost-build 0.14.6 and itertools 0.15.0. The committed gRPC code still matches the generator.

rustls 0.23.47 fixes a TLS 1.3 early-data record alignment check. 0.23.48 deprecates the ring provider because ring has no post-quantum key exchange. The emulator keeps ring rather than adding AWS-LC's C build to every release target, so `src/tls.rs` and the gRPC TLS test client name the provider under a reasoned `#[expect(deprecated)]`; its local TLS listeners keep offering classical key exchange only.

http 1.6.0 refuses non-ASCII bytes in `HeaderValue`'s string constructors (`from_str`, `parse` and `TryFrom` of a string); the byte constructor still admits them. Six sites build a value from text that may hold UTF-8, which earlier releases passed through: custom metadata on XML media responses, XML response overrides, batch part headers, the JSON and XML resumable initiations' `Location`, which repeats the raw request target, and a POST policy's `success_action_redirect`. Only the XML response-override test failed after the update; a review of every string-built header value found the others. A raw UTF-8 query or path would have failed the initiation with a 400 after the session was created, and a raw UTF-8 redirect URL was refused as not absolute. All six now build the value through `http_header::utf8_value`, and new tests cover a non-ASCII custom metadata value on XML GET and HEAD, a non-ASCII batch part header, JSON and XML initiations with raw UTF-8 targets whose session URIs complete the upload, and a raw UTF-8 redirect URL on every policy variant. Fixed metadata, CORS values, etags, hashes and dates are ASCII by validation or construction and keep the string constructors.

### Java exceptions

google-cloud-storage 2.80.0 and google-auth-library-oauth2-http 1.59.0 reached Maven Central on 2026-12-05 with the google-cloud-java v1.98.0 release, but on 2026-12-06 Maven Central answered 404 for artifacts they require, among them gax 2.92.0, api-common 2.75.0, proto-google-cloud-storage-v2 2.80.0 and proto-google-common-protos 2.83.0; auth 1.59.0 needs api-common 2.75.0 through its parent POM. Maven cannot resolve either release, so the Java suite and scorecard keep google-cloud-storage 2.79.0 and auth 1.58.0. [googleapis/google-cloud-java#15458](https://github.com/googleapis/google-cloud-java/issues/15458), opened 2026-12-05, tracks the missing artifacts. The snapshot records both as exceptions with review by 2026-12-13; the full check reports them as `DEFERRED`, and the release-scoped check does not read the Java manifests.

### Not tracked by the freshness check

The examples keep their SDK pins (Java 2.76.0, Python 3.17.1, .NET 5.0.0, Ruby 1.62.2, Node.js 9.0.0), which the freshness check does not track; their lockfiles move only the packages the alerts name.

### Validation performed on 2026-12-06, for the refresh

| Command or check | Result |
| --- | --- |
| `cargo test -p gcs-mimic --test it_objects non_ascii_custom_metadata` with the `src/xml/mod.rs` change reverted | Failed with a 400, as the XML response-override test did after the update; passes with the change |
| The two session-URI tests in `tests/it_objects/non_ascii_session_uri_http.rs` and the raw UTF-8 redirect case of `every_policy_variant_preserves_created_xml_and_redirect_responses`, before their sites used `utf8_value` | Each failed with a 400: `Invalid session endpoint` for both initiations, and `success_action_redirect must be an absolute HTTP(S) URL.`; all pass after the change |
| `just check` on the final source | Passed in 577 s: 4265 Rust tests in 15 binaries and the doctests, 0 failed, 1 ignored; the production lint gate reported 0 new production violations and 0 ratcheted findings on the host and on `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl` |
| `just check-sdk` and `just check-sdk-clients` on the final source | Passed in 30 s and 56 s |
| `just check`, before the session URIs and the redirect moved to `utf8_value` | Passed: 4263 Rust tests in 15 binaries and the doctests, 0 failed, 1 ignored; the production lint gate reported 0 new production violations and 0 ratcheted findings on the host and on `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl`. A first run failed in the xtask test that reads the .NET suite's exact pin, which this refresh moves to 5.1.0 |
| `just check-sdk` | Passed in 51 s: the Go suite on the new genproto, with the HTTPS-only `TestV2RSASignedTransfers` skipped; Ruby 4.0.10 with google-cloud-storage 1.63.0; Node.js on both Storage majors, with the HTTPS-only cases skipped; Python 3.15.2 with google-cloud-storage 3.17.3; PHP; Java; .NET 5.1.0 on net10.0 and net11.0; Rust |
| `just check-sdk-clients` | Passed in 81 s, including the Go facade and `go/sourceexport` on its updated modules |
| `just check-active-storage-strict` | Exit 0 with `10 PASS, 0 FAIL` |
| `just check-active-storage` | Exit 1 with the documented default-authentication result, `1 PASS, 6 PASS_WITH_WORKAROUND, 1 FAIL`, where the guard refuses the request to `oauth2.googleapis.com`; its storage.yml recipe printed `11 PASS, 0 FAIL` and a passing production case |
| `bash sdk-scorecard/run.sh --out <scratch> gcs-mimic` | Exit 0 in 839 s: gcs-mimic scores 100 and core 100, every one of the 571 supported cases passing across the nine SDKs |
| `bash sdk-scorecard/test-score.sh`, `bash sdk-scorecard/test-tls.sh` | Both passed |
| `examples/go`, `examples/node`, `examples/python`, `examples/ruby` `run.sh` against a local memory-backend server | Each created a bucket, uploaded, listed, downloaded and deleted an object |
| `npm audit --package-lock-only` in the five npm lock directories | No vulnerability in any |
| `go mod verify` in `sdk-tests/go`, `examples/go` and `go/sourceexport`; `go vet` and `go test` in `go/sourceexport` | All modules verified; vet and tests passed |
| `just check-containers` | Passed in 460 s on linux/amd64 and linux/arm64 |
| `just check-client-containers` on a native linux/arm64 image built from this source | The Java, .NET and Node.js Testcontainers clients passed; the Node.js client ran with archiver-utils resolving glob 15.0.0 |
| linux/arm64 OCI build with the pinned `moby/buildkit:v0.35.1` builder and `--sbom generator=` the new scanner digest, as `.github/workflows/ghcr.yaml` sets them | Passed in 538 s; the attestation manifest holds an SPDX-2.3 document created by `Tool: syft-v1.57.2` and `Tool: buildkit-v0.35.1`, with the same single `sbom` package as the published 1.0.0 image's SBOM from Syft v1.51.0 |
| `cargo xtask dependencies check` at `2026-12-06T07:04:04Z` | Exit 0 with 144 `CURRENT` lines and no updates or check errors; google-cloud-storage in both Java manifests and google-auth-library-oauth2-http in the scorecard report `DEFERRED` with review_by 2026-12-13, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-12-06T07:05:04Z` | Exit 0 with 45 `CURRENT` lines |

The second, third and fourth rows ran on the final source. The first row and the rows from the second `just check` down ran before the session URIs and the redirect moved to `utf8_value`, a change found in review that alters only how a value holding non-ASCII bytes is built. The container, Testcontainers, SBOM, scorecard, Active Storage and example runs were not repeated for that change; the pull request's checks build and smoke-test both container platforms and run the Testcontainers clients on the final source. The Node.js strict suites print `MaxListenersExceededWarning` for the SDK's `PassThrough` streams; a run on the previous lockfiles printed the same warning, so the update does not introduce it. Both freshness checks ran with `GITHUB_TOKEN` set, and no manifest or lockfile changed after them.

## Image digest refresh: 2026-12-12T09:11:38Z

`cargo xtask dependencies update-images` found these images rebuilt under an unchanged version tag. The checks of the pull request that adopts them are the validation; this record does not establish a result by itself.

| Input | Previous | Proposed | Changed manifests |
| --- | --- | --- | --- |
| composer:2.11.3 | `sha256:5b2137f112f939a92788ceb5e55f54859d9dbf467a44037cf7760bdda949f365` | `sha256:7300b1d7254fa3d1db0d6b30f006f7898fc768f28db6720607cb66e59566032f` | linux/amd64, linux/arm64 |
| gcc:16.2.0-trixie | `sha256:05005d4d1cb504925eb8241930b9fb8c8ade4b09d031b14943781391d6086cde` | `sha256:ddbf0b2335b96f448abc6cbeec972da9b02a6ea9015b81445596d86bde4dcea2` | None on the declared platforms |

## Refresh: 2026-12-12

The local full check at 2026-12-12T08:56:54Z exited 1 with `UPDATE_AVAILABLE` for ten direct Rust dependencies, the `moby/buildkit:latest`, `node:24-trixie-slim`, `curlimages/curl:latest`, `composer:2.11.3` and `gcc:16.2.0-trixie` images and development-only SDK pins, and it reported both Java exceptions as `EXCEPTION_OUTDATED`: google-cloud-java v1.99.0 published google-cloud-storage 2.81.0 and google-auth-library-oauth2-http 1.60.0, and Maven resolves them. This refresh adopts every update except Python 3.15.3, which no released uv can install yet and which is recorded as an exception, and closes the two Java exceptions. The composer and gcc indexes are the [image digest refresh above](#image-digest-refresh-2026-12-12t091138z). govulncheck then found x/net advisories reachable in the four checked Go modules, which the refresh also fixes; no Dependabot alert was open.

| Input | Previous | Adopted | Where |
| --- | --- | --- | --- |
| getrandom | 0.4.3 | 0.4.4 (published 2026-12-07, MIT OR Apache-2.0, 50,582 compressed bytes) | `Cargo.toml`, `Cargo.lock` |
| hyper | 1.13.0 | 1.13.1 (published 2026-12-07, MIT, 177,145 compressed bytes) | `Cargo.toml`, `Cargo.lock` |
| hyper-util | 0.1.21 | 0.1.22 (published 2026-12-09, MIT, 129,314 compressed bytes) | `Cargo.toml`, `Cargo.lock` |
| rusqlite | 0.43.0 | 0.44.0 (published 2026-12-10, MIT, 184,928 compressed bytes), with libsqlite3-sys 0.41.0 and SQLite 3.55.0 | `Cargo.toml`, `Cargo.lock` |
| serde | 1.0.229 | 1.0.230 (published 2026-12-08, MIT OR Apache-2.0, 83,171 compressed bytes, Rust 1.71) | `Cargo.toml`, `Cargo.lock` |
| serde_json | 1.0.154 | 1.0.157 (published 2026-12-07, MIT OR Apache-2.0, 160,492 compressed bytes) | `Cargo.toml`, `Cargo.lock`, `sdk-scorecard/rust` |
| socket2 | 0.6.5 | 0.6.7 (published 2026-12-11, MIT OR Apache-2.0, 61,162 compressed bytes) | `Cargo.toml`, `Cargo.lock` |
| tokio | 1.54.1 | 1.54.2 (published 2026-12-11, MIT, 988,252 compressed bytes) | `Cargo.toml`, `Cargo.lock`, `sdk-tests/rust`, `sdk-scorecard/rust` |
| tonic, tonic-prost, tonic-prost-build | 0.14.9 | 0.14.10 (published 2026-12-10 from revision `d58edc2d0013`, MIT, 121,226, 8,159 and 16,028 compressed bytes) | `Cargo.toml`, `src/grpc/codegen/Cargo.toml`, `Cargo.lock` |
| moby/buildkit | v0.35.1, `sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c` | v0.35.2, `sha256:806a47f64ca083ba5729962932a9a5221cce2caf09948e20e671161835091f0c` (released 2026-12-10) | `.github/workflows/ghcr.yaml` |
| node | 24.23.0-trixie-slim, `sha256:83079001d4ca6bf276035aa1c7b819b9542fc87a858a4fdc52ccc014bbf92143` | 24.24.0-trixie-slim, `sha256:dba4ec110a0d6a2f5c030319586a231e634325e344b80577e25f9cbf303aa6f7` (created 2026-12-09) | `scripts/strict-recipe-browser.sh` |
| curlimages/curl | 8.23.0, `sha256:3fb7e13e5d179a845c97d78204f3f1064d1907037f26a3ebf91710571151fd93` | 8.24.0, `sha256:7e4453d5b75226300a567e6b7b865d8c0da503d1550bbf5cd57849d69c8d9d4c` (built 2026-12-09) | `scripts/smoke-containers.sh`, `scripts/strict-recipe-browser.sh`, the getting-started and signed URL guides |
| Go toolchain | go1.27.4 | go1.27.5 (released 2026-12-08) | `go`, `go/sourceexport`, `sdk-tests/go`, `sdk-scorecard/go` |
| google.golang.org/api | v0.317.0 | v0.318.0 (Go proxy 2026-12-10T21:56:06Z, revision `4d74b6ed5c02`) | `go`, `sdk-tests/go`, `sdk-scorecard/go` |
| google.golang.org/grpc | v1.85.0 | v1.86.0 (Go proxy 2026-12-11T09:00:37Z, revision `a25e0fe9530f`) | `sdk-tests/go`, `sdk-scorecard/go` |
| google.golang.org/genproto | v0.0.0-20261202194610-22e8acf14972 | v0.0.0-20261208174415-ec42e8b014cb (revision `ec42e8b014cb`) | `sdk-tests/go` |
| golang.org/x/sys | v0.50.0 | v0.51.0 (revision `705e4ffdf943`) | `go/sourceexport` |
| golang.org/x/net (indirect) | v0.63.0, and v0.58.0 in `go/sourceexport` | v0.65.0 (Go proxy 2026-12-09T17:49:23Z, revision `58ee280cb858`) | the four checked Go modules |
| google-cloud-storage (Maven) | 2.79.0 | 2.81.0 (google-cloud-java v1.99.0 of 2026-12-11, Apache-2.0, 1,581,502 jar bytes) | `sdk-tests/java`, `sdk-scorecard/java` |
| google-auth-library-oauth2-http | 1.58.0 | 1.60.0 (BSD-3-Clause, 410,730 jar bytes) | `sdk-scorecard/java` |
| Maven | 3.10.2 | 3.10.3 (released 2026-12-10) | `sdk-tests/java`, `sdk-scorecard/java` |
| .NET SDK | 11.0.100, and LTS 10.0.404 | 11.0.101 (runtime 11.0.1), and LTS 10.0.405 (runtime 10.0.16), both released 2026-12-08 | `sdk-tests/dotnet`, `sdk-scorecard/dotnet` |
| google-auth-library (npm) | 11.3.4 | 11.4.0 (published 2026-12-08, Apache-2.0) | `sdk-tests/node`, `sdk-scorecard/node`, `sdk-tests/testcontainers/node` |
| google-cloud-storage (PyPI) | 3.17.3 | 3.18.1 (uploaded 2026-12-10, Apache-2.0, 349,872 wheel bytes) | `sdk-tests/python`, `sdk-scorecard/python` |
| google/cloud-storage (PHP) | 2.7.0 | 2.8.0 (published 2026-12-09, Apache-2.0, revision `e1c98bfd5f4a`) | `sdk-tests/php`, `sdk-scorecard/php` |
| google-apis-iamcredentials_v1 | 0.29.0 | 0.30.0 (published 2026-12-06, Apache-2.0) | `sdk-tests/ruby/active_storage` |
| Bundler | 4.1.1 | 4.1.2 (published 2026-12-09, MIT, 424,960 gem bytes) | `sdk-tests/ruby`, `sdk-tests/ruby/active_storage`, `sdk-scorecard/ruby` |

### Release inputs

tokio 1.54.2 fixes runtime aborts and lost driver state when a waker or a dropped panic payload panics. hyper 1.13.1 keeps the write order of a `100 Continue` after a buffered body and propagates an early HTTP/2 end of stream on body reads. hyper-util 0.1.22 makes the HTTP version detection of `server::conn::auto` honor the HTTP/1 header read timeout. serde_json 1.0.157 validates `RawValue` contents deserialized from a map and bounds nested `RawValue` recursion. serde 1.0.230 raises its declared minimum Rust from 1.56 to serde_derive's 1.71. getrandom 0.4.4 reads macOS randomness through `CCRandomGenerateBytes` in place of `getentropy`. socket2 0.6.7 adds socket options and platforms the emulator does not use. Their packaged license texts are unchanged.

buildkit v0.35.2 is a security release with nine advisory fixes; it builds the published images, so it is adopted at once. Node 24.24.0 is the LTS security release of 2026-12-09 on Debian 13.8; its apt snapshot is unchanged, so the pinned Chromium of the strict recipe browser stays. curl 8.24.0, released 2026-12-09, runs on Alpine 3.25.0.

### rusqlite 0.44.0

rusqlite 0.44.0 bundles SQLite 3.55.0 through libsqlite3-sys 0.41.0 (MIT, 2,822,461 compressed bytes, Rust 1.88.0), and hashlink moves to 0.12.3. Two API changes need code changes:

- `ToSql::to_sql` now writes the value into an `Assign` instead of returning a `ToSqlOutput`. Every catalog binding (revisions, bucket keys, project IDs, string and integer enums, opaque IDs, JSON columns, timestamps, page limits, cursors and digests) moved to `assign_int`, `assign_transient_text`, `assign_transient_blob` or the inner value's own `to_sql`. The tests that compared a `ToSqlOutput` now bind the value with `SELECT ?1` and read back what SQLite received.
- `ffi::Error::extended_code` is now a `NonZeroI32`; `src/cause/source.rs` and five tests read it through `get()`.

libsqlite3-sys is no longer optional in rusqlite, which leaves the `bundled`, `cache` and `fallible_uint` features used here unchanged. SQLite 3.55.0 adds the `SQLITE_LIMIT_CTES` limit, makes `PRAGMA integrity_check` detect surplus partial-index entries and `quick_check` out-of-order primary keys in `WITHOUT ROWID` tables, and raises the default `SQLITE_MAX_MMAP_SIZE`; the catalog uses none of the changed SQL behavior. The packaged MIT texts and the SQLite public-domain notice that the release notices copy are unchanged.

### rustls 0.23.49 and TLS key exchange

`cargo update` moves rustls from 0.23.48 to 0.23.49, which deprecates the builders that take the process-default crypto provider. Only the TLS protocol-version test in `tests/it_process/tls.rs` used one; it now names the ring provider like the gRPC TLS test client, under a reasoned `#[expect(deprecated)]`.

rustls 0.23.49 also changes how a TLS 1.3 server chooses its key exchange group: it ranks the groups both sides support and takes the strongest, instead of the one the client sent a key share for. With the ring provider that is P-384, so a client that supports P-384 but sends only an X25519 key share gets a HelloRetryRequest and one more round trip. `openssl s_client -tls1_3` with OpenSSL 4.1.1 against a native HTTPS listener shows the change:

| Client groups | Build on main (rustls 0.23.48) | This refresh (rustls 0.23.49) |
| --- | --- | --- |
| OpenSSL defaults | One ClientHello, X25519 | Two ClientHellos, P-384 |
| `X25519:P-256:P-384` | One ClientHello, X25519 | Two ClientHellos, P-384 |
| `X25519:P-256` | One ClientHello, X25519 | One ClientHello, X25519 |

The handshake still succeeds and the certificate checks are unchanged; the HTTPS SDK and TLS tests below pass. Keeping X25519 first would mean restricting the offered groups, which this refresh does not do.

### tonic 0.14.10 release notices

tonic-prost and tonic-prost-build 0.14.10 still omit their license text, so the release notices keep supplying the repository-root `LICENSE` of the publishing revision. `distribution/notices/grpc-rust-d58edc2d/LICENSE` replaces the 0.14.9 copy; it is byte-identical to that revision's `LICENSE` and to the one tonic 0.14.10 packages, and `xtask/src/release.rs` names 0.14.10 and revision `d58edc2d0013a5a8644209555423416ce4594202`. tonic 0.14.10 requires hyper 1.13.1 and fixes request-stream handling in its codec: a cancelled request no longer ends with `END_STREAM`, a unary request must hold exactly one message, and a body that ends partway fails with `INTERNAL`. `scripts/check-grpc-codegen.sh` regenerates the committed code byte for byte with tonic-prost-build 0.14.10.

### Go modules and x/net

Go 1.27.5 is a security release; the MIME table and Unicode inputs that `mime.tsv` derives from are unchanged. API v0.318.0 regenerates the Discovery clients, and `storage/v1` moves from revision 20261111 to 20261117 with comment changes only; it raises cloud.google.com/go/auth to v0.24.5, enterprise-certificate-proxy to v0.3.26 and gax-go to v2.27.1 indirectly. gRPC v1.86.0 bounds request buffering in the experimental `grpc.Server.ServeHTTP`, which the suites do not use, and raises the Envoy go-control-plane pseudo-version and go-spiffe v2.8.2. The genproto regeneration leaves `googleapis/storage/v1` and `v2` unchanged.

On the updated modules govulncheck reported GO-2026-7051 (IDNA Punycode CPU use) as reachable through x/net v0.63.0 in `go`, `sdk-tests/go` and `sdk-scorecard/go`, and through x/net v0.58.0 in `go/sourceexport`, which fake-gcs-server v1.56.1 requires, together with GO-2026-6603, GO-2026-6610, GO-2026-6611, GO-2026-6612 and GO-2026-6617. x/net v0.65.0, the newest release, fixes these and GO-2026-7052 and still declares `go 1.26.0`, so `go/go.mod` keeps its Go 1.26.0 floor. It raises x/crypto to v0.61.0, x/sys to v0.51.0, x/text to v0.45.0 and, in `go/sourceexport`, x/sync to v0.25.0; their LICENSE files are unchanged. govulncheck then reports no vulnerability in any of the four modules. The freshness check does not list indirect requirements, so this update comes from the vulnerability scan rather than from the check.

| Module | Go proxy | Revision | Zip bytes | SHA-256 |
| --- | --- | --- | --- | --- |
| golang.org/x/net v0.65.0 | 2026-12-09T17:49:23Z | `58ee280cb858adbec19a82a7ed60523faa49953b` | 1,876,996 | `b3aebf558583782a18b000993e0c0c0322fd011db5170718cc4650a4c4dab36b` |
| golang.org/x/crypto v0.61.0 | 2026-12-09T16:39:07Z | `f33c338f61b1cad377791ecdce4b6579c668a2cc` | 2,196,105 | `65d1f92aa6115ad9e15e0e636e2ab81ec10e3975a91c648a42b63183cc2c0bc0` |
| golang.org/x/text v0.45.0 | 2026-12-09T16:00:18Z | `346443b15d82f965be8286a70809d5659a06a55c` | 7,338,630 | `548fc71c2caac7220b40ec9df5dd11f66f75879f9e27e674804825fb008521a0` |
| golang.org/x/sys v0.51.0 | 2026-12-02T16:01:19Z | `705e4ffdf943cc1b235b125c5665d767d9e58a57` | 2,122,536 | `10f9cb628114e11cc863455fadc93013e1b666dc99267c37eb9125dabab4b02c` |
| golang.org/x/sync v0.25.0 | 2026-10-15T16:17:03Z | `1f920df1e8fcf601d1aaf0f2ea500e1d2ccce105` | 26,257 | `c27da17d7e217dec0c2f8c715e5ce2b92815fa76fc08da13c41a73dd6a67dfe0` |

### Java exceptions closed

[googleapis/google-cloud-java#15458](https://github.com/googleapis/google-cloud-java/issues/15458), which tracked the artifacts that the v1.98.0 release left unpublished, closed on 2026-12-11, and Maven Central serves the artifacts that 2.80.0 required. The v1.99.0 release followed the same day, so the Java suite and scorecard skip 2.80.0 and adopt google-cloud-storage 2.81.0, and the scorecard auth 1.60.0, which that release resolves with google-auth-library-credentials 1.60.0. 2.80.0 omits credentials and the quota project on signed URL uploads and resolves the default host from the configured universe domain; 2.81.0 lets a read session send its first reads in the open request. Both `dependencies.lock` files are rewritten; among the transitive moves are gax 2.93.0, api-common 2.76.0, google-cloud-core 2.83.0 and Guava 33.8.0-jre, grpc-grpclb leaves the graph and opentelemetry-semconv-incubating 1.41.0-alpha joins it. `Storage.restore` still takes only a `BlobId`, so the scorecard's soft-deleted bucket restore case stays unsupported for Java with the reason naming 2.81.0. Both exception records are removed.

### Other SDKs

google-auth-library 11.4.0 changes only its version and a type comment in the published package. The npm locks also move gaxios 8.4.0, gcp-metadata 9.3.0, google-logging-utils 2.4.0 and the paginator, promisify and, for Storage 8, projectify, retry-request and teeny-request releases; teeny-request 11.2.0 now sets `Content-Length` for string and buffer bodies. The Testcontainers lock keeps its glob override and moves minimatch to 11.0.12.

google-cloud-storage 3.18.1 for Python adds enterprise storage class constants and closes the asynchronous bidirectional write stream when opening it fails, which leaked pending tasks; `uv lock --upgrade` also moves google-api-core 2.46.1, google-auth 2.63.5, google-cloud-core 2.9.1, idna 3.22 and protobuf 7.37.0.

google/cloud-storage 2.8.0 for PHP requires google/cloud-core ^1.74.3, so a full `composer update` rewrote both locks: 15 of the 26 packages move, among them Guzzle 8.7.0, guzzlehttp/psr7 3.6.1, google/auth v1.56.0, google/gax v1.52.1, grpc/grpc 1.86.0 and google/protobuf v5.37.0, still under Apache-2.0, BSD-3-Clause and MIT only. Signed URLs and POST policies now use `storage.<universeDomain>`, which is the default universe here, and `Bucket::object()` still drops `softDeleted`, as the suite's comment notes.

Bundler 4.1.2 refuses an unchecksummed platform gem for a ruby-only lockfile row in frozen mode. `bundle lock --update` moves google-apis-core 1.4.4, google-apis-storage_v1 0.72.0, faraday 2.16.0, json 3.3.0 and signet 0.22.4 in the three Ruby locks, and retriable across a major version from 4.2.0 to 5.0.2, which google-apis-core 1.4.4 now allows; retriable 5 freezes `Retriable.config`, which no suite changes. google-apis-iamcredentials_v1 0.30.0 changes only its version and changelog.

### Python 3.15.3 deferred

python.org published Python 3.15.3 on 2026-12-08, but the Python suite and scorecard run on uv-managed CPython, and no released uv can install it: uv 0.13.6 answers `No download found for request: cpython-3.15.3-macos-aarch64-none`, and the download metadata of uv 0.13.14, the newest release, lists CPython 3.15 only through 3.15.2. uv added 3.15.3 on its main branch in [astral-sh/uv#23535](https://github.com/astral-sh/uv/pull/23535) after that release. Both `.python-version` files keep 3.15.2, and the snapshot records one exception for each with review by 2026-12-19, so the full check reports them as `DEFERRED`.

### Locked Rust graphs on 2026-12-12

`cargo update` resolves the application workspace, the Rust SDK suite, the scorecard probe and the example to the newest versions their requirements allow. Besides the direct dependencies above, the application lock moves libsqlite3-sys 0.41.0, hashlink 0.12.3, rustls 0.23.49, mio 1.2.6, cc 1.14.0, indexmap 2.15.0 and tracing-core 0.1.37, among others. The example keeps its `tokio = "=1.54.1"` pin, so its lock moves only within it.

### Not tracked by the freshness check on 2026-12-12

The examples keep their SDK and toolchain pins, which the freshness check does not track: `examples/go` stays on go1.27.4, `examples/dotnet` on SDK 11.0.100 and `examples/node` on google-auth-library 11.3.4. `examples/go` resolves x/net v0.61.0, which GO-2026-7051 and GO-2026-7052 also affect; no Dependabot alert names it, so it is left for the next refresh, like other example-only moves.

### Validation performed on 2026-12-12, for the refresh

| Command or check | Result |
| --- | --- |
| `just check` | Passed: 4265 Rust tests in 15 binaries and the doctests, 0 failed, 1 ignored; the production lint gate reported 0 new production violations and 0 ratcheted findings on the host and on `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu` and `x86_64-unknown-linux-musl` |
| `just check-sdk` | Passed in 62 s: the Go suite on go1.27.5, API v0.318.0 and gRPC v1.86.0, with the HTTPS-only `TestV2RSASignedTransfers` skipped; Ruby 4.0.10 with Bundler 4.1.2; Node.js on both Storage majors with google-auth-library 11.4.0, with the HTTPS-only cases skipped; Python 3.15.2 with google-cloud-storage 3.18.1; PHP 8.5.13 with google/cloud-storage v2.8.0; Java 2.81.0; .NET on net10.0 and net11.0; Rust on Tokio 1.54.2 |
| `just check-sdk-clients` | Passed in 64 s, including the Go facade and `go/sourceexport` on x/net v0.65.0 |
| `just check-active-storage-strict` | Exit 0 with `10 PASS, 0 FAIL` |
| `just check-active-storage` | Exit 1 with the documented default-authentication result, `1 PASS, 6 PASS_WITH_WORKAROUND, 1 FAIL`, where the guard refuses the request to `oauth2.googleapis.com`; its storage.yml recipe printed `11 PASS, 0 FAIL` and a passing production case |
| `bash sdk-scorecard/run.sh --out <scratch> gcs-mimic` | Exit 0 in 659 s: gcs-mimic scores 100 and core 100, every one of the 571 supported cases passing across the nine SDKs |
| `bash sdk-scorecard/test-score.sh`, `bash sdk-scorecard/test-tls.sh` | Both passed |
| `bash scripts/check-grpc-codegen.sh` | Passed: the committed gRPC code matches tonic-prost-build 0.14.10 |
| `cargo test --test it_process -- tls` and the `openssl s_client` comparison above | 37 passed; the comparison ran against native HTTPS listeners of this source and of main |
| `govulncheck -test ./...` (govulncheck 1.8.0) in `go`, `go/sourceexport`, `sdk-tests/go` and `sdk-scorecard/go` | No vulnerabilities found in any module |
| `go mod tidy -diff` and `go mod verify` in the four Go modules; the Go facade with `-race` and with Go 1.26.0; `go/sourceexport` and `sdk-scorecard/go` tests | Clean, all modules verified, and every test passed |
| `npm audit --package-lock-only` in `sdk-tests/node`, `sdk-tests/node/storage-8`, `sdk-scorecard/node` and `sdk-tests/testcontainers/node` | No vulnerability in any |
| `examples/rust/run.sh` against a local memory-backend server | Created a bucket, uploaded, listed, downloaded and deleted an object |
| `just check-containers` | Passed in 412 s on linux/amd64 and linux/arm64, with the curl 8.24.0 peer |
| linux/arm64 build with the pinned `moby/buildkit:v0.35.2` builder, as `.github/workflows/ghcr.yaml` runs it, then `scripts/smoke-containers.sh --image` on that image | Built in 153 s; every smoke stage passed |
| linux/arm64 OCI build with the same builder and `--sbom generator=` the pinned scanner | The attestation manifest holds an SPDX-2.3 document created by `Tool: syft-v1.57.2` and `Tool: buildkit-v0.35.2`, with the same single `sbom` package as before, and SLSA provenance |
| `scripts/strict-recipe-browser.sh` on that image | Passed in 73 s on `node:24.24.0-trixie-slim` with the pinned Chromium |
| `just check-client-containers` on that image | The Java, .NET and Node.js Testcontainers clients passed |
| `cargo xtask dependencies check` at `2026-12-12T09:40:37Z` | Exit 0 with 145 `CURRENT` lines and no updates or check errors; the Python toolchain of both Python manifests reports `DEFERRED` with review_by 2026-12-19, and fake-gcs-server v1.56.1 stays `PINNED_REFERENCE` |
| `cargo xtask dependencies check --scope release` at `2026-12-12T09:41:38Z` | Exit 0 with 45 `CURRENT` lines |

The Go, Java, .NET, Node.js, Python, PHP, Ruby and Active Storage suites also ran on their new pins while each ecosystem was updated, before the final runs above. The Active Storage rows and the govulncheck, Go module and npm audit rows ran on the final manifests but before a change to a test in `src/storage/catalog/sql.rs` and the documentation and snapshot edits; that change compiles only into tests, so the server they ran is unchanged. Both freshness checks ran with `GITHUB_TOKEN` set, and no manifest or lockfile changed after them.

## Image digest refresh: 2026-12-19T13:47:25Z

`cargo xtask dependencies update-images` found these images rebuilt under an unchanged version tag. The checks of the pull request that adopts them are the validation; this record does not establish a result by itself.

| Input | Previous | Proposed | Changed manifests |
| --- | --- | --- | --- |
| node:24.24.0-trixie-slim | `sha256:dba4ec110a0d6a2f5c030319586a231e634325e344b80577e25f9cbf303aa6f7` | `sha256:fc3d17e5f2086c620cceb5410af6a7b1e44e6e3079865fbd991101784c896fe6` | linux/amd64, linux/arm64 |
| rust:1.100.1-slim-trixie | `sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578` | `sha256:bdf548b9314415469f081d13981d641e7720fb716ca288af2006993cdf8fd819` | linux/amd64, linux/arm64 |
| gcc:16.2.0-trixie | `sha256:ddbf0b2335b96f448abc6cbeec972da9b02a6ea9015b81445596d86bde4dcea2` | `sha256:ac62156e769ef6745079f7d0accc378a151e7cdd408af62df38d557ca3aa79b1` | linux/amd64 |
| Debian snapshot for socat | `20261123T000000Z` | `20261218T000000Z` | Read from the new image |
| Debian snapshot for musl | `20261123T000000Z` | `20261218T000000Z` | Read from the new image |
| Debian snapshot for chromium | `20261123T000000Z` | `20261218T000000Z` | Read from the new image |

## Refresh: 2026-12-19

The [weekly run](https://github.com/shiroemons/gcs-mimic/actions/runs/50469371273) found a newer protoc and package and image updates. The local check at 13:46:14 UTC found 46 update lines and two Python deferrals. The Rust and GCC indexes changed again after the weekly run. The image table above records the digests used here.

| Input | Previous | Adopted |
| --- | --- | --- |
| httpdate | 1.0.3 | 1.0.4 |
| tonic, tonic-prost, tonic-build and tonic-prost-build | 0.14.10 | 0.14.11 |
| protoc | 36.2 | [37.1](https://github.com/protocolbuffers/protobuf/releases/tag/v37.1) |
| Go Storage, API and scorecard IAM | v1.71.1, v0.318.0, v1.15.1 | v1.72.0, v0.319.0, v1.16.0 |
| Go genproto revision | `ec42e8b014cb` | `5f09e1c32006` |
| Rust SDK Storage, Auth and object_store | 1.22.0, 1.19.0, 0.14.2 | 1.23.0, 1.20.0, 0.14.3 |
| Rust scorecard GAX, IAM v1 and WKT | 1.15.0, 1.13.0, 1.11.0 | 1.16.0, 1.14.0, 1.12.0 |
| Java Storage and scorecard Auth | 2.81.0, 1.60.0 | 2.82.0, 1.61.0 |
| C++ Storage and CMake | 3.14.2, 4.5.1 | 3.15.0, 4.5.2 |
| Node.js Storage, Auth and Testcontainers | 9.0.0, 11.4.0, 12.2.2 | 9.1.0, 11.4.1, 12.2.3 |
| CPython and Python Storage | 3.15.2, 3.18.1 | 3.15.3, 3.18.2 |
| PHP Storage, Composer and PHP | 2.8.0, 2.11.3, 8.5.13 | 2.8.1, 2.11.4, 8.5.14 |
| Ruby Storage, including Rails Active Storage | 1.63.0 | 1.63.1 |

The [snapshot](../../../compatibility/dependency-status.json) records sizes, hashes and revisions. The application lock also updates autocfg, block-buffer, cc, smallvec and tracing. The tonic crate and the [publishing revision's LICENSE](https://github.com/grpc/grpc-rust/blob/d993440cf0f035a86931e6f7dfaae35fbfe2eaa3/LICENSE) both match the notice supplied for tonic-prost and tonic-prost-build. Regenerating with protoc 37.1 adds only `clippy::double_must_use` to the three generated service modules. The vendored protobuf definitions stay unchanged.

[uv 0.13.15](https://github.com/astral-sh/uv/releases/tag/0.13.15) added managed CPython 3.15.3 downloads. Both Python manifests now require at least that version. uv 0.14.0 installed 3.15.3 on macOS arm64, closing both exceptions. Testcontainers 12.2.3 dropped archiver, removing the need for the glob override. Both PHP locks update Guzzle 8.7.0 to 8.8.1 for [GHSA-jxpx-53gf-mvvw](https://github.com/guzzle/guzzle/security/advisories/GHSA-jxpx-53gf-mvvw) and guzzlehttp/psr7 to 3.7.0.

### Verification on 2026-12-19

| Check | Result |
| --- | --- |
| `cargo xtask dependencies check` at 13:57:14 UTC | Exit 0, 147 `CURRENT`, fake-gcs-server v1.56.1 `PINNED_REFERENCE`, no updates or deferrals |
| `cargo xtask dependencies check --scope release` at 13:58:04 UTC | Exit 0, 45 `CURRENT` |
| Rust checks in `just check` | Host and cross-target lint passed. The 15 test binaries passed 4,265 tests and ignored one opt-in Pub/Sub emulator test. All four doctests passed. |
| `cargo check --workspace --all-targets --locked` and `bash scripts/check-grpc-codegen.sh` | Passed, including the proto checksums and byte-for-byte regeneration |
| `go mod verify` | Passed in go, sdk-tests/go and sdk-scorecard/go |
| `composer audit --locked` | No advisories in either PHP lock |
| `govulncheck -test ./...` with 1.8.0 | No vulnerabilities reported in go, go/sourceexport, sdk-tests/go or sdk-scorecard/go |
| npm audit | No vulnerabilities reported in the three updated locks |
| `go -C go test -race -count=1 ./cmd/sdk-guard` | Passed, including the session URL and foreign origin checks |
| `GOTOOLCHAIN=go1.26.0 go -C go test -count=1 ./cmd/sdk-guard` | Passed on the minimum supported Go version |
| `bash scripts/sdk-go.sh --with-rust` | 96 Go tests passed and the HTTPS-only V2 signing test skipped. Official Rust passed with 5 HTTP and 4 gRPC calls. Arrow passed with 6 HTTP and 5 gRPC calls. Neither client had a blocked request. |
| `scripts/sdk-go.sh --with-ruby --with-node --with-python --with-php --with-clients` | The Go facade and source adapter, Ruby, Node.js on both majors, Python, PHP, Java and .NET on both frameworks passed. The HTTP run skipped HTTPS-only cases. The Rust stage failed before the guard change described below and passed in the separate run above. |
| `GCSM_SDK_SCHEME=https bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-ruby --with-node --with-python --with-php` | Passed, including Go V2 signing and the Node.js strict HTTPS cases |
| `just check-active-storage-strict` | 10 passed, 0 failed |
| `scripts/smoke-containers.sh --image <image> linux/arm64` and `just check-client-containers <image>` | The arm64 smoke test and Java, .NET and Node.js Testcontainers scenarios passed on the same image |
| `just check-container linux/amd64` | Build and smoke test passed |
| `scripts/strict-recipe-browser.sh` | Passed on the rebuilt Node image with the pinned Chromium |
| `bash sdk-scorecard/test-score.sh` | Passed, including the case catalog, scoring and rejection of invalid evidence |
| `bash sdk-scorecard/test-tls.sh` | All 32 TLS checks passed |
| `bash sdk-scorecard/run.sh --out <scratch> gcs-mimic` | All 571 scored cases passed across nine SDKs. Ten cases lacked a public SDK API and were excluded. Both the core and full scores were 100. |
| `bash scripts/test-grpc-codegen.sh` | Accepted matching sources and rejected changed inputs, stale code and leftover files |

Rust Storage 1.23.0 validates the session URL against the SDK endpoint. The HTTP backend and the test guard listen on different loopback ports, so the original forced resumable upload failed with `ValidateUrlError(UnexpectedOrigin)`. The guard now checks the backend origin before returning the session under its own origin. The SDK still validates the URL and transfers the payload through the guard. No emulator listener or public URL behavior changed.

## Image digest refresh: 2026-12-26T14:03:14Z

`cargo xtask dependencies update-images` found these images rebuilt under an unchanged version tag. The checks of the pull request that adopts them are the validation; this record does not establish a result by itself.

| Input | Previous | Proposed | Changed manifests |
| --- | --- | --- | --- |
| composer:2.11.4 | `sha256:d301f89c4b4af25be5c735b80cac42e3caaa06c638006b10fa81ab39c4d92646` | `sha256:e9b7acaf51666397cca0df2e570b7e1bf01a3bb8154737244025b6e215baaa0e` | None on the declared platforms |
| rust:1.100.1-slim-trixie | `sha256:bdf548b9314415469f081d13981d641e7720fb716ca288af2006993cdf8fd819` | `sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e` | None on the declared platforms |
| gcc:16.2.0-trixie | `sha256:ac62156e769ef6745079f7d0accc378a151e7cdd408af62df38d557ca3aa79b1` | `sha256:e2338072078aed0635b9e06de17d9fe2692adbd6d86515523e9f7cb635dc2e34` | linux/arm64 |

## Refresh: 2026-12-26

The [weekly check](https://github.com/shiroemons/gcs-mimic/actions/runs/51931404997) and the local check at 14:01:22 UTC both reported `rust 1.101.0 build image library/rust:1.101.0-slim-trixie: NOT_PUBLISHED`. Docker Hub also returned `not found` to `docker buildx imagetools inspect`. Keep Rust 1.100.1 and its rebuilt image together until the [1.101.0 release](https://blog.rust-lang.org/2026/12/24/Rust-1.101.0/) has an official image for both platforms. Review by 2027-01-02. The release gate stays blocked.

| Input | Previous | Adopted |
| --- | --- | --- |
| libc and thiserror | 0.2.191 and 2.0.21 | 0.2.192 and 2.0.24 |
| quick-xml | 0.42.0 | 0.43.0 |
| Tokio in the workspace, SDK suite and scorecard | 1.54.2 | 1.55.0 |
| mimalloc and libmimalloc-sys | 0.1.52 and 0.1.49 | 3.7.3 |
| Ruby and Bundler in all three suites | 4.0.10 and 4.1.2 | 4.1.0 and 4.1.4 |
| sqlite3 in Rails Active Storage | 2.10.2 | 2.11.0 |
| Go SDK genproto revision | `5f09e1c32006` | `6871568f69e5` |
| Node.js Testcontainers | 12.2.3 | 12.2.4 |
| Guzzle in the PHP example | 8.3.1 | 8.8.1 |

Microsoft now publishes the [Rust bindings](https://github.com/microsoft/mimalloc/tree/b6d7aea7fb5715860553ed358d8beccab6de7902/contrib/rust) with the allocator. Both published Cargo.toml.orig files match the v3.7.3 tag. The musl binary still selects `MiMalloc` without optional features. The wrapper adds the build dependency rustversion 1.0.23 (MIT OR Apache-2.0, 21,013 compressed bytes). The wrapper lacks a license file. Its supplied MIT text and the binding crate's nested `mimalloc/LICENSE` both match the tag's root LICENSE byte for byte.

The local check also found Testcontainers 12.2.4 after the weekly run. The PHP example is outside the detector. Its lockfile update addresses [GHSA-2g6w-c7gx-fxj8](https://github.com/guzzle/guzzle/security/advisories/GHSA-2g6w-c7gx-fxj8).

The host cross-check supplies its non-linking compiler stub for C++ as well as C because the new binding build script probes both. The container builds compile the actual allocator. On arm64, the strict signed GET returned the expected bytes before Docker made the port warning visible. The smoke check now retries the log lookup up to 30 times, still requiring the same warning.

Clippy on Rust 1.101.0 flagged three string conversions and the position of the bucket tests. Permissions, bucket generator entries and API bases now implement `FromStr` with their original validators. The bucket tests follow the production items in the same module.

### Verification on 2026-12-26

| Check | Result |
| --- | --- |
| `cargo xtask dependencies check` at 14:21:06 UTC | Exit 0, 146 `CURRENT`, fake-gcs-server v1.56.1 `PINNED_REFERENCE` and Rust `DEFERRED` |
| `cargo xtask dependencies check --scope release` at 14:21:07 UTC | Exit 1, 44 `CURRENT` and `EXCEPTION_REFUSED` for Rust 1.101.0 only |
| `cargo check --workspace --all-targets --locked` | Passed on Rust 1.100.1 |
| `just check` on Rust 1.100.1 | Passed on macOS arm64, including Windows and Linux GNU and musl cross-checks, documentation and shell checks. The 15 binaries passed 4,265 tests. One optional local Pub/Sub emulator test was ignored. All four doctests passed. |
| `cargo +1.101.0 clippy --workspace --all-targets --locked --offline -- -D warnings` and `cargo +1.101.0 xtask lint` | Passed on macOS arm64 with zero new production violations |
| `RUSTUP_TOOLCHAIN=1.101.0 bash scripts/check-cross.sh` with rustup first on PATH | Windows MSVC, Linux GNU and Linux musl x86_64 passed with zero new production violations |
| `bash sdk-scorecard/test-score.sh` | Passed the case catalog and scoring checks |
| `bash sdk-scorecard/run.sh --out "$TMPDIR/scorecard" gcs-mimic` | Nine SDKs passed 571 of 571 applicable cases, with 10 n/a. Score and Core were both 100/100. |
| `bash sdk-scorecard/test-tls.sh` | Passed all 32 client CA, SAN and origin transport checks |
| `bash scripts/check-grpc-codegen.sh` and `bash scripts/test-grpc-codegen.sh` | Passed. Protoc 37.1 remains the latest release and regenerated the committed sources byte for byte. |
| `go mod verify` and `govulncheck -test ./...` in sdk-tests/go | Modules verified. Govulncheck 1.8.0 reported no vulnerabilities. |
| `bash scripts/sdk-go.sh --with-ruby --with-node --with-python --with-php --with-java --with-dotnet --with-rust` with uv 0.14.0 | All eight HTTP suites passed. Go passed 96 top-level tests and skipped the HTTPS-only signing test. |
| `bash scripts/sdk-go.sh --with-python --with-php --with-clients` | Passed, including the Go facade and export adapter, Java, .NET on both frameworks, Rust and Arrow. Neither Rust client had a blocked request. |
| `GCSM_SDK_SCHEME=https bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-ruby --with-php` | Passed all 97 top-level Go tests, Ruby and PHP |
| `just check-active-storage-strict` | 10 passed, 0 failed |
| `just check-active-storage` | Exit 1. The [known default authorization case](../slices/sdk-active-storage-scenario.md#contract-and-acceptance) still fails because the guard blocks OAuth before connecting. One case passed and six passed with the documented workaround. All 11 emulator recipe checks and the production configuration check passed. |
| `just check-client-containers` on the arm64 image | Java, .NET on both frameworks and Node.js Testcontainers passed |
| `docker buildx build` and `bash scripts/smoke-containers.sh --image` for linux/arm64 and linux/amd64 | Both builds and smoke suites passed on an arm64 host, including persistence, 1,000 concurrent uploads, the strict local recipe and the full application example. The amd64 run used emulation. |
| PHP example | `composer audit --locked` found no advisories. The PHP example created, uploaded, listed, downloaded and deleted against the isolated arm64 container. |

## Refresh: 2027-01-02

The [weekly check](https://github.com/shiroemons/gcs-mimic/actions/runs/53284102099) reported `rust 1.101.0 build image library/rust:1.101.0-slim-trixie: PUBLISHED` on the review date of the Rust exception, together with the other updates below. This refresh adopts all of them and removes the exception, so no update or deferral remains.

| Input | Previous | Adopted |
| --- | --- | --- |
| Toolchain and `rust-version` of the application, Rust SDK suite, scorecard and example | 1.100.1 | [1.101.0](https://blog.rust-lang.org/2026/12/24/Rust-1.101.0/) |
| Build image `rust:<version>-slim-trixie` | 1.100.1, `sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e` | 1.101.0, `sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97` |
| `gcc:16.2.0-trixie` | `sha256:e2338072078aed0635b9e06de17d9fe2692adbd6d86515523e9f7cb635dc2e34` | `sha256:5738433af0b366a8cd0108c4e009c92c252d10c1123ac5383fd63133a670d1cf`, unchanged on the declared platforms |
| flate2 and hyper-util | 1.1.11 and 0.1.22 | 1.2.0 and 0.1.23 |
| serde_json in the workspace and scorecard | 1.0.157 | 1.0.158 |
| thiserror | 2.0.24 | 2.0.32 |
| Tokio in the workspace, SDK suite and scorecard | 1.55.0 | 1.55.1 |
| reqwest in the Rust scorecard | 0.13.5 | 0.13.6 |
| sqlite3 in Rails Active Storage | 2.11.0 | 2.12.0 |

The [snapshot](../../../compatibility/dependency-status.json) records sizes, hashes and revisions. The three Cargo locks also move their transitive packages to the newest releases their requirements allow.

- Both declared platforms of the new build image keep the Debian snapshot `20261218T000000Z`, so the musl, socat and chromium pins stay the same. `src/ci/docker/scripts/musl.sh` sets `MUSL=musl-1.2.5` at both the 1.100.1 and 1.101.0 tags of rust-lang/rust, so the bundled musl notices stay and only the release toolchain guard advances.
- flate2 1.2.0 adds an optional `sirocco` backend. The application keeps `rust_backend` without default features, so the locked graph gains no package.
- thiserror-impl now names `unicode-ident`, which the graph already locked through proc-macro2.
- sqlite3 2.12.0 restores precompiled gems for Ruby 4.1, so the lockfile lists the platform gems again.
- The Clippy findings of Rust 1.101.0 were fixed in the [previous refresh](#refresh-2026-12-26). No source change was needed beyond the guard.

### Verification on 2027-01-02

| Check | Result |
| --- | --- |
| `cargo xtask dependencies check` at 10:33:12 UTC | Exit 0, 147 `CURRENT`, fake-gcs-server v1.56.1 `PINNED_REFERENCE`, no updates or deferrals |
| `cargo xtask dependencies check --scope release` at 10:36:09 UTC | Exit 0, 45 `CURRENT` |
| `cargo check --workspace --all-targets --locked` | Passed on Rust 1.101.0 |
| `cargo fmt --all --check`, workspace Clippy with `-D warnings` and `cargo xtask lint` | Passed on macOS arm64 with zero new production violations |
| `bash scripts/check-cross.sh` | Windows MSVC, Linux GNU and Linux musl x86_64 passed with zero new production violations |
| `bash scripts/with-test-tmpdir.sh bash scripts/test-rust.sh` | The 15 binaries passed 4,265 tests. One optional local Pub/Sub emulator test was ignored. All four doctests passed. |
| `bash scripts/check-docs.sh`, `bash scripts/check-markdown.sh` and the shell self-tests of `just check` | Passed |
| Clippy with `-D warnings` in sdk-tests/rust, sdk-scorecard/rust and examples/rust | Passed on Rust 1.101.0 |
| `bash scripts/check-grpc-codegen.sh` | Passed, including byte-for-byte regeneration |
| `bash scripts/sdk-go.sh --with-ruby --with-node --with-python --with-php` | Passed. Go passed 96 top-level tests and skipped the HTTPS-only signing test. |
| `bash scripts/sdk-go.sh --with-clients` | Passed, including the Go facade and export adapter, Java, .NET on both frameworks, Rust and Arrow. Neither Rust client had a blocked request. |
| `GCSM_SDK_SCHEME=https bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-ruby --with-node --with-python --with-php` | Passed all 97 top-level Go tests, Ruby, Node.js, Python and PHP |
| `bash sdk-tests/ruby/active_storage/run-strict.sh` | 10 passed, 0 failed |
| `bash scripts/sdk-active-storage.sh` | Exit 1. The [known default authorization case](../slices/sdk-active-storage-scenario.md#contract-and-acceptance) still fails because the guard blocks OAuth before connecting. One case passed and six passed with the documented workaround. All 11 emulator recipe checks and the production configuration check passed. |
| `docker buildx build` and `bash scripts/smoke-containers.sh --image` for linux/arm64 | Passed on the new build image |
| Java, .NET and Node.js Testcontainers on the arm64 image | Passed |
| `bash sdk-scorecard/test-tls.sh` | Passed all 32 client CA, SAN and origin transport checks |
| `bash sdk-scorecard/run.sh --out "$TMPDIR/scorecard" gcs-mimic` | Nine SDKs passed 571 of 571 applicable cases, with 10 n/a. Score and Core were both 100/100. The Rust and C++ probes built in the new images. |
| `bash sdk-scorecard/test-score.sh` | Passed the case catalog and scoring checks |

The linux/amd64 image was not built or run locally. Under the development host's emulation, `rustc` in the amd64 images of both 1.100.1 and 1.101.0 stops with SIGSEGV, so the failure does not come from the new release. The Foundation checks container job builds and smoke-tests that platform on a native runner.
