#!/usr/bin/env bash
# Clean, sequential rebuild using only local sources.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
root=$(cd ../.. && pwd)
lean_bin=${LEAN:-/opt/lean-4.12.0-linux/bin/lean}
lean_bin=$(command -v "$lean_bin")
export PATH="$(dirname "$lean_bin"):$PATH"
version=$("$lean_bin" --version)
echo "$version"
[[ $version == *"version 4.12.0,"* ]] || { echo "Lean 4.12.0 required" >&2; exit 1; }
base="$root/target/pool-independence"
mkdir -p "$base"
out=$(mktemp -d "$base/lean.XXXXXXXX")
export LEAN_PATH="$out" TMPDIR="$out" LEAN_NUM_THREADS=1
mkdir "$out/Xad"
flags=(-j1 -t0 -DwarningAsError=true)
check_module() {
    echo "Checking $1"
    "$lean_bin" "${flags[@]}" -o "$out/$1.olean" "$1.lean"
}
(
    cd ../serial-conservation
    for name in Arithmetic Public Sources Payments Ledger History Algebra Selector Rows Encoding \
        Polynomial Factors DigitRows Range Evidence Lanes Verification Audit Progress Observation
    do
        check_module "Xad/$name"
    done
)
for name in Core Calendar Public Necessity Equivalence Result Receipts Disclosure Policy Examples; do
    check_module "$name"
done
"$lean_bin" "${flags[@]}" --run Replay.lean
"$lean_bin" "${flags[@]}" --stdin <<'LEAN'
import Examples
#print axioms Independent.from_genesis
#print axioms Independent.calendar_cap
#print axioms Independent.format_iff
#print axioms Independent.supply
#print axioms Independent.recover_balances
#print axioms Independent.open_credits
#print axioms Independent.accepted_history
#print axioms Independent.distinguish_history
#print axioms Independent.migration_iff
#print axioms Independent.seal_report
#print axioms Independent.seal_without_migration
#print axioms Independent.reduced_history
#print axioms Independent.events_iff
#print axioms Independent.event_guarantees
#print axioms Independent.pruned_audit
#print axioms Independent.Examples.cap_can_fail
#print axioms Independent.Examples.no_stock_only_pricing
LEAN
python3 -B check.py
echo "Verification complete."
