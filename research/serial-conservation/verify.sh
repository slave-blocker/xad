#!/usr/bin/env bash
# Clean, sequential, offline build. Lean and its bundled standard library only.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
cd "$here"
# Prefer an explicit binary or the toolchain already on PATH.
lean_bin=${LEAN:-lean}
if [ -z "${LEAN:-}" ] && ! command -v lean >/dev/null &&
        [ -x /opt/lean-4.12.0-linux/bin/lean ]; then
    lean_bin=/opt/lean-4.12.0-linux/bin/lean
fi
if ! version=$("$lean_bin" --version) || [[ $version != *"version 4.12.0,"* ]]; then
    echo "Lean 4.12.0 is required. Set LEAN to its executable or add it to PATH." >&2
    exit 1
fi
echo "$version"
root=$(cd -- "${XAD_ROOT:-$here/../..}" && pwd)
if [ -f "$root/Cargo.toml" ] && [ -f "$root/src/ledger/pools.rs" ]; then
    base=${XAD_BUILD:-$root/target/serial-conservation}
else
    base=${XAD_BUILD:-$here/.build}
fi
mkdir -p "$base"
out=$(mktemp -d "$base/lean.XXXXXXXX")
export LEAN_PATH="$out" LEAN_NUM_THREADS=1 TMPDIR="$out"
mkdir -p "$out/Xad"
modules=(Arithmetic Public Sources Payments Ledger History Observation Funding
         Algebra Selector Rows Encoding Polynomial Factors DigitRows Classic
         Alphabets Range Evidence Lanes Verification Audit Progress Bootstrap Unbound)
python3 -B - "${modules[@]}" <<'PY'
from pathlib import Path
import re, sys
files = sorted(Path('Xad').glob('*.lean'))
if [p.stem for p in files] != sorted(sys.argv[1:]):
    raise SystemExit("module inventory mismatch")
banned = re.compile(r'\b(sorry|admit|axiom|unsafe|partial|native_decide|run_tac|implemented_by)\b')
theorems = lines = 0
for path in [Path('Xad.lean'), *files]:
    text = path.read_text(encoding="utf-8")
    if banned.search(text):
        raise SystemExit(f"unapproved token in {path}")
    theorems += len(re.findall(r"^theorem\s+", text, re.M))
    lines += len(text.splitlines())
print(f"{len(files)+1} proof files, {theorems} explicit theorems, {lines} source lines.")
PY
for module in "${modules[@]}"; do
    echo "Checking Xad.$module"
    "$lean_bin" -j1 -t0 -DwarningAsError=true -o "$out/Xad/$module.olean" "Xad/$module.lean"
done
"$lean_bin" -j1 -t0 -DwarningAsError=true -o "$out/Xad.olean" Xad.lean
"$lean_bin" -j1 -t0 -DwarningAsError=true --run Replay.lean
"$lean_bin" -j1 -t0 -DwarningAsError=true --stdin <<'LEAN'
import Xad
#print axioms Xad.conservation
#print axioms Xad.funding_gate_iff
#print axioms Xad.Scalar.serial_unique
#print axioms Xad.Classic.exact_interval
#print axioms Xad.one_atom_then_continue
#print axioms Xad.any_length
#print axioms Xad.Examples.reachable_separation
#print axioms Xad.Examples.unbound_counterexample
#print axioms Xad.Examples.instant_detection_impossible
LEAN
python3 -B search.py
echo "Verification complete."
