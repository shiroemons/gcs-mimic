#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin"
# Prints GH_PAGES, the pages `gh api --paginate --slurp` would join, or fails like gh when
# GH_FAIL is set.
cat >"$work/bin/gh" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
echo "$*" >>"$GH_LOG"
if [[ -n ${GH_FAIL:-} ]]; then
  echo 'gh: Resource not accessible by integration (HTTP 403)' >&2
  exit 1
fi
printf '%s\n' "$GH_PAGES"
SH
chmod +x "$work/bin/gh"
export PATH="$work/bin:$PATH" GITHUB_REPOSITORY=owner/name GH_LOG="$work/log"

alert() {
  printf '{"number":%s,"state":"open","html_url":"https://github.com/owner/name/security/dependabot/%s","dependency":{"manifest_path":"%s","package":{"ecosystem":"%s","name":"%s"}},"security_advisory":{"ghsa_id":"GHSA-%s","severity":"high"}}' \
    "$1" "$1" "$2" "$3" "$4" "$1"
}

check() {
  status=0
  : >"$GH_LOG"
  bash scripts/release-input-alerts.sh >"$work/out" 2>"$work/err" || status=$?
}

development="$(alert 1 sdk-tests/node/package-lock.json npm fast-xml-parser),$(alert 2 examples/go/go.mod go github.com/go-jose/go-jose/v4),$(alert 3 sdk-scorecard/ruby/Gemfile.lock rubygems addressable)"

# Every manifest outside the development-only trees is a release input, across pages: the
# application graph, the published Go modules, and a workflow even when it is not a release one.
GH_PAGES="[[$development,$(alert 4 Cargo.lock rust rustls)],[$(alert 5 go/sourceexport/go.mod go google.golang.org/grpc),$(alert 6 .github/workflows/ci.yaml actions actions/checkout),$(alert 7 docs/examples/go.mod go example.invalid/doc)]]" check
test "$status" = 1
test ! -s "$work/out"
for line in \
  '#4 Cargo.lock rust/rustls high GHSA-4 https://github.com/owner/name/security/dependabot/4' \
  '#5 go/sourceexport/go.mod go/google.golang.org/grpc high GHSA-5' \
  '#6 .github/workflows/ci.yaml actions/actions/checkout high GHSA-6' \
  '#7 docs/examples/go.mod go/example.invalid/doc high GHSA-7' \
  '3 open alerts on development-only manifests join the weekly refresh'; do
  grep -F -- "$line" "$work/err" >/dev/null
done
if grep -E '^#[123] ' "$work/err" >/dev/null; then
  echo 'Listed a development-only alert as a release input' >&2
  exit 1
fi
grep -Fx -- 'api --paginate --slurp repos/owner/name/dependabot/alerts?state=open&per_page=100' "$GH_LOG" >/dev/null

# Alerts confined to development-only manifests, or none at all, pass and say how many wait.
for pages in "[[$development]]" '[[]]'; do
  GH_PAGES=$pages check
  test "$status" = 0
  test ! -s "$work/err"
done
GH_PAGES="[[$development]]" check
grep -Fx 'PASS: no open Dependabot alert on a release input; 3 on development-only manifests join the weekly refresh' "$work/out" >/dev/null

# A failed request fails the check instead of passing as if no alert were open.
GH_FAIL=1 GH_PAGES='[[]]' check
test "$status" != 0
test ! -s "$work/out"
grep -F 'HTTP 403' "$work/err" >/dev/null

status=0
bash scripts/release-input-alerts.sh extra >/dev/null 2>&1 || status=$?
test "$status" = 2
status=0
env -u GITHUB_REPOSITORY bash scripts/release-input-alerts.sh >/dev/null 2>&1 || status=$?
test "$status" != 0
echo 'PASS: open alerts on release inputs fail the check and development-only ones are counted'
