#!/usr/bin/env bash
# Build the research module against the pinned local tree. No working-tree edits.
set -euo pipefail
cd "$(dirname "$0")"
here=$PWD
root=$(cd ../../.. && pwd)
rev=06769b62127e3103b0c22531adfbf21caa38c485
export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 CARGO_NET_OFFLINE=true
export RAYON_NUM_THREADS=1 OMP_NUM_THREADS=1 CARGO_INCREMENTAL=0
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_TERM_COLOR=never
if [[ -x "$root/target/horizon-lab/toolchain/bin/cargo" ]]; then
    export PATH="$root/target/horizon-lab/toolchain/bin:$PATH"
fi
mkdir -p ../.check
work=$(mktemp -d "$here/../.check/proof.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export TMPDIR="$work" CARGO_HOME="$work/cargo" CARGO_TARGET_DIR="$work/out"
mkdir -p "$CARGO_HOME/registry" "$work/xad"
cache="$root/target/zerosync-native-bootstrap/target/cargo-home/registry"
if [[ ! -d "$cache/cache" || ! -d "$cache/index" ]]; then
    echo "Missing the repository's offline Cargo registry at $cache" >&2
    exit 1
fi
cp -R "$cache/cache" "$cache/index" "$CARGO_HOME/registry/"
git -C "$root" archive "$rev" Cargo.toml Cargo.lock build.rs src examples tests/paid |
    tar -xf - -C "$work/xad"
cd "$work/xad"
ln -s "$root/build" build
# Open two helpers to sibling tests in this disposable copy only.
sed -i 's/pub(super) fn pay_prover(/pub(crate) fn pay_prover(/' src/block/miner.rs
sed -i 's/    fn with_reward(/    pub(super) fn with_reward(/' src/transaction/tests.rs
echo "Pinned XAD $rev"
rustc --version
cp -R "$here/master" src/transaction/
printf '\n#[cfg(all(test, feature = "paid-checkpoints"))]\nmod master;\n' >> src/transaction.rs
cargo test --release --jobs 1 --offline --locked --lib transaction::master:: \
    -- --test-threads=1 --nocapture 2>&1 | tee "$work/cargo.log"
grep -qE 'test result: ok\. [1-9][0-9]* passed; 0 failed' "$work/cargo.log"
