#!/bin/bash
# Build the proposed rules in a private copy. Nothing under src is edited.
set -euo pipefail
cd "$(dirname "$0")/../../.."
base=$PWD
notes="$base/research/horizon/mined-openings"
lab="$base/build/mined-openings"
mkdir -p "$lab"
export TMPDIR="$lab" CARGO_TARGET_DIR="$base/target/horizon-dropout/objects"
export CARGO_HOME="${XAD_OPENING_CARGO_HOME:-$base/target/zerosync-native-bootstrap/target/cargo-home}"
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 RAYON_NUM_THREADS=1 OMP_NUM_THREADS=1
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_INCREMENTAL=0
if [[ -x "$base/target/horizon-lab/toolchain/bin/cargo" ]]; then
    export PATH="$base/target/horizon-lab/toolchain/bin:$PATH"
fi

workers=1
case "${1:-checks}" in
    checks) filters=(ledger:: mined_opening) ;;
    opening) filters=(mined_opening) ;;
    full) filters=(); workers=2 ;;
    *) echo "Use checks, opening or full" >&2; exit 2 ;;
esac
tree=$(mktemp -d "$lab/trial.XXXXXXXX")
cp -R Cargo.toml Cargo.lock build.rs src examples "$tree/"
mkdir "$tree/build"
ln -s "$base/build/sysroot" "$tree/build/sysroot"
ln -s "$base/tests" "$tree/tests"
cd "$tree"
patch -s --batch --fuzz=0 --forward -p1 < "$notes/consensus.patch"
cp "$notes/opening.rs" src/ledger/opening.rs
cp "$notes/amount_tests.rs" src/ledger/amount_tests.rs
cp "$notes/ticket.rs" src/opening_ticket.rs
cp "$notes/mined_choice.rs" src/transaction/mined_choice.rs
cp "$notes/mined_test.rs" src/transaction/renewal/mined_test.rs
exec taskset -c "${HORIZON_CPUS:-0,1}" cargo test --release --no-default-features \
    --lib --locked --offline -- --show-output --test-threads="$workers" "${filters[@]}"
