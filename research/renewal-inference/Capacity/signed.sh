#!/usr/bin/env bash
# Add only test modules to a disposable local export of the v15 baseline.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../.." && pwd)
base=bcf3f419650356abd3a4d12f89a827f444ba303c
export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 CARGO_NET_OFFLINE=true
export CARGO_INCREMENTAL=0 RAYON_NUM_THREADS=1 OMP_NUM_THREADS=1
if [[ -x "$root/target/horizon-lab/toolchain/bin/cargo" ]]; then
    export PATH="$root/target/horizon-lab/toolchain/bin:$PATH"
fi
export CARGO_HOME="$root/target/zerosync-native-bootstrap/target/cargo-home"
export CARGO_TARGET_DIR="$root/target"
mkdir -p "$here/../.check"
work=$(mktemp -d "$here/../.check/signed.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export TMPDIR="$work"
cd "$root"
git archive --format=tar --output="$work/code.tar" "$base" \
    Cargo.toml Cargo.lock build.rs src examples tests zerosync
tar -xf "$work/code.tar" -C "$work"
if [[ -d "$root/build/sysroot" ]]; then ln -s "$root/build" "$work/build"; fi
cd "$work"
sed -i 's/^name = "xad"$/name = "xad-renewal-capacity-probe"/' Cargo.toml Cargo.lock
cp "$here/probe.rs" src/transaction/
cp "$here/probe_boundary.rs" src/ledger/
printf '\ninclude!("probe.rs");\n' >> src/transaction/renewal.rs
printf '\ninclude!("probe_boundary.rs");\n' >> src/ledger/boundary.rs
echo "Pinned XAD $base"
rustc --version
if ! cargo test --release --jobs 1 --offline --locked --lib \
    transaction::renewal::capacity_probe:: -- --test-threads=1 --show-output > "$work/results.txt"
then
    cat "$work/results.txt"
    exit 1
fi
cat "$work/results.txt"
grep -E '^(HORIZON|SIBLINGS) ' "$work/results.txt" > "$work/rows.txt"
diff -u "$here/signed.txt" "$work/rows.txt"
echo "The signed rows match the recorded numerical fixture."
