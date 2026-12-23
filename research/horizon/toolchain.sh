#!/bin/bash
# Called from the project root. Only extract local compiler files when needed.
set -euo pipefail
toolchain="$PWD/target/horizon-lab/toolchain"
if [[ ! -x "$toolchain/bin/rustc" ]]; then
    mkdir -p "$toolchain"
    tar -xzf research/2026-12-23/xad-full.tar.gz --no-same-owner --strip-components=3 -C "$toolchain" \
        xad/build/toolchain/lib xad/build/toolchain/bin/{cargo,rustc,rustfmt}
fi
"$toolchain/bin/rustc" -V
