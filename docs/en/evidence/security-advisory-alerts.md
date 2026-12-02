# Security advisory alerts

This record covers DEP-010. It was gathered read-only on 2026-12-02 with
`gh api`, before and after the repository owner turned on Dependabot alerts.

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
