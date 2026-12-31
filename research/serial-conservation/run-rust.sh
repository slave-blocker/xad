#!/usr/bin/env bash
# Run only in a local XAD repository. Leave the working source tree untouched.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(cd -- "${XAD_ROOT:-$here/../..}" && pwd)
revision=a6530d700da4b17c04e65a4dbb151ce778fa8b70
cd "$root"
export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1
if [ ! -f "$root/src/ledger/pools.rs" ]; then
    echo "Set XAD_ROOT to the local XAD repository." >&2
    exit 1
fi
if ! git cat-file -e "$revision^{commit}" 2>/dev/null; then
    echo "The local repository must contain XAD commit $revision." >&2
    exit 1
fi
work=$root/target/serial-conservation
mkdir -p "$work/tmp"
export TMPDIR="$work/tmp" CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
export CARGO_TARGET_DIR="$root/target" CARGO_NET_OFFLINE=true RAYON_NUM_THREADS=1
trial=$(mktemp -d "$work/rust.XXXXXXXX")
git archive "$revision" Cargo.toml Cargo.lock build.rs src examples tests zerosync |
    tar -xf - -C "$trial"
if [ -d "$root/build/sysroot" ]; then
    ln -s "$root/build" "$trial/build"
fi
cd "$trial"
# Separate crate name and binary in the shared offline dependency cache.
sed -i 's/^name = "xad"$/name = "xad-serial-trial"/' Cargo.toml Cargo.lock
cp "$here/serial_trial.rs" src/ledger/trail/
printf '\ninclude!("serial_trial.rs");\n' >>src/ledger/trail/tests.rs
echo "Pinned XAD $revision"
rustc --version
cargo test --release --jobs 1 --offline --locked --lib "$@" serial_trial:: \
    -- --test-threads=1 --nocapture
