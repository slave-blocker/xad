#!/usr/bin/env bash
# Single-worker checks of the local node, independent of the pinned wire probe.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root"
if (($#)); then
    echo "Usage: ./node.sh" >&2
    exit 1
fi
export GIT_OPTIONAL_LOCKS=0 CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
export CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 RAYON_NUM_THREADS=1 OMP_NUM_THREADS=1
if [[ -x "$root/target/horizon-lab/toolchain/bin/cargo" ]]; then
    export PATH="$root/target/horizon-lab/toolchain/bin:$PATH"
fi
export CARGO_HOME="$root/target/zerosync-native-bootstrap/target/cargo-home"
export CARGO_TARGET_DIR="$root/target"
mkdir -p "$here/.check"
work=$(mktemp -d "$here/.check/node.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export TMPDIR="$work"
rustc --version
cargo test --release --jobs 1 --offline --locked --lib --bin xad -- \
    --test-threads=1 --nocapture renewal private_reservations ledger::trail::support::tests \
    ordinary_wire_is_canonical_and_signed_without_padding \
    month_eight_same_ring_and_fee_allow_different_signed_splits \
    one_and_one_million_xad_have_the_same_size_and_master_accounting \
    all_plain_sizes_survive_longer_rings_and_a_scale_reduction \
    outputs_reject_retired_tags_and_preserve_private_amounts v15_verifies_in_a_fresh_process \
    ticket_binds_native_and_merged_work reduced_private_receipt_requires_both_remainder_and_credit_proofs \
    boundary_encoding_stores_only
