#!/bin/bash
# Overlay private test modules on a disposable copy. No network or node startup.
set -euo pipefail
cd "$(dirname "$0")/../.."
base=$PWD
lab="$base/target/horizon-lab"
src="$base/research/2026-12-23/xad"
export TMPDIR="$lab" CARGO_HOME="$base/target/cargo-home" CARGO_TARGET_DIR="$lab/objects"
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 RAYON_NUM_THREADS=1 OMP_NUM_THREADS=1
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_INCREMENTAL=0
export PATH="$lab/toolchain/bin:$PATH"
mkdir -p "$lab"
bash research/horizon/toolchain.sh
tree=$(mktemp -d "$lab/session.XXXXXXXX")
cp -R "$src"/{Cargo.toml,Cargo.lock,build.rs,src,examples} "$tree/"
mkdir "$tree/build"
ln -s "$base/build/sysroot" "$tree/build/sysroot"
archive="$tree/src/transaction/fail_stop/funding/compact/trials/exact/conservation/archive"
replay="$archive/cohort/period/batch/private/replay"
mkdir -p "$replay"
cp research/horizon/*.rs "$replay/"
printf '\nmod horizon;\n' >> "$replay.rs"
cd "$tree"
exec taskset -c "${HORIZON_CPUS:-0,1}" cargo test --release --lib --locked --offline --features experimental-fail-stop "$@"
