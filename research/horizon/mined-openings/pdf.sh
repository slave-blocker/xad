#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
source_dir=$PWD
out="$source_dir/../../../build/mined-openings"
mkdir -p "$out"
cd "$out"
export TEXMFVAR="$PWD/texmf-var" TEXMFCONFIG="$PWD/texmf-config" TMPDIR="$PWD"
file=XAD-Mined-Ferry-Opening
for pass in 1 2; do
    pdflatex -no-shell-escape -halt-on-error -interaction=nonstopmode "$source_dir/$file.tex" > pdf-run.log || {
        tail -40 pdf-run.log
        exit 1
    }
done
grep -E 'Warning|Overfull|Underfull|^!|Output written' pdf-run.log || true
pdfinfo "$file.pdf" | head -22
pdftotext -layout "$file.pdf" extract.txt
cp "$file.pdf" "$source_dir/$file.pdf"
