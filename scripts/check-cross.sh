#!/usr/bin/env bash
# Type-checks release targets that the host cannot test, so cfg and API
# portability errors surface in `just check` instead of at release time.
set -euo pipefail

cd "$(dirname "$0")/.."
host=$(rustc -vV | sed -n 's/^host: //p')
# The glibc target matches the CI Rust jobs. musl alone is not enough: std gives
# Linux glibc types such as `fs::Metadata` extra statx fields, so size lints like
# `large_enum_variant` fire only there.
targets=(x86_64-pc-windows-msvc x86_64-unknown-linux-gnu x86_64-unknown-linux-musl aarch64-apple-darwin)
stub="$PWD/scripts/cross-cc-stub.sh"
installed=$(rustup target list --installed)
for target in "${targets[@]}"; do
  if [[ $target == "$host" ]]; then
    continue
  fi
  if ! grep -qx "$target" <<<"$installed"; then
    rustup target add "$target"
  fi
  # Clippy never links. Native dependencies such as libmimalloc-sys can probe
  # both C and C++ compilers, so use the same empty objects for either language.
  env_target=${target//-/_}
  tools=("CC_$env_target=$stub" "CXX_$env_target=$stub" "AR_$env_target=$stub")
  env "${tools[@]}" \
    CARGO_TARGET_DIR=target/cross \
    cargo clippy --workspace --all-targets --locked --offline --target "$target" -- -D warnings
  # The production gate's Clippy lints for code behind this target's cfg; the host run of
  # `cargo xtask lint` already applied the target-independent text rules.
  env "${tools[@]}" \
    CARGO_TARGET_DIR=target/cross \
    cargo xtask lint --target "$target"
done
