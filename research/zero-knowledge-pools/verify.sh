#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
compiler=${LEAN:-/opt/lean-4.12.0-linux/bin/lean}
compiler=$(command -v "$compiler")
export PATH="$(dirname "$compiler"):$PATH"
export GIT_OPTIONAL_LOCKS=0 LEAN_NUM_THREADS=1 OMP_NUM_THREADS=1
version=$(lean --version)
echo "$version"
[[ $version == *"version 4.12.0,"* ]] || exit 1
mkdir -p .check
work=$(mktemp -d "$PWD/.check/run.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export TMPDIR="$work" LEAN_PATH="$work"
python3 -B build.py
