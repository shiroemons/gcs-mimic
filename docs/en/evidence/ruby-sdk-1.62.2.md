# Ruby SDK evidence at google-cloud-storage 1.62.2

<!-- markdownlint-configure-file {"MD013": false} -->

Scope: the Ruby and Active Storage evidence of the [feature ledger](../../compatibility/features.json). The Ruby suites pin `google-cloud-storage` 1.62.2, but most rows' Ruby evidence still named 1.62.1, the release their earlier runs used. These runs repeat the rows' Ruby tests on the current pins. Verified on 2026-11-29 on macOS (Apple Silicon) with the pinned Rust toolchain, at commit `08ec856bd`, before the ledger was edited.

## Pins

| Input | Version |
| --- | --- |
| Ruby | 4.0.10 |
| Bundler | 4.1.1 |
| `google-cloud-storage` | 1.62.2 |
| Rails (Active Storage) | 8.1.4.1 |
| `googleauth` (Active Storage) | 1.17.6 |

The Ruby suite reported `Ruby 4.0.10; google-cloud-storage 1.62.2` and the Active Storage suites `Rails 8.1.4.1`.

## Commands and results

| Command | Result |
| --- | --- |
| `just check-sdk` | PASS: every SDK suite. `sdk-tests/ruby/https.rb` ran its migration scenario, its anonymous run against the permissive server and its run against the strict server with `GCSM_SIGNED_TESTS=1`, all passing |
| `GCSM_SDK_SCHEME=https bash scripts/with-test-tmpdir.sh bash scripts/sdk-go.sh --with-ruby` | PASS: the same Ruby runs over HTTPS, including the default and explicit V2 signed GET/PUT, the V4 GET/PUT and the V4 response overrides |
| `just check-active-storage` | Exit 1, as designed: `AS-DEFAULT-AUTH: FAIL`, because the guard blocks the unmodified service's OAuth request to `oauth2.googleapis.com` before network access; `AS-LOCAL-CREDENTIALS: PASS`; `AS-UPLOAD`, `AS-DOWNLOAD`, `AS-DELETE`, `AS-SIGNED-URL`, `AS-DIRECT-UPLOAD` and `AS-EXIST-COMPOSE` `PASS_WITH_WORKAROUND`. The emulator adapter cases that follow passed, 11 PASS and 0 FAIL, and `AS-EMULATOR-PRODUCTION-NO-KEY` passed |
| `just check-active-storage-strict` | PASS: 9 cases as `gcs_emulator_strict`, then 10 cases twice as `gcs_emulator_test_signer`, 0 FAIL |

The Ruby tests that `just check-sdk` reported as passed:

```text
ruby-bucket-autoclass ruby-bucket-lifecycle-rules ruby-bucket-notifications
ruby-bucket-retention-policy ruby-bucket-test-permissions ruby-bucket-uniform-access
ruby-default-compose ruby-default-create-bucket ruby-default-create-file-content-type
ruby-json-acl ruby-match-glob ruby-migration-scenario ruby-object-holds-custom-time
ruby-object-move ruby-project-hmac-keys ruby-project-hmac-keys-strict-denied
ruby-project-service-account ruby-regional-location ruby-soft-delete-restore
ruby-unsupported-fails-fast
```

## Ledger update

Each ledger row with Ruby evidence received new entries dated 2026-11-29 that name this record. The earlier entries stay as written, because each records the release its own run used. 42 rows received 43 entries:

| Entries | Command | Test IDs |
| --- | --- | --- |
| 30 | `just check-sdk` | The row's Ruby test IDs that this run passed, and `sdk-tests/ruby/https.rb` for rows that named the whole file |
| 11 | the `GCSM_SDK_SCHEME=https` run | `sdk-tests/ruby/https.rb (GCSM_SIGNED_TESTS=1)`, for rows whose earlier entry named the same run with the variable's former name, from before test variables moved from the `GCS_MIMIC_` prefix to `GCSM_` |
| 1 | `just check-active-storage` | DESIGN-084's `AS-DEFAULT-AUTH` and six conditional cases, with the result `FAIL` as before |
| 1 | `bash sdk-tests/ruby/active_storage/run-strict.sh` | DESIGN-084's strict cases and `sdk-tests/ruby/active_storage/strict.rb gcs_emulator_test_signer` |

Each refreshed row's `last_verified` is 2026-11-29. Every test ID in the new entries ran in the run its entry names.

## Not repeated

- **SDK scorecard probes.** BEHAVIOR-BUCKET-004, BEHAVIOR-BUCKET-019, BEHAVIOR-OBJECT-034, BEHAVIOR-OBJECT-037, EXT-BEH-004 and DESIGN-041 have Ruby evidence only from `sdk-scorecard/run.sh`, which these runs did not execute. Their Ruby evidence at 1.62.2 comes from the [scorecard run of the same day](sdk-scorecard-2026-11-29.md).
- **Test IDs the suite no longer prints.** `ruby-api-default-https` (DESIGN-055 and UX-003), `ruby-https-sdk-journey` (DESIGN-065) and `ruby-basic-api` (DESIGN-083) name no current test or run, so they are not in the new entries. DESIGN-083's other Ruby IDs are.
- **Already current.** DESIGN-102's Ruby entry already names 1.62.2.
