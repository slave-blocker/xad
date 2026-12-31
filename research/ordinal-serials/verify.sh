#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
export LEAN_NUM_THREADS=1 OMP_NUM_THREADS=1
compiler=${LEAN:-lean}
if ! command -v "$compiler" >/dev/null && [ -z "${LEAN:-}" ]; then
    compiler=/opt/lean-4.12.0-linux/bin/lean
fi
export PATH="$(dirname "$(command -v "$compiler")"):$PATH"
version=$("$compiler" --version)
[[ $version == *"version 4.12.0,"* ]] || { echo "Requires Lean 4.12.0" >&2; exit 1; }
echo "$version"
mkdir -p .check
work=$(mktemp -d "$PWD/.check/check.XXXXXXXX")
export LEAN_PATH="$work" TMPDIR="$work"
mkdir "$work/Xad"
base=e5a540d1d4c307d283b739b1473c3b0bbe02555a
echo "Reference model $base"
compile() {
    "$compiler" -j1 -t0 -DwarningAsError=true -o "$work/$1.olean" "$1.lean"
}
for module in Arithmetic Public Sources Payments Ledger History Algebra Selector Rows Encoding Polynomial Factors DigitRows Range Evidence Lanes Verification; do
    git show "$base:research/serial-conservation/Xad/$module.lean" > "$work/Xad/$module.lean"
    (cd "$work" && compile "Xad/$module")
done
echo "Reference modules checked"
for module in Ordinals Compact Endpoint Ledger Privacy; do
    echo "Checking $module"
    compile "$module"
done
"$compiler" -j1 -t0 -DwarningAsError=true --run Replay.lean
python3 -B tests.py
python3 -B layout.py
