#!/usr/bin/env bash
# Fails while a Dependabot alert is open on a release input, so that it is fixed at once instead of
# waiting for the weekly refresh (docs/en/dependency-policy.md, "Security advisories"). The weekly
# freshness check reads no advisory, so without this an alert waits until someone notices it.
#
# The manifests of the SDK suites, scorecard probes and examples are development-only; their
# alerts join the weekly refresh and are only counted here. Every other manifest counts as a
# release input: the application's Cargo graph, the published Go modules, and the workflows, which
# run with the repository's token. A manifest added later is covered until it is classified.
set -euo pipefail

if [[ $# != 0 ]]; then
  echo 'Usage: bash scripts/release-input-alerts.sh' >&2
  exit 2
fi
repository=${GITHUB_REPOSITORY:?GITHUB_REPOSITORY names the repository}
development='^(sdk-tests|sdk-scorecard|examples)/'

# A failed request stops the script here rather than reading as no open alert.
pages=$(gh api --paginate --slurp "repos/$repository/dependabot/alerts?state=open&per_page=100")
release=$(jq -r --arg development "$development" '
  .[][] | select(.dependency.manifest_path | test($development) | not)
  | "#\(.number) \(.dependency.manifest_path) \(.dependency.package.ecosystem)/\(.dependency.package.name) \(.security_advisory.severity) \(.security_advisory.ghsa_id) \(.html_url)"
' <<<"$pages")
waiting=$(jq --arg development "$development" \
  '[.[][] | select(.dependency.manifest_path | test($development))] | length' <<<"$pages")

if [[ -n $release ]]; then
  {
    echo 'Open Dependabot alerts on release inputs; fix them without waiting for the weekly refresh:'
    echo "$release"
    echo "$waiting open alerts on development-only manifests join the weekly refresh."
  } >&2
  exit 1
fi
echo "PASS: no open Dependabot alert on a release input; $waiting on development-only manifests join the weekly refresh"
