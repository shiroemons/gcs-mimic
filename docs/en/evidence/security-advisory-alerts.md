# Security advisory alerts

This record covers DEP-010. It was gathered read-only on 2026-12-02 with
`gh api`, before and after the repository owner turned on Dependabot alerts;
the sections dated 2026-12-06 were read the same way on that day.

## Repository setting

| Command | Before | After |
| --- | --- | --- |
| `gh api repos/{owner}/{repo}/vulnerability-alerts -i` | `404 Not Found` | `204 No Content` |
| `gh api repos/{owner}/{repo}/dependency-graph/sbom` | `404 Not Found` | SPDX SBOM created `2026-12-02T02:58:00Z` |

A `204` answer means Dependabot alerts are enabled. Turning them on generated
the dependency graph, which had not existed before.

## What the dependency graph reads

`gh api graphql` with `repository.dependencyGraphManifests` listed 60
manifests. An earlier query, made soon after the setting changed, listed 58
without `sdk-tests/node/storage-8`, so the graph was still being built then.
The list of 60 held:

- the application's `Cargo.lock` and `Cargo.toml` files, including the
  `xtask` and gRPC workspace members;
- the published Go modules `go/go.mod` and `go/sourceexport/go.mod`;
- every workflow under `.github/workflows`, including the release workflows
  `binaries.yaml`, `ghcr.yaml` and `dockerhub.yaml`;
- the manifests and lockfiles of the SDK suites, scorecard probes and examples:
  Cargo, Go, RubyGems, npm, Composer, Maven, .NET project files, and Python
  `pyproject.toml` with `uv.lock`.

It listed no Dockerfile, no `rust-toolchain.toml`, no other toolchain pin file
and no install script. The `dependenciesCount` field answered 0 for every
manifest, so the counts below come from the SBOM instead.

The SBOM held 1010 packages:

| Ecosystem (purl type) | Packages |
| --- | ---: |
| npm | 390 |
| cargo | 358 |
| golang | 114 |
| gem | 79 |
| composer | 28 |
| pypi | 25 |
| maven | 8 |
| githubactions | 5 |
| nuget | 2 |
| github | 1 |

The PyPI packages include transitive ones such as `cffi`, `pycparser` and
`urllib3`, which only the `uv.lock` files name. GitHub's supported-ecosystems
page, checked the same day, does not list uv; the graph read the lockfiles
anyway.

## Open alerts

`gh api 'repos/{owner}/{repo}/dependabot/alerts?per_page=100' --jq length`
answered `0`: no advisory matched a dependency when this record was taken, so
the response rule for release inputs and development-only manifests has not
been exercised.

## First alerts (2026-12-06)

`gh api 'repos/{owner}/{repo}/dependabot/alerts' --paginate`, read on
2026-12-06, answered 107 open alerts for 40 advisories, all raised from
2026-12-02 to 2026-12-05 and none dismissed. The
[2026-12-06 refresh](dependency-refresh.md#refresh-2026-12-06) moves every
affected package to a fixed version:

| Manifest | Alerts | Package: locked → fixed |
| --- | ---: | --- |
| `go/sourceexport/go.mod` | 7 | go-jose/v4 v4.1.4 → v4.1.6; otel/sdk and otel/trace v1.44.0 → v1.47.0; grpc v1.83.1 → v1.83.2 |
| `examples/go/go.mod` | 3 | go-jose/v4 v4.1.4 → v4.1.6 |
| `examples/node`, `sdk-tests/node`, `sdk-scorecard/node` `package-lock.json` | 6 | fast-xml-parser 5.11.2 → 5.12.1 |
| `sdk-tests/node/storage-8/package-lock.json` | 1 | fast-xml-parser 5.12.0 → 5.12.1 |
| `sdk-tests/testcontainers/node/package-lock.json` | 6 | fast-xml-parser 5.11.2 → 5.12.1; glob 10.5.0 → 15.0.0 and minimatch 9.0.9 → 11.0.10 through an npm override; cross-spawn 7.0.6 leaves the graph |
| `examples/python`, `sdk-tests/python`, `sdk-scorecard/python` `uv.lock` | 3 | opentelemetry-api 1.45.1 → 1.46.1 |
| `examples/ruby`, `sdk-tests/ruby`, `sdk-scorecard/ruby` `Gemfile.lock` | 54 | addressable 2.9.0 → 2.10.0 |
| `sdk-tests/ruby/active_storage/Gemfile.lock` | 27 | addressable 2.9.0 → 2.10.0 (18); rack 3.2.7 → 3.2.9 (9) |

Only the seven alerts on `go/sourceexport/go.mod` are on a release input: it
is a published Go module, so the policy asks for a fix without waiting for the
weekly run, and these waited four days for the refresh. The other 100 are on
development-only manifests and join the weekly refresh as the policy says.

testcontainers 12.2.2, the newest release, requires archiver ^7.0.1, whose
archiver-utils 5.0.2 requires glob ^10.0.0. No glob 10 release fixes
GHSA-3g3m-2fjr-6pw4, and no minimatch before 11.0.8 fixes GHSA-c859-jr93-m5j4,
so the lockfile cannot reach a fixed version inside those requirements. The
override resolves archiver-utils' glob to 15.0.0, which requires minimatch
^11.0.5. archiver-utils calls only `glob.sync`, which glob 15.0.0 still
exports. glob 15 no longer depends on foreground-child, so cross-spawn, which
GHSA-ghv9-86vm-4v8m affects, leaves the graph.

`npm audit --package-lock-only` reported no vulnerability in any of the five
npm lockfiles after the update. GitHub closes an alert only once its fix
reaches the default branch, so DEP-010-P1 stays `PENDING` until these alerts
close there.

## Alerts closed (2026-12-06)

`gh api 'repos/{owner}/{repo}/dependabot/alerts?state=fixed' --paginate`, read on 2026-12-06 after the refresh merged, answered 107 fixed alerts; the same query with `open`, `dismissed` and `auto_dismissed` answered none. GitHub set `fixed_at` from 08:09:15Z to 08:09:25Z, about a minute after the refresh reached the default branch at 08:08:01Z.

| Alerts | Raised | Fixed | Policy | Result |
| --- | --- | --- | --- | --- |
| 7 on `go/sourceexport/go.mod`, a release input | 2026-12-02T03:17:34Z | 2026-12-06T08:09:18Z | Fixed without waiting for the weekly run | Not met: they waited four days for the weekly refresh (DEP-010-P1 `FAIL`) |
| 100 on development-only manifests | 2026-12-02T03:17:30Z to 2026-12-05T13:15:28Z | 2026-12-06, by 08:09:25Z | Fixed in the next weekly refresh | Met (DEP-010-P2 `PASS`) |

Nothing in the repository reads open alerts between weekly refreshes: the weekly freshness check reads no advisory, and no workflow queries the alerts endpoint. The release-input alerts were found only when the weekly refresh read the alert list, so the policy's immediate response depends on someone noticing an alert on GitHub.

## Daily release input check (2026-12-06)

The daily **Release input alerts** workflow answers the gap above: `scripts/release-input-alerts.sh` lists the open alerts and fails while one is on a release input, as the [dependency policy](../dependency-policy.md#security-advisories) describes.

| Command | Result |
| --- | --- |
| `bash scripts/test-release-input-alerts.sh` | Passed. Its fake `gh` serves two pages: alerts on `Cargo.lock`, `go/sourceexport/go.mod`, `.github/workflows/ci.yaml` and `docs/examples/go.mod` fail the check and are listed, and three alerts under `sdk-tests/`, `sdk-scorecard/` and `examples/` are only counted. Development-only alerts alone, or none, pass; a failed request (HTTP 403) fails without printing a pass; an argument exits 2 |
| `GITHUB_REPOSITORY={owner}/{repo} bash scripts/release-input-alerts.sh`, with the owner's `gh` login | Exit 0: `PASS: no open Dependabot alert on a release input; 0 on development-only manifests join the weekly refresh` |
| The script's two `jq` filters over `gh api --paginate --slurp 'repos/{owner}/{repo}/dependabot/alerts?state=fixed&per_page=100'` | The 107 fixed alerts arrive in two pages. The release-input filter lists exactly the seven on `go/sourceexport/go.mod` (#25 to #31) and the development-only count is 100, matching the table above |
| The workflow's `pull_request` run on the commit that adds it (run 47636394233, 2026-12-06T10:03:40Z) | Success. The job's token listed `Contents: read`, `Metadata: read` and `VulnerabilityAlerts: read`; the fixture test passed, and the script printed `PASS: no open Dependabot alert on a release input; 0 on development-only manifests join the weekly refresh` |

The local runs used the owner's login; the `pull_request` run read the alerts with the workflow's own token, since a token without the permission gets HTTP 403, which fails the script. actionlint 1.7.12 does not know `vulnerability-alerts` yet and reports it as an unknown scope; GitHub's workflow syntax reference lists it, and GitHub accepted the workflow. The schedule runs only on the default branch, so DEP-010-P3 waits for the first scheduled run there.
