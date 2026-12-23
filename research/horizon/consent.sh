#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
lab="$PWD/target/horizon-lab"
mkdir -p "$lab"
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 TMPDIR="$lab"
bash research/horizon/toolchain.sh
taskset -c 0,1 "$lab/toolchain/bin/rustc" --edition=2024 -C codegen-units=1 --test research/horizon/consent.rs -o "$lab/consent"
exec taskset -c 0,1 "$lab/consent"
