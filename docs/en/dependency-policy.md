# Dependency and Rust version policy

<!-- markdownlint-configure-file {"MD013": false} -->

Status: project policy. The project has compiler pins, Cargo.lock, a bounded HTTP/TLS runtime, digest-pinned Docker inputs, a dated [dependency snapshot](../../compatibility/dependency-status.json), and Rust/Go/Ruby/Node.js/PHP/Python weekly detection tooling. The official Go JSON bucket SDK harness has its own pinned module graph and CI lane; Ruby HTTPS verification has a pinned gem graph. The official Node.js, Python and PHP SDK suites under `sdk-tests/` have their own exact pins and lockfiles; `just check-sdk` runs them with Node.js 24 or newer, with uv and the pinned `.python-version`, and with PHP inside the digest-pinned Composer image, so Docker is the only PHP prerequisite. Scheduled freshness runs have been observed since 2026-10-30; a run that finds an update fails until it is adopted or deferred under a recorded, in-date exception. Per-requirement progress is recorded only in the feature ledger.

## User requirement

The gRPC runtime uses tonic/tonic-prost and prost/prost-types, declared once in
the workspace manifest for the server and the `grpc-generated` crate that holds
the committed generated code; the workspace's `grpc-codegen` tool adds
tonic-prost-build only for explicit regeneration.
The freshness check enumerates every workspace member's direct dependencies from
locked Cargo metadata, so both runtime and generation dependencies are checked.
Ordinary application/Docker builds use committed code without protoc. Exact
versions, licenses, source sizes and provenance are recorded in the
[foundation contract](slices/grpc-v2-foundation.md).

Use the latest stable Rust and the latest suitable non-prerelease library releases at implementation start, and keep them current throughout development. A previous planning document's example versions must never silently become the dependency baseline.

This policy applies to runtime, build and test dependencies, official SDK example projects, compiler tooling and Docker base images. English is the canonical documentation language. User-facing implementation prompts can be Japanese; code, identifiers and commits remain English.

## Latest at a defined verification time

At bootstrap, at the beginning of each implementation slice, and immediately before a release, verify official upstream release information and package registries. Record the UTC check time and actual resolved versions. A development slice uses that verified snapshot; newly arriving releases become tracked updates, rather than changing a build midway through its execution.

The research baseline on 2026-10-21 includes the official announcement of **Rust 1.99.1**, released 2026-10-15. Re-check the stable channel when implementation begins. This dated fact must not be treated as an eternal version requirement or a prediction of a future release.

Official release source: <https://blog.rust-lang.org/2026/10/15/Rust-1.99.1/>

For each direct dependency, use its publisher-controlled release notes/repository and the official package registry metadata. Check package identity, stable/prerelease status, supported targets and compiler requirements. Do not infer the latest version from an old tutorial, a search snippet, or a model's memory.

## Rust toolchain, edition and supported compiler

Use the newest verified stable channel release. Nightly and beta are opt-in experimental CI lanes; they must not become a production requirement merely to use an unstable update command.

After verification, write the exact stable release number into rust-toolchain.toml, including the project's required components and targets. Record rustc -Vv, cargo -V and rustup show in build evidence. The checked-in toolchain file contains a concrete version, not a floating stable token.

Choose the newest edition supported by the selected stable toolchain and record it explicitly in Cargo.toml. Rust compiler versions and language editions are separate concepts: updating a compiler does not automatically migrate an existing crate's edition.

For this application, the default support policy is **current stable Rust only**. Set Cargo.toml rust-version to the oldest compiler that the project actually promises and verifies. Under the current-stable-only policy, advance that value with the verified toolchain baseline; do not preserve an older MSRV at the cost of holding back requested library upgrades. If a future separately published library needs a broader compiler support window, document and test that as a distinct product decision.

Sources:

- <https://doc.rust-lang.org/stable/book/appendix-07-nightly-rust.html>
- <https://rust-lang.github.io/rustup/overrides.html>
- <https://doc.rust-lang.org/edition-guide/editions/>
- <https://doc.rust-lang.org/cargo/reference/rust-version.html>

## Library selection and major-version upgrades

Select the latest non-prerelease release of each direct dependency that can satisfy the project's contract on its supported targets. A maintained 0.x release can be the correct current release; do not equate “stable selection” with “version 1.0 or greater.”

When the latest release is a breaking major, perform its required migration and relevant conformance/performance verification. Do not hide it behind an old caret range and claim the project is up to date. Review compatibility as a graph: HTTP, TLS, protobuf/gRPC, database bindings and their shared types sometimes require coordinated upgrades.

A normal cargo update changes the lockfile within the manifest's allowed requirements; it does not prove every library is at the newest major release. Update Cargo.toml constraints deliberately when adopting a breaking release. Do not depend on nightly-only cargo update --breaking for this stable-toolchain workflow.

Resolve transitive dependencies to the newest versions allowed by the selected dependency graph. If upstream requirements prevent a newer transitive major, do not force an incompatible override and call it a valid update. Prefer upgrading or replacing the direct dependency responsible, and record remaining constraints precisely.

Use only necessary crate features and dependencies. “Latest” does not mean enable every optional feature, install extra infrastructure or replace a smaller suitable dependency without a demonstrated reason.

The legacy signature adapter uses `httpdate` 1.0.4 for HTTP-date parsing.
It shares the parser with Hyper to avoid a second date grammar.
Parsing may normalize an accepted UTC spelling, but the verifier signs the
original date value. The [initial review](evidence/dependency-refresh.md#http-date-parser-direct-edge)
covers 1.0.3. The [dependency snapshot](../../compatibility/dependency-status.json)
records the current license, digest and size. The freshness check discovers
the direct dependency through locked Cargo metadata.

TCP keep-alive on accepted sockets promotes the already resolved `socket2` 0.6.5
to a direct dependency, because std and Tokio do not expose it. This adds no
resolved package or version. The
[dependency evidence](evidence/dependency-refresh.md#tcp-keep-alive-direct-edge)
records the license, package digest and size.

Multipart and HTTP batch parsing use the substring finder in `memchr` 2.8.4,
which was already locked at 2.8.3 when it became a direct dependency. The
[dependency snapshot](../../compatibility/dependency-status.json)
records the direct edge, package digest, license and compressed size.
The [freshness check](evidence/dependency-refresh.md#memchr-direct-edge-2026-11-26)
records the version comparison for the explicit `std` feature selection.

Catalog shutdown uses `tokio-util` 0.7.20's `CancellationToken`. The direct
edge disables default features and adds no feature or package to the locked
graph. The [dependency snapshot](../../compatibility/dependency-status.json)
records the registry checksum, license and compressed size.

Typed validation errors use `thiserror` 2.0.32 to derive their diagnostic
text and cause chains. Storage errors whose causes drive classification keep
their explicit conversions. The [dependency check and package review](evidence/dependency-refresh.md#typed-errors-on-2026-11-26)
cover the library and its matching procedural macro.

Builds for musl link `mimalloc` 3.7.3 and `libmimalloc-sys` 3.7.3 as the global allocator, because
musl's own allocator takes one global lock and made the container slower as threads were added.
Other targets keep their C library's allocator and do not resolve these packages. This replaces an
[earlier decision](evidence/scratch-runtime.md#throughput) against an allocator dependency; the
[original review](evidence/dependency-refresh.md#musl-allocator) explains the decision.
The [3.7.3 review](evidence/dependency-refresh.md#refresh-2026-12-26) covers the move to
Microsoft's Rust bindings and the license texts included in release artifacts.

`gcs-mimic buckets new` asks its questions with `inquire` 0.9.5, built with only its `crossterm`
backend; arrow-key lists need raw terminal input, which std does not offer. It adds 21 locked
packages. The published crate omits its license text, so release notices supply the reviewed
repository text. The
[dependency evidence](evidence/dependency-refresh.md#terminal-prompts-for-buckets-new) records the
license, package digests, the resolved packages and the binary size change.

Sources:

- <https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html>
- <https://doc.rust-lang.org/cargo/commands/cargo-update.html>

## Lockfiles and reproducibility

Commit Cargo.lock for the application and generate it with Cargo. Never manually edit resolved checksums or dependency records. Commit lockfiles for SDK example applications where their package manager supports them.

Normal CI and release builds use the committed lockfile, for example cargo build --locked and cargo test --locked. A drift/update job resolves newer versions in an isolated working copy, proposes the resulting manifest/lockfile change, and runs validation.

The exact Rust toolchain, complete dependency lockfile, source commit, build settings and base-image digests together define a reproducible release input. Reproducibility does not require leaving those inputs old: update them in reviewed, tested changes and preserve the resulting history.

Source: <https://doc.rust-lang.org/cargo/guide/cargo-toml-vs-cargo-lock.html>

## Go SDK toolchain and module graph

The [Go bucket harness](../../sdk-tests/go/README.md) pins the current stable Go
patch with a `toolchain` directive and its language series with an exact
`go MAJOR.MINOR.0` directive. Keep both: Go removes a redundant toolchain directive
when both specify the same patch. `actions/setup-go` reads the toolchain from
`sdk-tests/go/go.mod`; local Go can select/download it with `GOTOOLCHAIN=auto`.
The verified 2026-11-11 snapshot uses Go 1.27.4, Storage v1.70.0 and API client
v0.312.0. These are dated inputs, not permanent version requirements.

The published [`go/` module](../../go/README.md) is the exception to the language
series. Its `go` directive is the minimum a user's own module inherits, so it names
the oldest series that go.dev still lists as stable (`1.26.0` while 1.27 and 1.26 are
supported), and its `toolchain` directive keeps pinning the current stable patch for
this repository's own runs. The freshness check expects that oldest series for
`go/go.mod` only, and `scripts/sdk-go.sh` vets and tests the module with exactly the
release its directive names. When a dependency requires a newer series, the
directive follows it and the check reports the drift until the series ages out.

Commit `go.mod` and `go.sum`. Go's minimum version selection uses the manifest's
direct and indirect requirements; `go.sum` authenticates module content rather
than selecting versions. Ordinary CI uses that graph. The API client is a large
official generated module needed for options, iterators and error types; it also
requires an auth pseudo-version transitively. Do not replace upstream graph
constraints with incompatible overrides to remove that transitive pin.

Freshness detection reads every direct `require` from the manifest, including
single-line and grouped requirements. It checks the exact Go toolchain against
the latest stable official download metadata and the language baseline against
that release's major/minor series. It selects numeric stable module versions from
`proxy.golang.org` and excludes single versions and inclusive ranges retracted in
the highest release's `go.mod`, including self-retractions. Direct dependencies
are checked on the current module path; new majors are discovered through successive
`/v2`, `/v3`, etc. module paths (starting after an existing major suffix). A 404/410
ends discovery; other HTTP failures and transport/parse failures fail closed.
Pre-release-only paths do not count as stable updates. A direct requirement may
pin a pseudo-version only when its module publishes no tagged releases, as
`google.golang.org/genproto` does for the legacy Storage v1 stubs; it is then
compared with the proxy's `@latest` pseudo-version, and the module's first stable
release becomes the update target. Indirect requirements
remain graph constraints. Unsupported manifest directives fail explicitly.
The checker uses the same bounded curl path and exit statuses as Rust and needs
no Go installation. Unrecognized SDK ecosystems fail instead of being ignored.

Official sources checked on 2026-10-21:

- <https://go.dev/dl/?mode=json>
- <https://go.dev/doc/toolchain>
- <https://go.dev/ref/mod>
- <https://proxy.golang.org/cloud.google.com/go/storage/@latest>
- <https://proxy.golang.org/google.golang.org/api/@latest>
- <https://github.com/actions/setup-go/releases/tag/v7.0.0>

## Official Ruby SDK example dependencies

The local HTTPS scope adds `sdk-tests/ruby/Gemfile`, `Gemfile.lock` and
`.ruby-version`. The verified inputs are Ruby 4.1.0, checked on 2026-12-26,
Bundler 4.1.4, checked on 2026-12-26, and `google-cloud-storage` 1.63.1, checked on 2026-12-19. Commit the complete lockfile, including
checksums and `BUNDLED WITH`; do not infer the active Bundler version from the
host default. Run the isolated client workflow from
[`sdk-tests/ruby/README.md`](../../sdk-tests/ruby/README.md).
Rails Active Storage remains a separate compatibility scope. The scorecard
probe's `sdk-scorecard/ruby/Gemfile` pins the same versions with its own
lockfile and `.ruby-version`, and is checked the same way.

The freshness check reads the exact Ruby pin, direct Gemfile requirements,
resolved lockfile versions and Bundler pin. It compares Ruby with the official
downloads page's stable marker and gems with the official RubyGems versions
API, selecting numeric stable releases across major versions and excluding
prereleases and yanked entries. The versions API lists active releases; the
initial selection also checks the version-specific API's `yanked` field.
The supported manifest uses the official RubyGems source, exact gem pins and
`ruby file: ".ruby-version"`; unsupported directives or lockfile mismatches
fail explicitly. Metadata failures do not report `CURRENT`.
The checker uses the existing bounded curl path and needs no Ruby installation.

Official sources checked for Ruby and Bundler on 2026-12-26 and for `google-cloud-storage` on 2026-12-19:

- <https://www.ruby-lang.org/en/downloads.md>
- <https://rubygems.org/api/v1/versions/bundler.json>
- <https://rubygems.org/api/v2/rubygems/bundler/versions/4.1.4.json>
- <https://rubygems.org/api/v1/versions/google-cloud-storage.json>
- <https://rubygems.org/api/v2/rubygems/google-cloud-storage/versions/1.63.1.json>
- <https://guides.rubygems.org/rubygems-org-api/>

## Weekly update detection and bounded upgrade work

Since 0.8.0 the repository adds the separate `go/go.mod` facade and
`go/sourceexport/go.mod` capture modules, standalone Rust SDK Cargo graph,
Java Maven dependencies/plugins and Temurin/Maven pins, .NET NuGet/global.json,
and Node Testcontainers manifest; the Go scorecard probe's `sdk-scorecard/go/go.mod`
joined on 2026-11-11, and the C++ scorecard probe's `sdk-scorecard/cpp/Dockerfile`
and the Ruby scorecard probe's `sdk-scorecard/ruby/Gemfile` on 2026-11-15, while
`examples/go` and `examples/dotnet` stay outside detection. Until then the Ruby
probe's lockfile had stayed on Bundler 4.0.23 unnoticed. All twenty-two SDK
manifest snapshots are read by the same freshness check; an omitted declared
manifest, Ruby ones included, fails. Locks are checked
against actual direct pins, and standalone Cargo metadata remains locked and
offline after `cargo fetch --locked --manifest-path sdk-tests/rust/Cargo.toml`.
The capture's fake-gcs-server dependency is the fixed migration baseline: the
detector prints PINNED_REFERENCE plus the latest available version, rather than
silently upgrading the contract or labeling it an unexamined CURRENT input.

Maven package/plugin pins use literal supported XML and a separate dependency
graph lock. NuGet discovery follows the official semver2 registration resource,
checks listed stable releases and fails on invalid/paged metadata. Full Temurin
release names retain hotfix build components; the shorter API openjdk_version
field is insufficient. .NET uses the newest supported stable SDK across release
channels. The official .NET suite targets both the newest LTS runtime and that
SDK's own runtime (`net10.0` and `net11.0` with SDK 11.0.101), to keep proving
the long-term-support release while also checking the newest runtime. An SDK
installs only its own runtime, so the LTS runtime comes from the exact LTS SDK in
`sdk-tests/dotnet/.dotnet-lts-sdk-version`, which `actions/setup-dotnet` installs
beside the `global.json` SDK in CI. The detector compares that pin with the
latest SDK of its own supported LTS channel and fails when a target framework has
no pinned runtime or the pin no longer matches a target. The scorecard probe and
the example target only `net11.0`. Registry bodies, including gzip responses, retain the 8 MiB cap.
CI installs the exact Java/Maven archive digests and .NET global pin; local
syntax/compile results do not establish remote CI or runtime SDK success.

The optional [SDK scorecard](../../sdk-scorecard/README.md) and the official
[Node.js](../../sdk-tests/node/README.md), [Python](../../sdk-tests/python/README.md)
and [PHP](../../sdk-tests/php/README.md) SDK suites add exact npm, PyPI and
Composer direct pins with committed package-lock.json, uv.lock and
composer.lock files. Each manifest keeps its own lockfile even where the pins
agree, so each is declared separately in the dependency snapshot. The freshness
check accepts only the manifests in its fixed table, reads every direct pin
from them, verifies the declared snapshot and checks stable upstream releases,
including new majors; PyPI files marked yanked and prereleases do not qualify.
A manifest that keeps testing the previous major after a breaking release is
adopted elsewhere names that major in the table, and its pins are compared with
the newest release of that major only; `sdk-tests/node/storage-8` keeps
`@google-cloud/storage` 8.x beside 9.x this way. The suite that adopts the new
major is still checked against every major.
It fails when a table manifest has no snapshot entry, so a new suite cannot be
skipped silently. Its intentionally small Python manifest reader requires a
single JSON-compatible dependency array of exact `name==X.Y.Z` pins, optionally
with extras such as `name[grpc]==X.Y.Z`, whose release it checks under the bare
name, and fails on unsupported syntax. Each Python manifest's `.python-version` pin is compared
with the newest published stable release from the python.org release API,
including new minor versions. The Node.js `engines` field is a lower bound, not
a pin, and is not checked. PHP/Composer use a digest-pinned official Composer
container referenced by `sdk-scorecard/run.sh` and `sdk-tests/php/run.sh`; both
scripts are read when the checker verifies container pins, as is
`sdk-scorecard/cpp/Dockerfile`, which pins the gcc image and repeats the root
Dockerfile's frontend pin. Every copy of a pin in the files read must name the
recorded digest. The one OS package
currently installed into pinned images, `socat` for the Rust and C++ scorecard probes, is pinned
by version and by a `snapshot.debian.org` timestamp in
`sdk-scorecard/install-socat.sh`; `docker.apt_packages` in the snapshot records
the same values, and the checker verifies the script matches, that both
scorecard scripts and the C++ probe's Dockerfile call it, and that Debian trixie still carries that version. The comparison covers trixie only, so a fix published only to trixie-security is not detected.

The C++ scorecard probe has no package manager. `sdk-scorecard/cpp/Dockerfile`
downloads google-cloud-cpp, Abseil, nlohmann/json, opentelemetry-cpp and CMake
as GitHub release assets or generated tag archives with
`ADD --checksum=sha256:<hex>`, so the Dockerfile is both manifest and lock. Its
`source-archive` snapshot entry records each release tag, repository and license
and every archive URL with its SHA-256; the two CMake binary archives are one
dependency. The checker fails when an `ADD` has no `--checksum` or another form,
when an archive URL is neither a release asset nor a tag archive, and when the
Dockerfile and the snapshot disagree on a URL, tag or SHA-256 or one of them
lacks an archive; `cargo test -p xtask` runs the same comparison offline. It
then compares each tag with the repository's latest release from the GitHub
API. GitHub marks the most recently published release latest, so a patch for an
older release line can hold the mark; a latest release older than the pin fails
the check instead of passing as CURRENT. The probe builds in the digest-pinned,
development-only `gcc:16.2.0-trixie` image, whose libcurl and OpenSSL satisfy
the SDK. Its moving tag `trixie` follows the newest GCC release on Debian trixie,
so a new GCC major is reported, which `16-trixie` would never do; a new Debian
stable is reported by the Rust image's stable codename check.

Current command: `cargo xtask dependencies check`. Fetch all locked packages first (`cargo fetch --locked`), including foreign-target packages used by offline Cargo metadata. The Rust checker invokes curl for HTTPS with user curl configuration disabled, a 30-second timeout and an 8 MiB response cap; no Python or extra HTTP client dependency is required. It contacts official Rust, Cargo, Go, module proxy, Ruby, RubyGems, Python, PyPI, npm, Packagist, GitHub, Debian and Docker metadata. It also verifies that OS packages pinned in install scripts (`docker.apt_packages`, currently socat) match the script and the snapshot record, that the callers use the script, and compares the pinned version with the Debian suite; the Debian snapshot timestamp advances together with the Rust image digest. These are development-only inputs, skipped under `--scope release`. It discovers actual direct registry dependencies through offline Cargo metadata and compares all non-yanked stable releases, including new majors. It checks the declared Go, Ruby, npm, PyPI and Composer SDK scopes, the C++ probe's source archives, Action pins (including setup-go), Docker index/platform digests, replacement tags, the Rust image's floating stable tag and Debian's current stable codename. When the pinned toolchain is behind the latest stable Rust, it also looks up the official build image for that release, the pinned `library/rust` tag with its version replaced, and prints `rust <version> build image library/rust:<tag>:` followed by `PUBLISHED digest=<index>` when the index holds every declared platform, `PARTIAL missing=<platforms>` when it lacks some, or `NOT_PUBLISHED` when the registry knows no manifest under the tag. The toolchain line already reports the update, so this line does not change the exit code; any registry failure other than an unknown tag exits 2. Before any network access, the check requires the pinned `library/rust` tag to start with the toolchain pin. Debian stable/trixie aliases have different APT suite contents/digests, so codename freshness is checked separately from selected-tag digest freshness. Network/parse failures and a malformed exception record exit 2; updates and lapsed exceptions exit 1. An update deferred under a recorded, in-date exception reports `DEFERRED` and, when nothing else fails, the full check exits 0; see [How the freshness check applies an exception](#how-the-freshness-check-applies-an-exception). Logs are actionable drift records; nothing is published automatically. `.github/workflows/dependency-check.yaml` schedules a check every Saturday at `03:17 UTC` without cooldown, fetching the locked Cargo graph before running the same detector. This includes the TLS and Ruby inputs automatically. Scheduled runs were observed daily from 2026-10-30 until the schedule became weekly on 2026-12-02. A run fails while an update is pending and not deferred, and pass while every pending update is deferred, so a run's status is not by itself a freshness result.

Cargo version selection follows workspace members' resolved direct dependency
edges. An older same-named transitive package remains part of the upstream graph;
it does not make the direct package's resolution ambiguous or exempt that direct
package from checking.

Run it at every slice start and before release. Review failed runs and `compatibility/dependency-status.json` exceptions at least weekly. Update toolchain, manifests, lockfiles and snapshot together after validation. No freshness exception is open. The last one deferred Rust 1.101.0 from 2026-12-26, because Docker Hub lacked the official build image for it, and closed on 2027-01-02, when the toolchain pin and the published image were adopted together. See [the refresh record](evidence/dependency-refresh.md#refresh-2027-01-02). The Python suite and scorecard adopted Python 3.15.3 on 2026-12-19 after uv 0.13.15 added it to its managed downloads. See [the refresh record](evidence/dependency-refresh.md#refresh-2026-12-19). The previous exceptions, recorded on 2026-12-06, deferred google-cloud-storage 2.80.0 in the Java suite and scorecard and google-auth-library-oauth2-http 1.59.0 in the scorecard, because Maven Central lacked artifacts that the google-cloud-java v1.98.0 release required; they closed on 2026-12-12, when both manifests adopted google-cloud-storage 2.81.0 and the scorecard auth 1.60.0 from the next release, which Maven resolves; see [Refresh: 2026-12-06](evidence/dependency-refresh.md#refresh-2026-12-06) and [Refresh: 2026-12-12](evidence/dependency-refresh.md#refresh-2026-12-12). The one before them deferred Rust 1.100.1 from 2026-11-29, because Docker Hub had no `library/rust` image for it yet, and closed on 2026-12-01: the check reported `library/rust:1.100.1-slim-trixie` as `PUBLISHED`, and the toolchain pin and that build image were adopted together; see [Rust 1.100.1](evidence/dependency-refresh.md#rust-11001). The one before it, for the `node:24-trixie-slim` image of the strict-recipe browser check, was recorded and closed on 2026-11-24: its rebuild on Debian 13.8 was published for linux/amd64 first, and the check adopted it once one index under the exact tag held both linux/amd64 and linux/arm64; see [Refresh: 2026-11-24, after 0.28.0](evidence/dependency-refresh.md#refresh-2026-11-24-after-0280). Before it, the one for the Temurin toolchain of both Java manifests closed when Temurin 27.0.1.1+4 published its macOS archive and both manifests adopted it. Earlier, `rails-8-1-4-1-gcs-direct-upload-content-length-range` closed when the Rails Active Storage suite adopted activestorage and railties 8.1.4.1; see [Rails 8.1.4.1 adopted](evidence/dependency-refresh.md#rails-8141-adopted).

Docker platform scope: the version `tag` must match the pinned index digest exactly. A distinct moving `latest_tag` is compared only on the platforms declared in the input's `platforms` map: when every declared platform manifest matches, the moving tag is `CURRENT` and any difference on other platforms is printed as `INFO: <tag> differs only on <platforms>` without affecting the exit code; a differing declared platform is `UPDATE_AVAILABLE`, and a declared platform absent from the moving tag is an error. `platforms` is therefore the comparison scope and must equal the set the project actually runs or ships. For an input with `"release_input": true`, list every architecture the released artifacts are built for; for development-only inputs list the architectures developers and CI run. A platform missing from `platforms` is never checked for freshness. An offline check keeps them equal: it reads the shipped container architectures from the `platform:` matrix of `.github/workflows/ghcr.yaml` (the authority), requires `.github/workflows/ci.yaml`, the `check-containers` recipe in the `Justfile`, `scripts/smoke-containers.sh` and `scripts/container-mirror.sh` to name the same set, and then requires every `"release_input": true` image to declare exactly that set, naming the image and the missing or extra architecture on failure. Development-only inputs are not checked, and an empty `platforms` map on a release input is accepted only when `tag` equals `latest_tag`. The check runs first in `cargo xtask dependencies check` and in `cargo test -p xtask`, so it needs no network. An input whose `tag` and `latest_tag` are the same (for example `docker/dockerfile:1`) has its whole index compared exactly, so it needs no `platforms` scope and may leave the map empty.

Configure weekly dependency drift detection. The selected updater must cover Cargo, Rust toolchain, Docker tags/digests, GitHub Actions and the SDK example ecosystems actually present. The currently checked official Dependabot reference includes cargo, rust-toolchain, docker and other supported ecosystems; verify support again when configuring the repository.

Weekly means one scheduled run every seven days on a fixed weekday, so a new stable release can wait about a week for scheduled discovery. The explicit checks at slice start and the release gate compare with current upstream releases whenever they run, so the weekly cadence does not let a release ship a stale release input. Freshness checks must not add a further delay to discovery, such as a cooldown or a release-age filter in the detector. The checked Dependabot reference defines a default version-update cooldown of three days. If choosing Dependabot, configure a weekly schedule and override release delays (for example, a supported zero cooldown or an equivalent workflow). Validate the resulting behavior; do not assume the default configuration satisfies this policy. A failing candidate remains visible until fixed or documented as an exception.

Scheduled checks create concrete upgrade changes or actionable drift records. They do not silently modify protected branches, mutate the build input during a test, or publish a release.

Add explicit checks at bootstrap, at slice start and before release even when scheduled automation exists. Use a weekly maintenance review of the scheduled run's result to ensure no failed upgrade or ignored major release remains unattended.

Patch/minor upgrades may be grouped when the groups remain reviewable. Breaking majors and toolchain/edition migrations should be independently assessable. Automatic merge, if enabled by the repository owner, is restricted to changes that satisfy the repository's actual required checks; a bot discovering a release is not evidence of compatibility.

Sources:

- <https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference>
- <https://docs.docker.com/build/building/best-practices/>

## Security advisories

Version freshness and security advisories run on different clocks. The weekly freshness check compares pins with the newest releases and reads no advisory. Security advisories are detected through GitHub Dependabot alerts on the default branch: GitHub raises an alert when a reviewed advisory enters the GitHub Advisory Database or when a push changes the dependency graph, so detection does not wait for the weekly run. By default GitHub emails the people with write access who watch the repository with security-alert notifications on. Dependabot alerts are a repository setting, turned on 2026-12-02; the [alert evidence](evidence/security-advisory-alerts.md) records the setting and what the dependency graph read.

The response depends on what the alert affects:

- An alert on a release input, such as the application's Cargo graph, a published Go module or an Action that a release workflow runs, is fixed without waiting for the weekly run.
- An alert confined to development-only manifests, such as the SDK suites, scorecard probes and examples, is fixed in the next weekly refresh, together with their version updates.

Either way the fix follows the normal adoption path: the snapshot, manifests and lockfiles move together, the suite that uses the pin runs on the development host, and no installer's release-age gate is bypassed.

The daily **Release input alerts** workflow (`.github/workflows/release-input-alerts.yaml`) makes an open alert on a release input visible: it runs `scripts/release-input-alerts.sh`, which lists the open alerts and fails while one is on a release input. The script counts the manifests under `sdk-tests/`, `sdk-scorecard/` and `examples/` as development-only and reports their alerts only as a number. Every other manifest counts as a release input, including the workflows that publish nothing, since they run with the repository's token, and any manifest added later until it is classified. The workflow's token reads the alerts through the `vulnerability-alerts: read` permission; a failed request fails the check instead of passing as if no alert were open. Run it locally with `GITHUB_REPOSITORY=shiroemons/gcs-mimic bash scripts/release-input-alerts.sh` after `gh auth login`.

On 2026-12-02 the repository's dependency graph listed the Cargo, Go, RubyGems, npm, Composer, Maven, .NET and Python manifests and lockfiles and the workflows under `.github/workflows`. It read the uv.lock files' locked packages, although GitHub's supported-ecosystems page does not list uv. It listed no Dockerfile, container image or toolchain pin, so alerts do not cover the pinned images, the Rust, Go, Ruby, Python, Node.js, Java and .NET toolchains, the OS packages installed into images or the C++ scorecard probe's checksum-pinned archives. For those inputs the weekly freshness check is the only scheduled detection.

Sources (checked 2026-12-02):

- <https://docs.github.com/en/code-security/dependabot/dependabot-alerts/about-dependabot-alerts>
- <https://docs.github.com/en/code-security/supply-chain-security/understanding-your-software-supply-chain/dependency-graph-supported-package-ecosystems>

## Temporary incompatibilities must be visible

If the newest release fails required functionality, first investigate and migrate or fix the integration. If an upstream regression blocks adoption, record an explicit temporary exception containing package/current/latest version, official upstream issue or release reference, failing test evidence, impact, owner, next action and review/expiry date, in the form [the freshness check reads](#how-the-freshness-check-applies-an-exception).

Never describe a project with an unresolved freshness exception as “all dependencies current.” Release notes and the dependency status page must surface it. Re-test the exception on new upstream releases and during scheduled checks; do not leave broad ignore rules indefinitely.

A real incompatibility is not a reason to fake a passing test, remove a permission check or weaken persistence semantics. A temporary pin is a documented deviation from the user's freshness target, not satisfaction of it.

### A pin is adopted only where it can be run

Detecting a new release and adopting it are separate steps. Detection adds no delay of its own beyond the weekly schedule. Adoption waits until the suite that uses the pin has run on that exact version on every place the pin is used, including the development host.

- Do not commit a toolchain or dependency version that the development host cannot install and run yet, for example a release that has no archive for the host's platform. A run in a container or on another platform is useful evidence for the exception record, but it does not replace the local run: the committed pin would be unverified where it is used, and the local suite would stay broken until upstream publishes the missing build.
- Do not bypass an installer's release-age gate, such as mise's `minimum_release_age`, or any similar supply-chain guard, to install a release sooner. The delay is set on purpose so that a compromised or withdrawn release is caught before it runs on the host. Wait until the gate lets the release through.

While adoption waits, record the temporary exception described above in `compatibility/dependency-status.json`, with the availability gap as the reason, the evidence gathered so far, and a review date. While the exception holds, the full freshness check reports that input as `DEFERRED` instead of `UPDATE_AVAILABLE`; it fails on the input again once the exception lapses, and the release scope never defers it.

### How the freshness check applies an exception

The `exceptions` list in the [dependency snapshot](../../compatibility/dependency-status.json) holds one record per deferral. `cargo xtask dependencies check` parses it in either scope before any network access. A record that breaks the schema below fails the run as `CHECK_FAILED` with exit 2, and the message names the record (`exceptions[N]`, with its input) and the field.

A record is an object with exactly these fields. Every field is required, an unknown field fails like a missing one, and every value is a string with more than whitespace in it, except `manifests`:

| Field | Value |
| --- | --- |
| `input` | The label the check prints before the status, such as `Temurin toolchain` or `docker library/node:24-trixie-slim`. |
| `manifests` | A non-empty list of distinct manifests that declare the input, as described below. |
| `current` | The pinned version the check prints as `current=`. |
| `latest` | The deferred release the check prints as `latest=`. |
| `reference` | The official upstream issue or release. |
| `evidence` | A file in the repository, optionally followed by a `#section`; the file must exist. |
| `reason`, `impact`, `owner`, `next_action` | Why adoption waits, what it affects, who owns it and what ends it. |
| `review_by` | A `YYYY-MM-DD` calendar date. |

A record names one input for each of its manifests: the pair of its `input` label and that manifest. The label alone is ambiguous, because each Java manifest prints its own `Temurin toolchain` line. The manifest is the file that declares the input to the check:

- for an SDK input, the `manifest` of its `sdk_ecosystems` entry, such as `sdk-tests/java/pom.xml` for the Temurin toolchain that `sdk-tests/java/.java-version` pins;
- for the Rust toolchain, `rust-toolchain.toml`;
- for a direct crate of the workspace, `Cargo.toml`;
- for a GitHub Action, a Docker image tag, the Debian stable codename or an apt package, `compatibility/dependency-status.json`, which declares them.

Two records that name the same pair fail as `CHECK_FAILED`. There is no wildcard and no record without a review date.

In the full scope, an exception defers its input only while it is still true: the input reports an update with exactly the recorded `current` and `latest`, and the UTC date of the run, taken from the same clock reading as `checked_at_unix_seconds`, is no later than `review_by`. The input's line then reads `DEFERRED` in place of `UPDATE_AVAILABLE`, followed by `current=`, `latest=`, `review_by=` and `manifest=`, and it does not fail the check. The exception holds through its review date and lapses on the day after. When it does not hold, the check prints the input's usual line, followed by one line for each reason, which says what to do, and exits 1 as for an update:

- `EXCEPTION_EXPIRED`: the review date has passed. Adopt the release, or re-test it and record a new `review_by`.
- `EXCEPTION_OUTDATED`: the latest release is no longer the recorded `latest`, so the new release needs testing, or the pin is no longer the recorded `current`. Adopt the release or update the record.
- `EXCEPTION_STALE`: the input reports `CURRENT`, or no input the check reports matches the record. Remove the input's manifest from the record, deleting the record with its last one, or correct `input` and `manifests`.

A run that deferred any input ends with a `DEFERRED:` line that gives the number of deferred updates and the earliest review date and states that dependencies are not all current. When nothing else fails, that run exits 0, so exit status 0 alone does not mean that every dependency is current.

`--scope release` never applies an exception, because a temporary pin is a deviation from the freshness target. A release input with an update fails there as before; when an exception names it, the check adds an `EXCEPTION_REFUSED` line saying that an exception cannot defer a release input. The release scope skips development-only inputs, so their exceptions are neither applied nor reported as stale there; the weekly full check still holds them to every condition above.

## Docker base images and released artifacts

Verify the newest suitable supported builder/runtime image from its official publisher. Pin actual digests in Dockerfiles; tags alone are mutable. For a multi-architecture image, record an appropriate manifest-list/index digest or separately verified platform digests and ensure both amd64 and arm64 resolve correctly.

Do not invent a `rust:<version>` tag before confirming that image exists. The freshness check's build image line after a Rust update confirms it, and a `NOT_PUBLISHED` or `PARTIAL` line is the evidence for a publication-lag exception. If the official Rust image has not yet published the new compiler, use a verified supported builder and install the exact official toolchain through a documented process, or record a visible publication-lag exception. Do not silently use the previous compiler.

The runtime image starts from `scratch` and holds one statically linked musl
binary, so it has no base image to pin or refresh. The build stage installs
`musl-tools` from the Debian snapshot the digest-pinned Rust image was built
from, through `scripts/install-musl-tools.sh`; the dependency snapshot records
that package as a release input. When snapshot.debian.org stays unavailable after
apt's retries, the script installs the same exact version from deb.debian.org,
still under apt's signature check, and fails if that mirror no longer carries it.
The complete musl source archive that the notices preserve is committed under
`distribution/notices/musl-1.2.5`, because a musl.libc.org outage must not fail
an image or release build; `xtask release notices` verifies its pinned SHA-256.
The container build strips symbols and uses fat
LTO with `opt-level = "s"` without changing panic handling, checksums or
persistence settings; the release archives keep the default release profile. Numeric
UID/GID 10001 are retained so existing data volumes remain writable. Runtime
containers contain no shell or package manager; the application supplies probes.

The freshness checker supports Docker Hub and public `gcr.io` manifests. GCR
requests send no Docker Hub token. Unsupported registries fail explicitly.
The Rust build image's tag/index/platform digests and the Debian stable codename
are checked independently, preserving detection when a new Debian generation
becomes stable. The release-scope check also compares Debian packages that build
release artifacts.

The weekly **Dependency freshness** workflow's `propose-image-refresh` job turns one kind of drift into a change: an image rebuilt under its unchanged version tag. `cargo xtask dependencies update-images` rewrites that image's index and platform digests in every live pin and the snapshot, advances the Debian snapshot read from a new Rust image, and appends a dated record to the [refresh evidence](evidence/dependency-refresh.md); evidence, slice, release and verification records and the dated scorecard results keep the digests they used. `scripts/propose-image-refresh.sh` keeps the result in one pull request on the `automation/image-digests` branch, dispatches Foundation and Documentation checks on it, and closes the pull request once main already matches the registry. The rewrite compiles and runs in a job without write access; the job that publishes starts from a clean checkout, compiles nothing, and through `scripts/apply-pin-patch.sh` accepts only digest and snapshot value swaps plus an appended evidence record. A line with `ADD --checksum=` must stay unchanged, so an archive checksum, which selects source code rather than an image, cannot pass as a digest swap. Nothing merges automatically and the freshness check stays failing until the change merges. It does not update the prose in the snapshot or the `checked_at_utc` and `freshness_check` fields, which describe a full check. The repository setting "Allow GitHub Actions to create and approve pull requests" must be on; this job only creates. A newer version behind a moving tag, images pinned in a workflow file (moby/buildkit and docker/buildkit-syft-scanner, because the workflow token cannot push workflows), every other ecosystem and latest-dependency candidate testing remain manual. Rebuild runtime images when accepted base-image updates change them; editing a Dockerfile does not update a published image. Released images are published to GHCR and Docker Hub; see the [container distribution procedure](container-distribution.md).

Use immutable release version tags and publish the resolved image digest in release metadata. A convenience latest tag exists for published releases, but installation and reproduction examples should also show an explicit release/digest. Source builds use a locally built lowercase gcs-mimic:dev image.

Source: <https://docs.docker.com/build/building/best-practices/>

## CI lanes

| Lane | Toolchain/dependencies | Purpose |
| --- | --- | --- |
| Required PR/release | Exact pinned stable, committed lockfiles and digests | Reproduce the release inputs and validate supported targets. |
| Current stable compatibility | Freshly updated stable toolchain, committed lockfile | Detect compiler drift immediately; passing alone does not update the committed baseline. |
| Cross-target type-check | Pinned and current stable, committed lockfile | `scripts/check-cross.sh` in the separate `cross` job; the `rust` job skips it with `GCSM_CHECK_CROSS=0`. |
| Native portability | Pinned stable on macOS, Windows and Linux musl runners | Run the workspace tests natively on one target per OS family on every push. |
| Official SDK clients | Go toolchain from go.mod, pinned Java/.NET/Rust, committed graphs, pinned Rust server | Build an isolated emulator and run the Go suite plus the Java, .NET and Rust clients via `scripts/sdk-go.sh --with-clients`. |
| Testcontainers | Image built once from the Dockerfile with `CARGO_BUILD_JOBS=4` | Run the Java, .NET and Node.js Testcontainers adapters against that image. |
| Latest-dependency candidate | Verified current stable, proposed manifests/lockfiles | Exercise dependency upgrades, including deliberate major migrations. |
| Optional experimental | Explicit beta/nightly | Early warning only; never substitutes for passing stable checks. |

Release gates require a successful check against the currently verified stable compiler, adoption of the latest release inputs, successful target-platform container smoke tests, and recorded version provenance. A recorded exception keeps a deferral visible but never satisfies the release gate; see [How the freshness check applies an exception](#how-the-freshness-check-applies-an-exception).

The freshness part of the release gate covers release inputs only: inputs that build or ship release artifacts. `cargo xtask dependencies check --scope release`, which the **Release binaries** `validate` job runs, compares the Rust toolchain, direct Cargo dependencies, GitHub Action pins and the Docker inputs marked `"release_input": true` in the [dependency snapshot](../../compatibility/dependency-status.json) (the Dockerfile builder, frontend and runtime, and the GHCR builder and SBOM generator), plus the Debian stable codename. It skips the SDK suite ecosystems and test-only images such as the Composer and peer curl images, because they ship nothing. Every Docker input must declare `release_input`; a unit test requires it to be true exactly for the images pinned in the Dockerfile or the GHCR workflow. The weekly check and `just check-dependencies` keep the default `--scope all`, so drift in development-only inputs stays visible and must still be adopted or recorded as an exception; it just no longer blocks publishing artifacts that do not contain it.

## Dependency status evidence

The 2026-10-29 SDK integration adds flate2 1.1.10 with default features disabled
and only rust_backend enabled for bounded JSON media gzip expansion. The official
Cargo index verifies non-yanked latest stable status and Rust 1.67.0 minimum;
the 80,244-byte crate is MIT OR Apache-2.0 and its rust-lang repository remains
active. Cargo.lock additionally resolves adler2 2.0.1, crc32fast 1.5.3,
miniz_oxide 0.9.1 and simd-adler32 0.3.10. No native zlib build is added.
The existing freshness check automatically includes the new direct edge and
reported all inputs CURRENT. Exact provenance and the decoding resource limits
are in the [integration contract](slices/sdk-scorecard-integration.md).

The original rusqlite update adopted 0.41.0 with defaults disabled and only
`bundled`, resolving libsqlite3-sys 0.39.0 and SQLite 3.54.0. No application API
or catalog schema change is required. The registry and distributed crate declare
Rust 1.89.0 despite the release notes mentioning 1.88.0; the tested project pin
remains 1.99.1. Package provenance, build changes and old-catalog compatibility
are recorded in the [migration evidence](evidence/rusqlite-update.md).
Its [historical freshness check](evidence/rusqlite-dependencies.txt) exited 1
for a distroless digest update adopted later. The 2026-10-27 refresh retains
rusqlite 0.41.0 and advances the binding to 0.39.1, bundling SQLite 3.54.1;
see the [refresh evidence](evidence/dependency-refresh.md). rusqlite 0.43.0
with libsqlite3-sys 0.40.0, verified on 2026-11-15, kept SQLite 3.54.1 and
rejects preparing empty or comment-only SQL with `Error::Empty`; production code
prepares only static, non-empty statements, and `execute_batch` still skips
empty and comment-only parts. The current pin is rusqlite 0.44.0 with
libsqlite3-sys 0.41.0, verified on 2026-12-12, which bundles SQLite 3.55.0.
`ToSql` now writes a value into an `Assign` instead of returning a
`ToSqlOutput`, and an SQLite error carries its extended code as a `NonZeroI32`,
so the catalog's parameter bindings moved to the new trait. The enabled
`bundled`, `cache` and `fallible_uint` features retain their meaning, and the
build options are unchanged. The [dependency snapshot](../../compatibility/dependency-status.json)
and [refresh evidence](evidence/dependency-refresh.md#rusqlite-0440) record it.
Tests also enable `trace` to count statements executed by a catalog operation.
On 2026-10-29 rusqlite also enables its `cache` feature so request paths reuse
prepared statements through `prepare_cached`; the connection cache holds at most
64 statements. Cargo.lock adds hashlink 0.12.2 (MIT OR Apache-2.0, 33,361
compressed bytes, Rust 1.85) and foldhash 0.2.0 for the already locked hashbrown
0.17.1 (Zlib, 23,329 compressed bytes, Rust 1.60). The official Cargo index
confirms both as the latest non-yanked stable releases, their publisher
repositories are not archived, and both packages ship their license texts.
Digests are in the [dependency snapshot](../../compatibility/dependency-status.json).
On 2026-10-31 serde_json 1.0.154 additionally enables its `preserve_order` feature so JSON API
bodies keep the field order of Cloud Storage's recorded responses instead of the alphabetical
order of its default map; `shift_remove` keeps that order when a field is dropped. The feature
adds no new crate: Cargo.lock only gains two dependency edges from serde_json to indexmap 2.14.2
and foldhash 0.2.0, both already locked (foldhash 0.2.0 arrived with the rusqlite `cache` feature
for hashbrown 0.17.1). Both ship their license texts (indexmap is MIT OR Apache-2.0, foldhash is
Zlib) and have non-archived publisher repositories. The cost is an insertion-ordered map in place
of a sorted one; response sizes stay bounded exactly as before.

Side effects of `preserve_order` checked on 2026-10-31. The upload-replay fingerprint hashes
the `Debug` text of typed values (a `BTreeMap` for custom metadata, never a `serde_json::Map`),
so replay tokens recorded before the upgrade still match after it; a golden digest recorded on
the pre-upgrade build is pinned in a test. Pub/Sub JSON payloads now list their fields in the
object resource's recorded order instead of alphabetically; the payload is the same object and
consumers parse it as JSON, so the change is cosmetic. `Map::remove` swaps the last field into
the gap under this feature, so code that drops a field uses `shift_remove`.

The V4 signed-download slice promotes the already locked TLS transitive dependency
`ring` 0.17.14 to a direct dependency for RSASSA-PKCS1-v1_5 SHA-256 signing,
verification and canonical-request SHA-256. No second crypto implementation is
added and its resolved version is unchanged. The official Cargo index confirms
non-yanked stable status and Rust 1.66.0 minimum; the package is 1,502,610
compressed bytes, licensed `Apache-2.0 AND ISC`. Default `alloc` and
`dev_urandom_fallback` features match the existing graph. The publisher repository
is not archived and reports a 2026-07-23 push. Version, license, source checksum
and package size are recorded in the [dependency snapshot](../../compatibility/dependency-status.json).
The [slice-start check](evidence/signed-download-dependencies.txt) reports all
35 pre-existing inputs CURRENT; the appended post-promotion check includes ring.
The freshness check discovers it from the real direct Cargo edge automatically.

The local HTTPS slice adds `tokio-rustls` 0.26.6, published 2026-09-28 and
verified on 2026-10-23 as the newest non-yanked stable release. Its license is
`MIT OR Apache-2.0`, minimum Rust is 1.71, and the official compressed crate is
29,259 bytes. Default features are disabled; `ring` and `tls12` provide the
required TLS 1.2/1.3 transport without AWS-LC, certificate compression or another
HTTP framework. The slice locked Rustls 0.23.46, rustls-pki-types 1.15.1 and
ring 0.17.14. Rustls 0.23.48 deprecates its ring provider, because ring has no
post-quantum key exchange, and puts P-384 ahead of X25519 among the provider's
default groups. The emulator keeps ring: `src/tls.rs` names the provider under a
reasoned `#[expect(deprecated)]`, so its TLS listeners offer classical key
exchange only. Since Rustls 0.23.49 a TLS 1.3 server picks the strongest group
both sides support instead of the one the client sent a key share for, so a
client that offers P-384 but sends only an X25519 share gets a HelloRetryRequest
and negotiates P-384. Moving to the AWS-LC provider, which prefers `X25519MLKEM768`,
would add AWS-LC's C build to every release target and is a separate decision.
PEM parsing reuses the re-exported pki-types implementation.
Certificate generation is an explicit test-fixture OpenSSL command rather
than a new runtime dependency.

The Ruby SDK gem is Apache-2.0 and 114,176 compressed bytes; Bundler is MIT and
426,496 compressed bytes. Their official version-specific metadata, package
SHA-256 values and exact toolchain/lockfile inputs are in the
[snapshot](../../compatibility/dependency-status.json). These package sizes do
not measure application binary or container growth. Existing Rust/Docker pins
and the scheduled check remain in effect.
The [local TLS freshness check](evidence/local-tls-dependencies.txt) completed on
2026-10-23 with exit 0 and all 35 inputs `CURRENT`, including the new TLS and
Ruby inputs. The Go HTTPS harness promotes the already-locked OAuth2 v0.37.0
to a direct requirement; its version and remaining module graph are unchanged.

The object media slice adds four direct crates, verified as the latest non-yanked stable
releases on 2026-10-21. Compressed sizes describe registry packages, not binary-size growth.

| Crate | Version | License | Compressed bytes | Reason |
| --- | --- | --- | --- | --- |
| bytes | 1.12.1 | MIT | 75,667 | Share bounded byte chunks with the existing Hyper/Tokio graph |
| md-5 | 0.11.0 | MIT OR Apache-2.0 | 17,404 | Incremental object checksum compatibility; no authentication use |
| crc32c | 0.6.8 | Apache-2.0/MIT | 9,647 | Incremental Castagnoli CRC32C |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | 52,437 | Opaque random blob identifiers |

All four publisher repositories were active and not archived at selection. Exact registry,
publisher, feature and compiler references are in the
[snapshot](../../compatibility/dependency-status.json). Tokio enables `fs`/`io-util` for
short asynchronous file jobs; http-body-util enables its existing `channel` feature for
bounded download bodies. No new runtime framework or general codec dependency is added.
That slice updated the Rust builder index to
`sha256:e6cd1d294a300601eaaa4a294b337e5f0826f427fb2d481e9f76e69e7981e244`
with unchanged amd64/arm64 platform manifests; the current digest is in the
Dockerfile and the snapshot. The final online
[freshness check](evidence/object-media-dependencies.txt) exits 0 with every input CURRENT.

Maintain a machine-readable dependency status record containing checked_at_utc, toolchain channel/exact version, edition, declared rust-version, package current/latest version, source URL, resolution constraints, Docker digest per platform and any exception reference. Store actual command/test evidence with the change.

The [2026-10-27 refresh](evidence/dependency-refresh.md) updates the Go API
client, compatible Cargo/Ruby transitive dependencies and the workflow's SBOM
scanner digest. The [snapshot](../../compatibility/dependency-status.json)
and committed lockfiles record these inputs; no direct dependency is added.

Report the difference between “no update found,” “update available,” “candidate tests failing,” and “update merged.” Never mark a dependency current merely because the scheduled job ran.

## Definition of done

All policy acceptance rows begin NOT_STARTED. They become implemented only after the corresponding files, update workflow, CI lanes and evidence exist and have been executed. This research document itself is not evidence that the project has a current compiler, latest crates, committed lockfiles or a running weekly update job.
