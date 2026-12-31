#!/usr/bin/env bash
# Build the report with pdfLaTeX. The output folder is independent of the source.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
cd "$here"
root=$(cd -- "${XAD_ROOT:-$here/../..}" && pwd)
if [ -f "$root/Cargo.toml" ] && [ -f "$root/src/ledger/pools.rs" ]; then
    base=${XAD_BUILD:-$root/target/serial-conservation}
else
    base=${XAD_BUILD:-$here/.build}
fi
mkdir -p "$base"/{pdf,tmp,tex-var,tex-config,tex-home}
base=$(cd "$base" && pwd)
export TMPDIR="$base/tmp" TEXMFVAR="$base/tex-var" TEXMFCONFIG="$base/tex-config"
export TEXMFHOME="$base/tex-home" SOURCE_DATE_EPOCH=1798710011 FORCE_SOURCE_DATE=1 TZ=UTC
name=XAD-Serial-Conservation
for pass in 1 2 3; do
    pdflatex -no-shell-escape -halt-on-error -file-line-error -interaction=nonstopmode \
        -output-directory="$base/pdf" "$name.tex" > "$base/pdf/pass-$pass.txt" || {
            tail -n 40 "$base/pdf/pass-$pass.txt"
            exit 1
        }
done
if grep -E 'Overfull|LaTeX Warning|Package .* Warning|Missing character|undefined references' "$base/pdf/$name.log"; then
    echo "Inspect the pdfLaTeX log before using this PDF." >&2
    exit 1
fi
printf 'Report built in %s\n' "$base/pdf/$name.pdf"
