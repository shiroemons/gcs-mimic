# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
FROM rust:1.100.1-slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578 AS build
ARG TARGETARCH
WORKDIR /build
# Cargo reads this as its job count. Two keeps `just check-containers`, which builds
# both architectures at once, within a small Docker host; CI raises it on its own runners.
ARG CARGO_BUILD_JOBS=2
RUN --mount=type=bind,source=scripts/install-musl-tools.sh,target=/app/scripts/install-musl-tools.sh \
    /app/scripts/install-musl-tools.sh
# The archive is committed because a musl.libc.org timeout otherwise fails the whole image build.
# `xtask release notices` below verifies its pinned SHA-256, as it does for the release archives.
COPY distribution/notices/musl-1.2.5/musl-1.2.5.tar.gz ./target/release-notices/
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
# Carries the SQLite build flags that the read path depends on for its concurrency.
COPY .cargo/config.toml ./.cargo/config.toml
COPY xtask/Cargo.toml ./xtask/Cargo.toml
COPY xtask/src ./xtask/src
COPY src ./src
# The built-in test signer embeds the published test key pair from its one repository copy.
COPY fixtures/signing/test-only-private.pem fixtures/signing/test-only-public.pem ./fixtures/signing/
COPY compatibility/upstream/json-schemas.json ./compatibility/upstream/json-schemas.json
COPY LICENSE-MIT LICENSE-APACHE ./
COPY distribution/notices ./distribution/notices
# A static musl binary needs no C library, certificates or time zone data at run time, so the
# runtime starts from scratch. Fat LTO with opt-level "s" made the musl binary about 30% smaller
# and matched the default profile's throughput in a short local run, while "s" under the default
# thin LTO was slower; the release archives keep the default profile.
RUN case "$TARGETARCH" in \
        amd64) target=x86_64-unknown-linux-musl ;; \
        arm64) target=aarch64-unknown-linux-musl ;; \
        *) echo "unsupported TARGETARCH: $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && triple=$(echo "$target" | tr - _) \
    && export "CC_$triple=musl-gcc" "CARGO_TARGET_$(echo "$triple" | tr a-z A-Z)_LINKER=musl-gcc" \
    && rustup target add "$target" \
    && cargo fetch --locked \
    && cargo build --locked --offline --release --target "$target" --bin gcs-mimic \
        --config 'profile.release.strip="symbols"' --config 'profile.release.lto="fat"' \
        --config 'profile.release.opt-level="s"' \
    && cp "target/$target/release/gcs-mimic" /gcs-mimic \
    && cp "/usr/share/doc/gcc-$(cc -dumpversion)-base/copyright" target/release-notices/GCC-COPYRIGHT \
    && cargo run --locked --offline --release --package xtask -- release notices "$target" /distribution-licenses \
    && install -d -o 10001 -g 10001 /runtime-data \
    && install -d -m 1777 /runtime-root/tmp

FROM scratch AS runtime
LABEL org.opencontainers.image.source="https://github.com/shiroemons/gcs-mimic"
LABEL org.opencontainers.image.licenses="MIT OR Apache-2.0"
WORKDIR /app
# Imports spool to the temporary directory; scratch has none. Copying its parent keeps the mode,
# which `COPY dir/ dest/` would drop, leaving a directory the unprivileged user cannot write.
COPY --link --from=build /runtime-root/ /
COPY --link --from=build --chown=10001:10001 /runtime-data/ /var/lib/gcs-mimic/
COPY --link --from=build /gcs-mimic /usr/local/bin/gcs-mimic
COPY --link --from=build /distribution-licenses/ /usr/share/licenses/gcs-mimic/
# Preserve the numeric identity used by existing persistent volumes.
USER 10001:10001
EXPOSE 4443
STOPSIGNAL SIGTERM
# Without a start interval, Docker Engine 25 to 29.7 and Kiri wait the default 5 s for the first
# probe although the start period is 2 s, so `docker compose up --wait` returns 3 s later than the
# server is ready. Engines older than 25 ignore the setting and probe at the 2 s interval.
HEALTHCHECK --interval=2s --timeout=2s --start-period=2s --start-interval=1s --retries=15 CMD ["gcs-mimic", "healthcheck"]
ENTRYPOINT ["gcs-mimic"]
# Like fake-gcs-server's `-data /data`, a bucket/object tree mounted at /data seeds every start.
# scratch defines no PATH, and the exec-form HEALTHCHECK resolves `gcs-mimic` through it.
# The catalog keeps SQLite's temporary storage in memory, so a read-only root needs no SQLite
# temporary directory wherever the data directory is mounted.
ENV PATH=/usr/local/bin GCS_MIMIC_LISTEN=0.0.0.0:4443 GCS_MIMIC_DATA_DIR=/var/lib/gcs-mimic GCS_MIMIC_DEFAULT_SEED_DIR=/data
CMD ["serve"]
