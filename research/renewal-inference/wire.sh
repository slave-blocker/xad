#!/usr/bin/env bash
# Offline signed-size check. Add a test only to a disposable Git export.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
base=e5a540d1d4c307d283b739b1473c3b0bbe02555a
export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 CARGO_NET_OFFLINE=true RAYON_NUM_THREADS=1
if [[ -x "$root/target/horizon-lab/toolchain/bin/cargo" ]]; then
    export PATH="$root/target/horizon-lab/toolchain/bin:$PATH"
fi
export CARGO_HOME="$root/target/zerosync-native-bootstrap/target/cargo-home" CARGO_TARGET_DIR="$root/target"
export CARGO_INCREMENTAL=0 OMP_NUM_THREADS=1
mkdir -p "$here/.check"
work=$(mktemp -d "$here/.check/wire.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export TMPDIR="$work"
cd "$root"
git archive "$base" Cargo.toml Cargo.lock build.rs src examples tests zerosync |
    tar -xf - -C "$work"
if [[ -d "$root/build/sysroot" ]]; then ln -s "$root/build" "$work/build"; fi
cd "$work"
sed -i 's/^name = "xad"$/name = "xad-renewal-size-probe"/' Cargo.toml Cargo.lock
cp "$here/wire_probe.rs" src/transaction/
printf '\ninclude!("wire_probe.rs");\n' >> src/transaction/tests.rs
echo "Pinned XAD $base"
rustc --version
echo "WIRE case signed funding range projection conversion auth remaining"
cargo test --release --jobs 1 --offline --locked --lib \
    transaction::tests::wire_probe::signed_sizes -- --exact --test-threads=1 --show-output
