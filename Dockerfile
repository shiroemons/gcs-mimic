# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
# Each stage copies an input just before the first step that reads it, least frequently changed
# first. A server edit reuses the toolchain, the downloaded crates and the compiled dependencies,
# and the server and its notices build in separate stages, so neither invalidates the other.
FROM rust:1.100.1-slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578 AS deps
WORKDIR /build
RUN --mount=type=bind,source=scripts/install-musl-tools.sh,target=/app/scripts/install-musl-tools.sh \
    /app/scripts/install-musl-tools.sh
COPY rust-toolchain.toml ./
ARG TARGETARCH
# Later steps source this file for the target and its musl C compiler and linker.
RUN case "$TARGETARCH" in \
        amd64) target=x86_64-unknown-linux-musl ;; \
        arm64) target=aarch64-unknown-linux-musl ;; \
        *) echo "unsupported TARGETARCH: $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && triple=$(echo "$target" | tr - _) \
    && printf 'target=%s\nexport CC_%s=musl-gcc CARGO_TARGET_%s_LINKER=musl-gcc\n' \
        "$target" "$triple" "$(echo "$triple" | tr a-z A-Z)" >/release-target.env \
    && rustup target add "$target"
COPY Cargo.toml Cargo.lock ./
# Carries the SQLite build flags that the read path depends on for its concurrency.
COPY .cargo/config.toml ./.cargo/config.toml
COPY xtask/Cargo.toml ./xtask/Cargo.toml
COPY src/grpc/codegen/Cargo.toml ./src/grpc/codegen/Cargo.toml
# The generated protobuf crate is a dependency of the server and changes only with the protos.
COPY src/grpc/generated ./src/grpc/generated
# Cargo loads the workspace only when every member has a crate root. Placeholders stand in for the
# first-party sources, so fetching and compiling the dependencies depends on the manifests alone.
RUN mkdir -p src/grpc/codegen/src xtask/src \
    && printf 'fn main() {}\n' | tee src/main.rs src/grpc/codegen/src/main.rs xtask/src/main.rs >/dev/null \
    && touch src/lib.rs \
    && cargo fetch --locked
# Cargo reads this as its job count. Two keeps `just check-containers`, which builds
# both architectures at once, within a small Docker host; CI raises it on its own runners.
# ENV carries it into the stages below, which an ARG would not reach.
ARG CARGO_BUILD_JOBS=2
ENV CARGO_BUILD_JOBS=$CARGO_BUILD_JOBS
# A static musl binary needs no C library, certificates or time zone data at run time, so the
# runtime starts from scratch. Fat LTO with opt-level "s" made the musl binary about 30% smaller
# and matched the default profile's throughput in a short local run, while "s" under the default
# thin LTO was slower; the release archives keep the default profile. Every build below reads the
# profile from here, so the dependencies compiled with the placeholders match the final build.
ENV CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_OPT_LEVEL=s
# Selecting the binary, as the server stage does, keeps the deny-level `unused_dependencies` lint
# from judging the placeholder: Cargo checks it only when a build selects the whole package.
# COPY keeps each file's modification time from the build context, which can be older than the
# placeholder build, so Cargo would take the placeholder's artifacts as up to date; cleaning the
# package leaves only the dependencies' artifacts. xtask and its few dependencies build in the
# notices stage.
RUN . /release-target.env \
    && cargo build --locked --offline --release --target "$target" --bin gcs-mimic \
    && cargo clean --locked --offline --release --target "$target" --package gcs-mimic

FROM deps AS server
COPY src ./src
# The built-in test signer embeds the published test key pair from its one repository copy.
COPY fixtures/signing/test-only-private.pem fixtures/signing/test-only-public.pem ./fixtures/signing/
COPY compatibility/upstream/json-schemas.json ./compatibility/upstream/json-schemas.json
RUN . /release-target.env \
    && cargo build --locked --offline --release --target "$target" --bin gcs-mimic \
    && cp "target/$target/release/gcs-mimic" /gcs-mimic \
    && install -d -o 10001 -g 10001 /runtime-data \
    && install -d -m 1777 /runtime-root/tmp

# The notices need the workspace manifests but not the server sources; the placeholders from the
# dependency stage keep Cargo's metadata loadable.
FROM deps AS notices
COPY xtask/src ./xtask/src
# xtask compiles this notice in.
COPY src/mime.NOTICE ./src/mime.NOTICE
COPY LICENSE-MIT LICENSE-APACHE ./
COPY distribution/notices ./distribution/notices
# The archive is committed because a musl.libc.org timeout otherwise fails the whole image build.
# `xtask release notices` below verifies its pinned SHA-256, as it does for the release archives.
COPY distribution/notices/musl-1.2.5/musl-1.2.5.tar.gz ./target/release-notices/
RUN . /release-target.env \
    && cp "/usr/share/doc/gcc-$(cc -dumpversion)-base/copyright" target/release-notices/GCC-COPYRIGHT \
    && cargo run --locked --offline --release --package xtask -- release notices "$target" /distribution-licenses

FROM scratch AS runtime
LABEL org.opencontainers.image.source="https://github.com/shiroemons/gcs-mimic"
LABEL org.opencontainers.image.licenses="MIT OR Apache-2.0"
WORKDIR /app
# Imports spool to the temporary directory; scratch has none. Copying its parent keeps the mode,
# which `COPY dir/ dest/` would drop, leaving a directory the unprivileged user cannot write.
COPY --link --from=server /runtime-root/ /
COPY --link --from=server --chown=10001:10001 /runtime-data/ /var/lib/gcs-mimic/
COPY --link --from=server /gcs-mimic /usr/local/bin/gcs-mimic
COPY --link --from=notices /distribution-licenses/ /usr/share/licenses/gcs-mimic/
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
