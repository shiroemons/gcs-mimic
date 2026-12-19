# Native binary, bucket initialization and seed files

<!-- markdownlint-configure-file {"MD013": false} -->

Part of the [setup and integration guides](getting-started.md#guides). These
native journeys build their own binary and run from the repository root.

## Native binary and configuration

Build with Rust 1.100.1 and the committed lockfile:

```sh
cargo +1.100.1 build --release --locked --bin gcs-mimic
native_dir=$(mktemp -d)
./target/release/gcs-mimic serve --scheme http --listen 127.0.0.1:0 --data-dir "$native_dir/data" \
  > "$native_dir/server.log" 2>&1 &
native_pid=$!
trap 'kill -TERM "$native_pid" 2>/dev/null || true' EXIT
for attempt in $(seq 1 100); do
  if jq -e 'select(.event == "ready")' "$native_dir/server.log" >/dev/null; then break; fi
  kill -0 "$native_pid"
  sleep 0.1
done
native_endpoint="$(jq -r 'select(.event == "ready") | .api_base_url' "$native_dir/server.log")"
jq 'select(.event == "ready") | {data_dir, data_dir_state}' "$native_dir/server.log"
./target/release/gcs-mimic healthcheck --url "$native_endpoint/_internal/ready"
curl --disable --noproxy '*' --fail -H 'Content-Type: application/json' \
  --data '{"name":"native-bucket"}' "$native_endpoint/storage/v1/b?project=local-project"
curl --disable --noproxy '*' --fail -H 'Content-Type: text/plain' --data-binary 'native data' \
  "$native_endpoint/upload/storage/v1/b/native-bucket/o?uploadType=media&name=hello.txt"
curl --disable --noproxy '*' --fail \
  "$native_endpoint/storage/v1/b/native-bucket/o/hello.txt?alt=media" > "$native_dir/download.txt"
printf 'native data' | cmp - "$native_dir/download.txt"
native_public_url=$(./target/release/gcs-mimic url public --base-url "$native_endpoint" \
  --bucket native-bucket --object hello.txt)
status=$(curl --disable --noproxy '*' --silent --show-error --output "$native_dir/xml.txt" \
  --write-out '%{http_code}' "$native_public_url")
test "$status" = 200
printf 'native data' | cmp - "$native_dir/xml.txt"
curl --disable --noproxy '*' --fail -X PATCH -H 'Content-Type: application/json' \
  --data '{"labels":{"team":"local","stage":"dev"},"storageClass":"NEARLINE"}' \
  "$native_endpoint/storage/v1/b/native-bucket?ifMetagenerationMatch=1" > "$native_dir/patched.json"
jq -e '.labels == {"team":"local","stage":"dev"} and .storageClass == "NEARLINE" and .metageneration == "2"' \
  "$native_dir/patched.json"
curl --disable --noproxy '*' --fail -X PATCH -H 'Content-Type: application/json' \
  --data '{"labels":{"stage":null}}' "$native_endpoint/storage/v1/b/native-bucket" > "$native_dir/removed.json"
jq -e '.labels == {"team":"local"} and .storageClass == "NEARLINE"' "$native_dir/removed.json"
curl --disable --noproxy '*' --fail "$native_endpoint/storage/v1/b/native-bucket?projection=full" > "$native_dir/after.json"
cmp "$native_dir/removed.json" "$native_dir/after.json"
kill -TERM "$native_pid"
wait "$native_pid"
trap - EXIT
jq . "$native_dir/server.log"
rm -r "$native_dir"
```

Compose-only `GCSM_IMAGE`, `GCSM_PORT` and `GCSM_TLS_DIR` may stay in the
native server's environment: the server ignores `GCSM_*`. Their former
`GCS_MIMIC_*` spellings fail with advice naming the replacement. The temporary native catalog above is
removed after a successful SIGTERM shutdown; use `--data-dir data` to keep a local catalog.
Since 0.18.0, ready reports the absolute `data_dir` without resolving symbolic
links, and `data_dir_state` is `created` for a catalog initialized by this start
or `opened` for an existing catalog. A directory without an initialized catalog
counts as `created`; a restart after initialization counts as `opened` even if
the previous process crashed before ready. Creating a catalog also emits one
info-level `data_dir_created` event on stderr with `data_dir` and a message
naming the path. Memory mode omits both ready fields and that event. The native
default remains `data`, relative to the working directory; starting elsewhere
can create a separate store. The fixed `protocol` and `gcs_api` ready fields
were removed; readers must remove those lookups.
The native example uses permissive mode, so XML reads bypass authorization.
On macOS and other Unix systems outside Linux/Android, restarting on the same
port may wait for TIME_WAIT to drain (about 30 seconds on the verified macOS
host, at most 65 seconds). A `bind_wait` event explains the bounded wait;
an existing live listener still causes startup to fail. Linux/Android enables
address reuse while preserving live-listener exclusivity. Windows is unchanged.
For a wildcard listen address, the loopback probe may miss a live listener on
a specific non-loopback IP; startup then waits up to 65 seconds before failing
with address-in-use rather than taking over that listener's traffic.
SIGINT/SIGTERM cancel the bind wait and release the catalog promptly.
For private objects, start with `--auth-mode strict --identity-file config/identities.json`
and follow the [public/private policy journey](getting-started.md#public-and-private-object-reads)
using the native URL helper.
The resulting binary needs no Rust, Python, curl or Go installation. CLI overrides
`GCS_MIMIC_` environment, JSON config and defaults; `--config` overrides
`GCS_MIMIC_CONFIG`. Config files are capped at 64 KiB; invalid settings fail before
readiness. The current configuration is JSON; future TOML settings are unavailable.
Independent configuration, TLS and identity errors are collected into stderr
JSON diagnostic batches before catalog access; warnings precede errors. Flags
that stand for a native setting are translated, and warn only when the
translation leaves something to know. Native values preserve their existing
precedence. Since 0.15.0, `FAKE_GCS_*` variables are not read. See
[migration diagnostics](fake-gcs-server-configuration.md#migration-diagnostics)
for the bounded input, redaction and `/data` inspection rules.

Runtime stderr is newline-delimited JSON with `event` and `level` fields.
This also applies to failed startup: `data_dir_created` may precede the
`diagnostics` event, so parse each line and select the event by name rather than
treating all of stderr as one JSON object.
`log_level` in JSON, `GCS_MIMIC_LOG_LEVEL` or `--log-level` selects a minimum
severity: `debug`, `info` (default), `warn` or `error`; `warning` aliases `warn`.
Debug adds connection completion, info includes seeding/stopping, warn includes
transport failures/timeouts and deferred cleanup, and error includes lock-release
failure. Informational diagnostics obey the same threshold; validation warnings
and errors remain visible at every level. Stdout `ready` and `stopped` are always emitted for automation.
Empty/unknown levels fail before catalog access.

Since 0.15.0, the server accepts every option with one or two hyphens, with
its value after a space or `=`, and without the word `serve` when the first
argument is an option. Words in an option name are joined by hyphens; since
0.20.0 an underscore spelling such as `--max_connections` stops startup and
names the hyphenated option.

| CLI option | Environment | Default | Range |
| --- | --- | --- | --- |
| `--config` | `GCS_MIMIC_CONFIG` | none | JSON config file of at most 64 KiB whose keys are the other options' names with underscores; variables and flags override it. It has no JSON key itself |
| `--listen` | `GCS_MIMIC_LISTEN` | `127.0.0.1:4443` | Numeric IP:port; port 0 allowed |
| `--port` | Port of `GCS_MIMIC_LISTEN` | `4443` | 0–65535; keeps the listen IP, so a binary stays on loopback. Releases up to 0.14.0 bind `0.0.0.0` instead |
| `--port-http` | Port of `GCS_MIMIC_LISTEN_HTTP` | `8000` | Native HTTP port with `scheme=both`; keeps the IP of `listen_http`, or else of `listen`; other schemes fail before startup |
| `--host` | IP of `GCS_MIMIC_LISTEN` | `127.0.0.1` | Numeric IP or `localhost`; keeps the listen port |
| `--log-level` | `GCS_MIMIC_LOG_LEVEL` | `info` | `debug`, `info`, `warn`, `error`; `warning` aliases `warn`; JSON key `log_level` |
| `--scheme` | `GCS_MIMIC_SCHEME` | `auto` (`https` up to 0.18.0) | `auto`, `http`, `https` or `both`; auto serves HTTP and HTTPS on the primary port, as each connection's first byte selects; https refuses plain HTTP; both uses primary HTTPS and secondary HTTP. TLS files choose the certificate and never make the port HTTPS-only |
| `--listen-http` | `GCS_MIMIC_LISTEN_HTTP` | Primary listen IP:8000 | Numeric IP:port, port 0 allowed; requires `scheme=both`; reject equal nonzero endpoints |
| `--grpc-listen` | `GCS_MIMIC_GRPC_LISTEN` | none (disabled) | JSON key `grpc_listen`; numeric IP:port (for example `127.0.0.1:4444`), port 0 allowed; separate gRPC listener that serves h2c, gRPC over TLS or both as `grpc_scheme` selects. For plaintext set Go `STORAGE_EMULATOR_HOST_GRPC` to its address; for TLS see [gRPC over TLS](slices/grpc-tls.md). It serves the scoped Storage v2 bucket, object, write and read RPCs and the legacy Storage v1 migration profile; other RPCs and unsupported fields return actionable, non-retryable `UNIMPLEMENTED`. See the [Storage v2 bucket](slices/grpc-v2-buckets.md), [object I/O](slices/grpc-v2-object-io.md), [update/copy](slices/grpc-v2-update-copy.md), [bidi read](slices/grpc-v2-bidi-read.md) and [Storage v1](slices/grpc-v1-legacy.md) contracts. |
| `--grpc-scheme` | `GCS_MIMIC_GRPC_SCHEME` | `auto` | JSON key `grpc_scheme`; `auto`, `h2c` or `tls`; requires `grpc_listen`. auto serves h2c and gRPC over TLS on the gRPC port, as each connection's first byte selects; h2c refuses TLS; tls refuses plaintext. TLS uses the HTTPS identity (`tls_cert` and `tls_key`, or the built-in development certificate), even with `scheme=http`, and negotiates ALPN `h2` only. See [gRPC over TLS](slices/grpc-tls.md) |
| `--trusted-listen` | `GCS_MIMIC_TRUSTED_LISTEN` | none (disabled) | JSON key `trusted_listen`; numeric IP:port, port 0 allowed; requires `auth_mode=strict`, rejects `unix_socket` and another listener's address. An extra plain HTTP listener, whatever `scheme`, for the application's own servers: a request without credentials acts as `trusted_principal`, or without one as the built-in `trusted-app@gcs-mimic.invalid`, under the normal strict checks, credentials authenticate as on the main listener, and a request with `Origin` or a `Sec-Fetch-Site` other than `none` gets 403. A Host other than an IP literal, a `localhost` name, a single-label name or a `trusted_allowed_hosts` entry gets 421, which keeps DNS rebinding pages out; responses carry `Cross-Origin-Resource-Policy: same-origin` and `X-Content-Type-Options: nosniff`. No gRPC. Never publish it; see the [trusted listener](container-usage.md#keep-private-buckets-private-with-a-trusted-listener) |
| `--trusted-principal` | `GCS_MIMIC_TRUSTED_PRINCIPAL` | the built-in `trusted-app@gcs-mimic.invalid` | JSON key `trusted_principal`; an identity of the identity document, or the built-in test signer with `test_signer=enabled`; requires `trusted_listen`. Without it, the built-in application identity holds `roles/storage.admin` in `seed_project` and in the project of every bucket the buckets document creates (each entry's `project`, or else the document's), so it can create buckets only there; name an explicit identity for other projects. It has no token and no key, so only the trusted listener acts as it. An identity document entry with its ID replaces those implicit grants. Ready reports the effective principal with the bound `trusted_listen` |
| `--trusted-allowed-hosts` | `GCS_MIMIC_TRUSTED_ALLOWED_HOSTS` | none | JSON key `trusted_allowed_hosts`; up to 32 comma-separated DNS names without ports or schemes that the trusted listener also accepts as Host, such as a dotted service alias; requires `trusted_listen` |
| `--unix-socket` | `GCS_MIMIC_UNIX_SOCKET` | none | JSON key `unix_socket`; plain HTTP on a Unix socket in a private (0700) parent directory, with no TCP listener; `scheme` must be `auto` or `http`, and an explicit `listen`, `listen_http`, `grpc_listen` or `trusted_listen`, or a TLS setting, beside it fails startup |
| `--tls-cert` | `GCS_MIMIC_TLS_CERT` | built-in development certificate | Optional PEM leaf-first chain, at most 1 MiB; requires matching key. Used by HTTPS and by gRPC over TLS; refused when no listener serves TLS |
| `--tls-key` | `GCS_MIMIC_TLS_KEY` | built-in development key | Optional matching unencrypted PEM private key, at most 1 MiB; requires certificate |
| `--tls-handshake-timeout-ms` | `GCS_MIMIC_TLS_HANDSHAKE_TIMEOUT_MS` | 5000 | 0 disables, no upper limit; HTTPS and gRPC TLS handshakes, counted from accept, within connection admission |
| `--data-dir` | `GCS_MIMIC_DATA_DIR` | `data` relative to cwd | Nonempty path; exclusive catalog ownership |
| `--backend` | `GCS_MIMIC_BACKEND` | `disk` | `disk` or `memory`; memory never opens the data directory and loses all data at exit; see the [RAM backend](slices/memory-backend.md) |
| `--memory-max-bytes` | `GCS_MIMIC_MEMORY_MAX_BYTES` | Half of what remains of the machine's memory, or of the container's memory limit when lower, after 32 MiB for the catalog, kept within 64 MiB–1 GiB; 1 GiB where neither can be read, which is every system but Linux | 1–1099511627776; `backend=memory`: object bytes in RAM plus chunk overhead |
| `--memory-catalog-max-bytes` | `GCS_MIMIC_MEMORY_CATALOG_MAX_BYTES` | 16777216 (16 MiB) | 1048576–1099511627776; `backend=memory`: SQLite catalog pages in RAM, counted apart from the object bytes. Tuning setting: the name and range are kept, what a value does is not promised |
| `--seed-dir` | `GCS_MIMIC_SEED_DIR` | none | JSON key `seed_dir`; read-only bucket-directory input applied before readiness on every startup, and again every `seed_watch_interval_ms` while the server runs. Wins over `default_seed_dir` |
| `--default-seed-dir` | `GCS_MIMIC_DEFAULT_SEED_DIR` | none; the image sets `/data` | JSON key `default_seed_dir`. Used only when `seed_dir` is unset, the directory exists and it does not overlap the data directory; otherwise silently ignored |
| `--seed-content-type` | `GCS_MIMIC_SEED_CONTENT_TYPE` | `extension` | JSON key `seed_content_type`; `extension` uses the pinned filename-extension table, `octet-stream` stores `application/octet-stream` |
| `--seed-project` | `GCS_MIMIC_SEED_PROJECT` | `local-project` | Existing bucket project validation; administrative import |
| `--max-seed-entries` | `GCS_MIMIC_MAX_SEED_ENTRIES` | 0 (unlimited) | 0–2^64−1; files and directories in `seed_dir`. A seed is one atomic publication, so its memory and time grow with the tree. A positive value stops there and names the setting. Without one, a tree past 10,000 entries logs `seed_tree_large` once per start |
| `--max-seed-depth` | `GCS_MIMIC_MAX_SEED_DEPTH` | 0 (unlimited) | 0–1024; directory levels below a seed bucket |
| `--seed-watch-interval-ms` | `GCS_MIMIC_SEED_WATCH_INTERVAL_MS` | 1000 | 0–86400000; the wait between passes that replay `seed_dir` again while the server runs. 0 replays it only at startup |
| `--buckets-file` | `GCS_MIMIC_BUCKETS_FILE` | none | JSON v1; validate all entries and create missing buckets before seed; existing buckets are preserved. At most 1 GiB, or with `max_buckets_per_batch` set, 1 KiB per allowed bucket and at least 32 MiB |
| `--buckets` | `GCS_MIMIC_BUCKETS` | none | JSON key `buckets`; the `buckets_file` document itself, with the same format, limits and validation, so a Compose file can hold it in `environment:`. In the JSON config file the value is the document object or a string containing it, and there the config file's 64 KiB limit bounds it. Naming it with `buckets_file` fails startup. Diagnostics name `buckets` and the entry path, never the document text |
| `--buckets-mode` | `GCS_MIMIC_BUCKETS_MODE` | `reconcile` | `create` or `reconcile`; JSON key `buckets_mode`; requires `buckets_file` or `buckets`, and governs both. `reconcile` writes each entry's written fields to its existing bucket, except its location and owner, and leaves the members an entry does not write to the API; `create` keeps existing buckets as they are. Named `buckets_file_mode` before 0.20.0, which now stops startup. See [bucket initialization](slices/bucket-initialization.md) |
| `--max-buckets-per-batch` | `GCS_MIMIC_MAX_BUCKETS_PER_BATCH` | 0 (unlimited) | 0–2^64−1; buckets one buckets document (`buckets_file` or `buckets`) or one seed may declare, not all buckets of the server. Either is one atomic publication, so its memory grows with them |
| `--api-base-url` | `GCS_MIMIC_API_BASE_URL` | Each request's Host and connection scheme | Set it to fix the advertised origin. A Host that selects an XML virtual bucket uses the configured domain with the same port, never the bucket label. An invalid or missing Host falls back to the bound listener URL: wildcard IP becomes loopback and port 0 becomes the allocated port. Explicit absolute HTTP(S) base with optional base path, no credentials/query/fragment. Ready reports the explicit or bound base |
| `--public-base-url` | `GCS_MIMIC_PUBLIC_BASE_URL` | none | JSON key `public_base_url`; the public origin for XML host routing and for the URL helpers given an explicit config file |
| `--xml-virtual-host-domains` | `GCS_MIMIC_XML_VIRTUAL_HOST_DOMAINS` | none | Up to 32 comma-separated base DNS names under which an XML request names its bucket in the host; empty lists none |
| `--max-connections` | `GCS_MIMIC_MAX_CONNECTIONS` | 1024 | 1–1048576; total across listeners, including TLS handshakes. Startup raises the soft open-file limit to three per connection plus 64, and warns when it cannot |
| `--max-grpc-streams` | `GCS_MIMIC_MAX_GRPC_STREAMS` | 100 | 1–65536; requires `grpc_listen`. Concurrent streams per gRPC connection. Each can buffer a request message of up to 4 MiB and its encoded response, so one connection can reach 400 MiB of requests; lower it to limit that memory. With a gRPC listener, startup also raises the open-file limit toward connections times streams times two, without a warning when that falls short |
| `--max-resumable-sessions` | `GCS_MIMIC_MAX_RESUMABLE_SESSIONS` | 0 (unlimited) | 0–4294967295; active resumable uploads |
| `--max-rewrite-sessions` | `GCS_MIMIC_MAX_REWRITE_SESSIONS` | 0 (unlimited) | 0–4294967295; unfinished rewrites |
| `--worker-threads` | `GCS_MIMIC_WORKER_THREADS` | Available CPUs from 2 to 8 | 1–1024; on Linux the available CPUs honor a container's quota and affinity. Tuning setting: the name and range are kept, what a value does is not promised |
| `--max-blocking-threads` | `GCS_MIMIC_MAX_BLOCKING_THREADS` | 8 | 1–1024. Tuning setting: the name and range are kept, what a value does is not promised |
| `--header-read-timeout-ms` | `GCS_MIMIC_HEADER_READ_TIMEOUT_MS` | 30000 (30 seconds) | 0 disables, no upper limit; request head arrival, gRPC handshake and HTTP/2 ping acknowledgement |
| `--body-inactivity-timeout-ms` | `GCS_MIMIC_BODY_INACTIVITY_TIMEOUT_MS` | 0 (disabled) | 0 disables, no upper limit; silence while a request body on any route, a response body or a gRPC stream is in flight |
| `--request-timeout-ms` | `GCS_MIMIC_REQUEST_TIMEOUT_MS` | 180000 (3 minutes) | 0 disables, no upper limit; handler time before a response starts, excluding time spent waiting for request body bytes |
| `--keep-alive-timeout-ms` | `GCS_MIMIC_KEEP_ALIVE_TIMEOUT_MS` | 120000 (2 minutes) | 0 disables, no upper limit; idle time between HTTP/1.1 requests on one connection and on gRPC connections |
| `--object-request-timeout-ms` | `GCS_MIMIC_OBJECT_REQUEST_TIMEOUT_MS` | 0 (disabled) | 0 disables, no upper limit; absolute upload/media deadline |
| `--catalog-wait-timeout-ms` | `GCS_MIMIC_CATALOG_WAIT_TIMEOUT_MS` | 120000 (2 minutes) | 0 waits without a limit; upload advisory/commit wait, the wait for a busy upload session, and the wait of a reset, reseed, publication or management call for its turn. Tuning setting: the name and range are kept, what a value does is not promised |
| `--shutdown-timeout-ms` | `GCS_MIMIC_SHUTDOWN_TIMEOUT_MS` | 5000 | 0 waits for unfinished requests without a limit |
| `--max-object-bytes` | `GCS_MIMIC_MAX_OBJECT_BYTES` | 5497558138880 (5 TiB) | 1–5497558138880 (5 TiB); also caps gzip upload expansion, so lower it on a shared or exposed server |
| `--auth-mode` | `GCS_MIMIC_AUTH_MODE` | `permissive` | `permissive` or `strict`; strict requires an identity document (`identity_file` or `identities`), which permissive accepts only with `signed_urls=verify`, unless the settings ask for a built-in identity: `trusted_listen` without `trusted_principal`, or `test_signer=enabled`. Then strict starts with the built-in identities only, and ready reports `"identities":0` |
| `--compat-profile` | `GCS_MIMIC_COMPAT_PROFILE` | `native` | `native` or `fake-gcs-server`; JSON key `compat_profile`; independent of authentication. The source bucket profile supplies `seed_project` when creation omits `project`; see the [contract](slices/bucket-core-parity.md). `fake-gcs-server` was named `legacy-emulator` before 0.20.0, which now stops startup and names it. |
| `--cors-fallback` | `GCS_MIMIC_CORS_FALLBACK` | `allow-all` when permissive, `none` when strict | `none` or `allow-all`; JSON key `cors_fallback`; an explicit value wins. XML/public CORS for buckets without stored rules; `allow-all` allows any origin, and buckets with stored rules always follow them. The permissive default notes once per bucket, at `info`, a request it allowed that Cloud Storage would refuse. Ready reports the effective value; see [CORS fallback](slices/cors-fallback.md) |
| `--signed-host-port` | `GCS_MIMIC_SIGNED_HOST_PORT` | `lenient` for the built-in test signer's own signatures where it is enabled, otherwise `exact` | `exact` or `lenient`; JSON key `signed_host_port`; an explicit value wins and applies to every signer. `lenient` also accepts a V4 signature whose canonical host omits the port of the request Host, as Go storage signs; every other signed part stays bound. An explicit `lenient` requires signature verification (strict, or `signed_urls=verify`); `exact` is always accepted. Ready reports the effective value, and while it is `lenient` adds `signed_host_port_signers`: `all`, or `test-signer` for the default. See [signed URLs](signed-urls.md) |
| `--identity-file` | `GCS_MIMIC_IDENTITY_FILE` | none | JSON identity registry, at most 16 MiB with no limit on its number of identities; with `strict`, or with permissive `signed_urls=verify`, where identities may declare only `id` and `public_keys` |
| `--identities` | `GCS_MIMIC_IDENTITIES` | none | JSON key `identities`; the `identity_file` registry itself, with the same format, limits and pairing rules. In the JSON config file the value is the registry object or a string containing it, and there the config file's 64 KiB limit bounds it. Naming it with `identity_file` fails startup. Diagnostics name `identities` and the entry index, never tokens |
| `--signed-urls` | `GCS_MIMIC_SIGNED_URLS` | `ignore` when permissive, `verify` when strict | `ignore` or `verify`; JSON key `signed_urls`. Permissive `verify` [checks signed XML requests](signed-urls.md#verifying-signed-requests-in-permissive-mode) as strict mode does, then grants permissive access; strict rejects `ignore`. It covers signed URLs, V2/V4/AWS4 `Authorization` header signatures and POST policies, so S3-style clients that sign with made-up HMAC keys are rejected once `verify` is on |
| `--test-signer` | `GCS_MIMIC_TEST_SIGNER` | `enabled` when permissive with `signed_urls=verify`, or strict with an identity document that declares `test-signer@gcs-mimic.invalid`; otherwise `disabled` | `enabled` or `disabled`; JSON key `test_signer`; an explicit value wins. The [built-in test signer](signed-urls.md#built-in-test-signer) `test-signer@gcs-mimic.invalid`, whose private key is published, so anyone can authenticate as it; enabling it in strict mode warns at startup, at the input that enabled it, and enabling it while signatures are ignored fails startup. In strict mode, unless the identity document declares it, it holds `roles/storage.objectUser` in `seed_project` and in the project of every bucket the buckets document creates, which reads and writes objects but administers no IAM or ACL. Ready reports the effective value. Local tests only |
| `--default-soft-delete-retention-seconds` | `GCS_MIMIC_DEFAULT_SOFT_DELETE_RETENTION_SECONDS` | 0 (off) | 0, or 1–7776000 (90 days); applies to new native buckets created without `softDeletePolicy`, whichever backend. Deleted and replaced objects keep their bytes for this long; 0 frees them at once. Cloud Storage defaults to 604800 and accepts 7 to 90 days, so the default and the range below seven days are local; the 90-day ceiling is Cloud Storage's. Buckets that store a policy keep it |
| `--default-location` | `GCS_MIMIC_DEFAULT_LOCATION` | `US` | Location of native buckets created without one: case-insensitive official regions, predefined dual-regions and `US`, `EU` or `ASIA`; an explicit location wins, and an empty value means `US` |
| `--local-creator-email` | `GCS_MIMIC_LOCAL_CREATOR_EMAIL` | `local-user@gcs-mimic.invalid` | Native permissive profile only: new objects record `user-EMAIL` as `owner` and an OWNER ACL entry. Empty keeps `project-owners-N` alone. It labels the writer and grants nothing |
| `--lifecycle-execution` | `GCS_MIMIC_LIFECYCLE_EXECUTION` | `enabled` | JSON `lifecycle_execution`; `enabled` or `disabled`. Disabled preserves stored rules without execution, including forced runs. Ready reports the effective value; see [upgrade behavior](slices/lifecycle-execution.md) |
| `--admin-enabled` | `GCS_MIMIC_ADMIN_ENABLED` | `false` | Enables the local `/_internal` administration routes, such as reset and reseed; isolate the listener when enabled |
| `--admin-principal` | `GCS_MIMIC_ADMIN_PRINCIPAL` | none | Strict mode: the registered identity that may use the local management routes; required with `admin_enabled` in strict mode |
| `--admin-allowed-hosts` | `GCS_MIMIC_ADMIN_ALLOWED_HOSTS` | none | Up to 32 comma-separated DNS names without ports that management routes also accept as Host; local service, IP and reserved names and configured endpoint hosts are already accepted; empty lists none |
| `--pubsub-emulator-host` | `GCS_MIMIC_PUBSUB_EMULATOR_HOST` | none; `PUBSUB_EMULATOR_HOST` is also read | `HOST:PORT` of an explicit local HTTP Pub/Sub emulator; production Pub/Sub is never used |
| `--event-pubsub-project-id` | `GCS_MIMIC_EVENT_PUBSUB_PROJECT_ID` | none | Project of the global notification topic; with `event_pubsub_topic` and a Pub/Sub emulator, matching object events of every bucket are published there |
| `--event-pubsub-topic` | `GCS_MIMIC_EVENT_PUBSUB_TOPIC` | none | Name of the global notification topic |
| `--event-bucket` | `GCS_MIMIC_EVENT_BUCKET` | all buckets | Global rule filter; requires the topic settings |
| `--event-object-prefix` | `GCS_MIMIC_EVENT_OBJECT_PREFIX` | all object names | Global rule filter; requires the topic settings |
| `--event-list` | `GCS_MIMIC_EVENT_LIST` | `finalize` | Comma-separated `finalize`, `delete`, `metadataUpdate` and `archive`, or `none`, which turns the configured global rule off; a value other than `finalize` requires the topic settings |

The table lists the common options. Run `gcs-mimic serve --help` for every option,
including the Pub/Sub event, Unix socket, public URL and XML virtual-host
settings.

Directory synchronization was removed: `seed_dir` is read-only input, replayed at startup and every `seed_watch_interval_ms` while the server runs, and never written to. Supplying a removed `sync_*` setting stops startup with a message that points at `seed_dir`.
A seed directory that still holds synchronization's `.gcs-mimic-sync.json` or
`.gcs-mimic-sync-work` also stops startup, and gcs-mimic leaves both as they are:
inspect them, delete them yourself and restart.

To accept HTTP and HTTPS together, run:

```sh
target/debug/gcs-mimic serve --scheme both \
  --listen 127.0.0.1:4443 --listen-http 127.0.0.1:8000 --data-dir data
```

Both listeners use the same catalog, authentication and total connection limit.
Ready retains the primary `listen` and adds a `listeners` array with each actual
address/scheme. Without `--api-base-url`, links use the scheme of the listener each
request arrived on; the base that ready reports, which a request without a usable Host
falls back to, uses primary HTTPS. Supply `--api-base-url` for one fixed reachable origin.
Port zero allocates each listener independently. Either bind failure prevents
ready and releases the sockets/catalog; shutdown closes both. Compose users
must publish the second HTTP port explicitly. TLS clients still need CA trust
and a matching SAN, as described in the HTTPS section.

The identity document is read once at startup; an invalid registry, `strict` without
`identity_file` or `identities` (unless a built-in identity was asked for, as the
`--auth-mode` row says), or either setting while permissive mode ignores
signatures fails before readiness. Run
`gcs-mimic url public --help` for the URL helper, which accepts no serve options.

HTTP/1.1 connections stay open for further requests, with a 64 KiB parser buffer and
64 headers. Each request has its own deadlines. An idle connection closes when no next
request starts within `--keep-alive-timeout-ms` (default two minutes). When a client waits
for a slot at a full server, the connection that turned idle first closes, and only that
one, so pooled clients keep the others. A request head must arrive within
`--header-read-timeout-ms` (default 30 seconds).

Cloud Storage [documents no seconds](sources.md#timeouts-and-limits-behind-the-local-defaults)
for these limits, so the defaults are local choices that a slow client should not reach.
A stalled request body on any route, such as an upload, a metadata PATCH or a batch, and a
stalled download have no limit by default; `--body-inactivity-timeout-ms` sets one, and each
progressing chunk renews it. Upload/media requests have no absolute ceiling by
default; `--object-request-timeout-ms` sets one that chunks cannot renew.
A handler that has not started its response gets `--request-timeout-ms` (default three minutes),
which never counts time spent waiting for request body bytes. Expiry before a response
returns a retryable error without publication, chosen by the limit that expired: a silent
request body answers JSON 408 `uploadBrokenConnection` or XML 400 `RequestTimeout`, an
upload past `--object-request-timeout-ms` answers 408 `uploadBrokenConnection`, and a handler
past `--request-timeout-ms` answers 503 `backendError`. Expiry during download truncates the
stream after its headers and closes the connection. A deadline response, or a rejection
that leaves the request body unread, closes the connection; the server then keeps
reading and discarding client input for up to 30 seconds, so a rejected upload still
reads its response instead of a connection reset. Accepted TCP connections enable TCP
keep-alive (30 seconds idle, then four probes 15 seconds apart), so an idle connection to a
dead peer releases its slot after 90 seconds, even with every limit disabled. A socket with
unacknowledged data falls under the kernel's retransmission limit instead.
Advisory checks and post-EOF storage waits each default to two minutes,
capped by any remaining absolute request budget, and return 503 `backendError` on expiry.
After a post-EOF timeout the mutation outcome is unknown: the commit may still complete,
so re-read state or retry with generation/metageneration preconditions. Complete bodies
may also commit after disconnect or shutdown. SQLite lock waiting retains five seconds;
background filesystem work and shutdown catalog close have no separate execution bound.
Uploads share the `max_connections` limit (default 1024), with excess connections
waiting for capacity in the listen backlog (requested at 1024; macOS lowers it to
`kern.ipc.somaxconn`, 128 by default, so several hundred connections opened in the same instant
can be [reset by the kernel](evidence/zero-config-defaults.md#simultaneous-connections-on-macos)).
There is no separate upload admission cap. Each upload uses
a two-slot channel with at most 64 KiB
per chunk, and independent size checks before publication. HTTP downloads and gRPC
`ReadObject` pull frames from the selected generation as the connection can send them.
No transaction or blocking worker waits for incoming body data.
Unknown routes return 404 without body reads; probes retain
GET/HEAD support and body rejection. Catalog work has 32 admission slots that later calls
wait for, one
executing job on a dedicated catalog thread, a 2 MiB SQLite cache, at most 64 cached
prepared statements and no memory map. With the disk backend, object and bucket reads also run
on up to eight read-only connections with their own threads, started only as reads overlap, each
with a 1 MiB SQLite cache. Repeated reads of live objects with permissive access answer from
memory until the next catalog write: at most 4096 records and 16 MiB of them, and at most 1024
files kept open or a quarter of the open-file limit, whichever is lower. Object bytes stay in the
operating system's page cache. The runtime bounds the blocking threads used
for file I/O; catalog jobs do not wait for them. Queued/cancelled operations retain
directory ownership until execution finishes. Before confirmed EOF, a timeout/disconnect aborts the upload without
publishing partial bytes. Early rejections send a response and half-close the socket, then
discard at most 256 KiB for at most 100 ms. Generic admitted catalog writes and completed
upload bodies can still commit after the client disconnects; clients must read back state
when the response is lost. Trickle uploads cannot renew the absolute request ceiling;
cancelled uploads remain tracked until their cleanup finishes. A client that drops its
request gives up its place in the catalog queue. Requests that arrive during a reset, reseed
or seed commit wait and then run against the state it left. A client that stays connected
without sending its upload body holds up a reset for up to `catalog_wait_timeout_ms`, and new
uploads wait behind the reset meanwhile. The reset then answers 503 and changes nothing.

### Catalog schema upgrades

Older catalogs migrate automatically, one way and in order, to the current schema 59;
the log names the versions. A binary supporting only schema 57 cannot open a directory
migrated to 58 or 59. Versions 0.28.0, 0.28.1, 1.0.0, 1.0.1 and 1.0.2 use schema 59, 0.26.0 and
0.27.0 used schema 57, 0.25.0 schema 54, 0.8.0 schema 48 and 0.7.0 schema 35. Back up
the stopped data directory before upgrading, and restore it with its matching
executable to roll back.
Schema 58 removes the records of the directory synchronization that releases up to 0.27.0
had. When they name files that may hold edits, the upgrade first lists them in
`sync-retired.json` in the data directory (`sync-retired.1.json` and on when one with other
content exists): the copies in `sync-conflicts/`, the entries that may remain in
`.gcs-mimic-sync-work/` of each formerly synchronized folder, and the folders, with paths as
the old process saw them. Nothing is deleted. The upgrade warns once with
`sync_retired_files_listed`, and each start warns with `sync_retired_files` while a manifest
remains or `sync-conflicts/` holds entries; delete a manifest after checking it to
acknowledge it. `--log-level error` hides these warnings; see
[files left by directory synchronization](container-usage.md#files-left-by-directory-synchronization).
Migrated catalogs do not import fixtures. Unreleased schema-v2 catalogs are rejected
without changing their data; automatic recovery of deleted v2 generations is unavailable.
Recovery ignores `.DS_Store` and `._*` OS metadata; other invalid storage entries stop
startup with a path diagnostic. Object `selfLink` addresses the current resource without
a generation query; `mediaLink` selects the returned generation.

## Initialize missing buckets from a file

After building the binary, run this from the repository root:

```sh
target/debug/gcs-mimic serve --scheme http --buckets-file config/buckets.json
```

This creates `initialized-assets` with XML CORS and versioning and
`initialized-private` in a different project with PAP enforced. The stdout ready
event includes `buckets` with `created`, `existing`, `project_mismatches`,
`unapplied` and `reconciled`.
Without a selector its outcome is `disabled`; an empty list is `applied` with zeros.
The selector also accepts `GCS_MIMIC_BUCKETS_FILE` or server JSON `buckets_file`,
using CLI > environment > config. Relative paths use the process working directory.

`--buckets`, `GCS_MIMIC_BUCKETS` or server JSON `buckets` carries the same document
inline instead of a path, so a Compose service can keep it in `environment:`:

```yaml
services:
  gcs:
    environment:
      GCS_MIMIC_BUCKETS: >-
        {"version":1,"project":"local-project",
         "buckets":[{"name":"app-uploads"}]}
```

When the buckets need no settings, list their names instead of a document:
`GCS_MIMIC_BUCKETS=app-uploads,app-exports` creates each one in the seed
project with default settings, as the document with one `{"name":...}` entry
per bucket would. A value that starts with `{` is a document. Releases up to
0.23.0 accept only a document.

`gcs-mimic buckets new` writes a document for either setting: it asks for each
bucket and its settings on a terminal, or takes `--name NAME` and settings as
flags, and prints JSON, one `GCS_MIMIC_BUCKETS` line or a Compose
`environment:` block after checking it as startup would. A private bucket, or
`--auth-mode strict`, adds the strict settings for a trusted listener on
`127.0.0.1:4444`, or names them as `serve` options for a JSON file. See
[writing a document](slices/bucket-initialization.md#writing-a-document-with-buckets-new).

The ready field `buckets` reports the same counts for either setting; it never
repeats the document, and it is not the seed's `seed.buckets` count. Naming both
settings fails startup. gcs-mimic reads the value as plain text, but Compose expands
`${VAR}` in it first, so write a literal `$` as `$$`.

The document is the source of truth for what its entries write. At each start,
`--buckets-mode reconcile`, the default for a file and an inline document alike,
writes each entry's written fields to its existing bucket, except its location and
owner: an edit to the document applies, and an API change to a written field is
undone, while members the entry does not write keep their API values. Restart with
the same data directory to retain those API changes and object versions.
`--buckets-mode create` only creates missing buckets instead; an edited entry it did
not apply warns on stderr and counts as `unapplied`. Removed entries remain stored. Different existing projects warn without changing owners.
Initialization runs before seed, using local administrative authority in strict
and permissive modes, and grants no API permissions beyond an entry's
`iamPolicy`. Invalid entries stop startup with complete diagnostics and no ready
event. ACLs, lifecycle, UBLA, `iam`, policy fields other than `bindings` and
unknown fields are rejected even when empty or disabled. Limits are
16 MiB per entry and a file of 1 GiB. With `max_buckets_per_batch` set, the file instead
has 1 KiB per allowed bucket and at least 32 MiB. See the [schema](slices/bucket-initialization.md)
and [read-only Compose example](container-usage.md#initialize-bucket-settings).

## Seed a native catalog and read a byte range

After building the native binary above, run this standalone example in Bash from
the repository root. It uses fresh data and a separate seed directory.

```sh
unset GCS_MIMIC_API_BASE_URL
seed_demo=$(mktemp -d)
mkdir -p "$seed_demo/fixtures/example-bucket"
printf 'hello world' > "$seed_demo/fixtures/example-bucket/hello.txt"
./target/release/gcs-mimic serve --scheme http --listen 127.0.0.1:0 \
  --data-dir "$seed_demo/data" --seed-dir "$seed_demo/fixtures" \
  --seed-project local-project > "$seed_demo/server.log" 2>&1 &
seed_pid=$!
trap 'kill -TERM "$seed_pid" 2>/dev/null || true' EXIT
for attempt in $(seq 1 100); do
  if jq -e 'select(.event == "ready")' "$seed_demo/server.log" >/dev/null; then break; fi
  kill -0 "$seed_pid"
  sleep 0.1
done
seed_endpoint="http://$(jq -r 'select(.event == "ready") | .listen' "$seed_demo/server.log")"
./target/release/gcs-mimic healthcheck --url "$seed_endpoint/_internal/ready"
curl --disable --noproxy '*' --fail \
  "$seed_endpoint/storage/v1/b/example-bucket/o/hello.txt?alt=media" > "$seed_demo/full.txt"
printf 'hello world' | cmp - "$seed_demo/full.txt"
curl --disable --noproxy '*' --fail-with-body -sS -D "$seed_demo/range.headers" \
  -H 'Range: bytes=0-4' \
  "$seed_endpoint/download/storage/v1/b/example-bucket/o/hello.txt?alt=media" > "$seed_demo/range.txt"
printf 'hello' | cmp - "$seed_demo/range.txt"
sed -n '1,20p' "$seed_demo/range.headers"
printf 'Range body: '; sed -n '1p' "$seed_demo/range.txt"; printf '\n'
kill -TERM "$seed_pid"
wait "$seed_pid"
trap - EXIT
jq . "$seed_demo/server.log"
rm -r "$seed_demo"
```

Expect 206, `Content-Range: bytes 0-4/11`, `Content-Length: 5` and `hello`.
Closed/open/suffix ranges use stored bytes; pin `generation` when assembling
multiple requests. Unsatisfiable ranges return 416, a JSON media download ignores
If-Range as Cloud Storage does, and a multi-range request returns 501. A
gzip object that must be gunzipped ignores Range and returns the whole expanded
object with 200. See the [range contract](slices/json-object-range.md)
for local malformed/multiple-range fallback rules and header-parity limits.

Each top-level seed directory names a bucket; nested regular files name objects
with `/` separators. Empty bucket directories work. Imported objects take their
MIME from the pinned filename-extension table (`seed_content_type=extension`,
the default); `octet-stream` stores
`application/octet-stream`. Size, MD5 and CRC32C come from
their bytes. Keep fixtures stable and read-only throughout startup. Symlinks,
special files, invalid names and overlapping roots fail before readiness.
Traversal has no limit by default, so memory and time grow with the tree; a tree past 10,000
entries logs `seed_tree_large` once per start. A positive `max_seed_entries` or
`max_seed_depth` stops there and names the setting. Seeding uses absolute paths, so on macOS
a path past `PATH_MAX` (1024 bytes) fails with the operating system's error for a name that is
too long. `max_object_bytes` applies per new file. No sidecar metadata is imported.

Seeding runs on every startup while a seed directory is
in effect. Missing buckets are created and existing ones keep their settings;
a bucket owned by a project other than `seed_project` stops startup. A missing
object is created. An object exactly matching what seeding would write (same
bytes and seed Content-Type, with no Content-Encoding, Content-Disposition,
Content-Language, Cache-Control, custom time or custom metadata) keeps its
generation. Any other difference, including API metadata edits, is replaced as
a new live generation with seed default metadata (versioned buckets keep the
previous one as noncurrent). Since 0.8.0, a changed protected fixture
fails the complete prepared-tree replay, preserving the preceding namespace and
emitting no ready event. An identical protected fixture is unchanged. Holds and
storage class are not part of same-body comparison. Objects seeding did not
publish are untouched; removing a seed file deletes the object seeding published
for it, unless an API request changed it or a hold or retention period protects
it; on Windows, where nothing proves a file absent, the object stays, and
startup warns about it and every pass reports it until the object is deleted
through the API or a reset clears the catalog. While the server runs, a pass applies changed, added and removed seed files
every `seed_watch_interval_ms` (1000 by default; 0 stops it), and with
`--admin-enabled`, `gcs-mimic seed wait` returns once a pass applied them. A
bucket an API request deleted or created again stays as that request left it
while the server runs, even when its directory is removed and added back; a
reseed or a restart replays the directory. A pass that cannot run, such as one
whose `seed_dir` went away, emits a `seed_pass_failed` warning with its whole
cause, once for each run of such passes and again only when the reason changes,
and the first pass that runs again emits an info-level `seed_pass_recovered`
event; see
[passes while the server runs](slices/seed.md#passes-while-the-server-runs).
Since 0.8.0, an opt-in [reseed endpoint](slices/atomic-seed-reseed.md)
(with `--admin-enabled`) offers disk merge and RAM replacement. The ready event's `seed` field reports `buckets` and
`objects` (newly created), `replaced`, `unchanged`, `blocked` and
`skipped_os_metadata`; successful atomic replay has `blocked=0`. 0.7.0 and earlier
skipped a changed protected fixture and counted it as `blocked`. 0.2.1 and earlier imported seed files once into a fresh
catalog with an `octet-stream` default; see the
[0.3.0 release notes](releases/0.3.0.md). Import is administrative in both profiles; strict API reads
still need a permitted local bearer token. See the [seed contract](slices/seed.md).

### Seed with Compose

Use a separate project with a new volume. Build its image from this checkout;
the seed source is the checked-in `fixtures/local-bucket/hello.txt`.

```sh
export COMPOSE_PROJECT_NAME=gcs-mimic-seed-demo-$$
export GCSM_IMAGE="gcs-mimic:seed-demo-$$"
docker build -t "$GCSM_IMAGE" .
export GCSM_PORT=0
docker compose -f compose.yaml -f compose.http.yaml -f compose.seed.yaml up -d --wait
seed_address=$(docker compose -f compose.yaml -f compose.http.yaml -f compose.seed.yaml port gcs 4443)
curl --disable --noproxy '*' --fail "http://$seed_address/storage/v1/b?project=local-project"
curl --disable --noproxy '*' --fail "http://$seed_address/storage/v1/b/local-bucket/o"
curl --disable --noproxy '*' --fail \
  "http://$seed_address/storage/v1/b/local-bucket/o/hello.txt?alt=media"
docker compose -f compose.yaml -f compose.http.yaml -f compose.seed.yaml stop
```

The last response is `Hello from the emulator.` followed by a newline. The override
mounts fixtures read-only. Keep both `-f` arguments on restart/recreate commands;
add `-f compose.strict.yaml` and the local admin bearer token for strict mode.
Ordinary `stop` or `down` preserves data. To delete only this disposable demo's
emulator data, explicitly run `docker compose -f compose.yaml -f compose.http.yaml -f compose.seed.yaml
down --volumes`; the next `up -d --wait` imports into the fresh volume. A plain
restart also reapplies the fixtures as described above.
This complete guide, including bucket versioning/default holds, resumable upload,
seeded Compose and strict bucket IAM/public/private journeys, passed on 2026-10-22;
see the [final bucket integration evidence](evidence/bucket-core-parity.md).
