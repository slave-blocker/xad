#!/usr/bin/env bash
# No network, package manager or shared build directory is required.
set -euo pipefail
cd "$(dirname "$0")"
export LEAN_NUM_THREADS=1 OMP_NUM_THREADS=1 GIT_OPTIONAL_LOCKS=0
export PYTHONDONTWRITEBYTECODE=1
# Bound each elaboration and the final kernel replay separately.
lean_flags=(-M 1536 -j1 -t0 -DwarningAsError=true)
compiler=${LEAN:-lean}
if [[ -z "${LEAN:-}" && -x /opt/lean-4.12.0-linux/bin/lean ]]; then
    compiler=/opt/lean-4.12.0-linux/bin/lean
fi
found=$(command -v "$compiler") || { echo "Set LEAN to Lean 4.12.0" >&2; exit 1; }
compiler="$(cd "$(dirname "$found")" && pwd)/$(basename "$found")"
export PATH="$(dirname "$compiler"):$PATH"
version=$("$compiler" --version)
[[ $version == *"version 4.12.0,"* ]] || { echo "Requires Lean 4.12.0" >&2; exit 1; }
echo "$version"
mkdir -p .check
work=$(mktemp -d "$PWD/.check/run.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export LEAN_PATH="$work" TMPDIR="$work"
mkdir "$work/Xad" "$work/Families" "$work/Availability" "$work/Exposure" "$work/Capacity"
python3 -B inventory.py
base=e5a540d1d4c307d283b739b1473c3b0bbe02555a
serial=4e0821810548f4f624eca4c72ed1f8dec85d3cfd
echo "XAD reference $base"
echo "Previous serial model $serial"
compile() {
    "$compiler" "${lean_flags[@]}" -o "$work/$1.olean" "$1.lean"
}
for module in Arithmetic Public Sources Payments Ledger History Algebra Selector Rows Encoding Polynomial Factors DigitRows Range Evidence Lanes Verification Classic; do
    git show "$base:research/serial-conservation/Xad/$module.lean" > "$work/Xad/$module.lean"
    (cd "$work" && compile "Xad/$module")
done
for module in Ordinals Compact Endpoint Ledger Privacy; do
    git show "$serial:research/ordinal-serials/$module.lean" > "$work/$module.lean"
    (cd "$work" && compile "$module")
done
echo "Reference modules checked"
modules=(
    Bounds Quotation Payments Counts FloorSum Prices Scanner Evidence Refinement
    History Dominance Progress Uniform Packing Greedy Column Offers FixedOffers
    Disclosure Cutoff Efficiency Tables Index Fast
    Families/Path Families/Calendar Families/Fill Families/Close Families/Initial
    Families/Renew Families/Linked Rings Separation Larger Limits Fixtures SoloOnly Serials Offsets Payable Single Stored Ceiling
    Availability/Initial Availability/Rows Availability/Masters Availability/Path
    Availability/Calendar Availability/Decision Availability/Failure Availability/Room
    Availability/Information Exposure/Amounts Exposure/Rows Exposure/Book Exposure/Gate
    Exposure/Sound Exposure/History Exposure/Reach Exposure/Limits Exposure/Extrema
    Exposure/Example Exposure/Selections Exposure/Choices Exposure/Hidden Reservation Recovery Recurring V15
    Capacity/Room Capacity/Selection Capacity/Draws Capacity/Cases Capacity/Branching
    Capacity/Trees Capacity/Pressure Capacity/Rollover Capacity/Million Capacity/Outlook Results
)
for module in "${modules[@]}"; do
    echo "Checking $module"
    compile "$module"
done
"$compiler" "${lean_flags[@]}" --run Replay.lean
"$compiler" "${lean_flags[@]}" --run Trials.lean > "$work/trials.txt"
python3 -B tests.py "$work/trials.txt"
"$compiler" "${lean_flags[@]}" --run Capacity/Trials.lean > "$work/capacity.txt"
python3 -B Capacity/check.py "$work/capacity.txt"
