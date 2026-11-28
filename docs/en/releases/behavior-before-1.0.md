# Behavior changes before 1.0

These changes ship together in the last `0.x` minor release before the
`1.0.0` release candidate, as the [release policy](../release-policy.md#the-100-gate)
plans. Each changes an answer that a client or an operator can observe. The
[feature matrix](../feature-matrix.md) lists the exact supported subsets.

## JSON input errors

- When a JSON object insert, resumable initiation, copy, rewrite or compose
  destination carries more than one unsupported field, the 400 now names the
  first of them in request order. The same holds for an emulator fixture. An
  earlier release could name a later field after it took a known field such as
  `name` out of the body.

## XML reads

- An XML HEAD now answers from the object's metadata without opening the
  object's data, as the JSON metadata GET already does. A HEAD of an object
  whose data cannot be opened, for example because its blob file is gone,
  answers 200 with the same headers instead of 503. A GET of that object still
  answers 503.
- The answer that completes a resumable upload at an XML session URI now
  sends `x-goog-encryption-algorithm` and `x-goog-encryption-key-sha256` for
  an object that a customer-supplied key encrypts, as XML GET and PUT do. Only
  a session that a JSON initiation opened with a key can complete this way. The
  completion keeps its single `x-goog-hash` field with both algorithms.

## Startup

- When opening the catalog fails at startup and releasing the catalog then
  fails too, the diagnostics now list the close failure under `data_dir` after
  the setup failure. 0.28.1 reported only the setup failure. The process still
  exits with code 1.

## Compatibility and migration

No configuration, catalog schema or stored data changes. A client that matched
the field named in an unsupported-field error, or that relied on HEAD failing
for an object with missing data, sees the answers above.
