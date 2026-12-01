#!/bin/sh
# Build Imperatorium from this checkout: this machine's binary and the two
# static Linux builds a remote Linux machine runs.
#
# `cargo build --release`, then the x86_64 and aarch64 musl builds that
# `imperatorium remote add` pushes to a Linux host (linked by the rust-lld
# that ships with Rust: no C cross toolchain needed). The binary in
# target/release finds them in target/<triple>/release, and
# `imperatorium install` copies them beside the installed binary, so a
# remote Linux machine can be added at any time.
#
# Arguments go on to the first `cargo build` (for example --workspace).
# rust/release/build.ps1 is the one that packages a release.
#
#   sh rust/build.sh && rust/target/release/imperatorium install
set -eu
cd "$(dirname "$0")"
hosts="x86_64-unknown-linux-musl aarch64-unknown-linux-musl"
cargo build --release "$@"
if command -v rustup >/dev/null 2>&1; then
    # shellcheck disable=SC2086
    rustup target add $hosts
fi
for t in $hosts; do
    cargo build --release -p imperatorium --no-default-features --target "$t"
done
