# Node.js SDK evidence at @google-cloud/storage 9.0.0

<!-- markdownlint-configure-file {"MD013": false} -->

Scope: the Node.js suite evidence of the [feature ledger](../../compatibility/features.json). The Node.js suite pins `@google-cloud/storage` 9.0.0 and keeps the previous major line at 8.4.0 in `sdk-tests/node/storage-8`, but the ledger's suite evidence still named 8.4.0 only. This run repeats that evidence on the current pin. Verified on 2026-11-29 on macOS (Apple Silicon) with Node.js 24.22.1 and the pinned Rust toolchain, at commit `08ec856bd`, before the ledger was edited.

## Command and result

| Command | Result |
| --- | --- |
| `just check-sdk` | PASS: every SDK suite. The Node.js suite ran each of its four groups once with 9.0.0 (`current`) and once with 8.4.0 (`8`) |

Each group reported the same counts for both lines:

| Group | Tests | Pass | Fail | Skipped |
| --- | --- | --- | --- | --- |
| origin and adapter self-check | 7 | 7 | 0 | 0 |
| migration scenario, anonymous | 2 | 2 | 0 | 0 |
| permissive suite, anonymous | 24 | 22 | 0 | 2 |
| strict suite, static token and signed URLs | 27 | 26 | 0 | 1 |

The migration scenario group passed `node-migration-scenario` and `node-migration-default-save` with both lines.

## Ledger update

BEHAVIOR-OBJECT-011 received a new entry dated 2026-11-29 that names this record: `node-migration-default-save` with 9.0.0 through `just check-sdk`. Its earlier 8.4.0 entry stays as written; 8.4.0 is still the pin of the previous major line, and the test passed with it again in this run. The row's `last_verified` was already 2026-11-29 from the Go evidence of the same day.

## Not repeated

- **SDK scorecard probes.** DESIGN-085's Node.js evidence comes from `sdk-scorecard/run.sh`, which this run did not execute. Its evidence at 9.0.0 comes from the [scorecard run of the same day](sdk-scorecard-2026-11-29.md).
