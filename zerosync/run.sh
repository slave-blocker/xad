#!/usr/bin/env bash
# XAD's local CPU verifier and optional prover. Only "fetch" uses the internet.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
jobs="$root/target/zerosync"
tools="$root/target/recursive-chainwork"
zk="$tools/zk"
guest=riscv32im-risc0-zkvm-elf
export HOME="$jobs/home" TMPDIR="$jobs/tmp" XDG_CACHE_HOME="$jobs/cache"
export CARGO_HOME="$tools/cargo-home" CARGO_TARGET_DIR="$zk/out"
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 CARGO_INCREMENTAL=0
export RAYON_NUM_THREADS=2 OMP_NUM_THREADS=1 RUSTC_WORKER_THREADS=1 TOKIO_WORKER_THREADS=1
export RISC0_PROVER=ipc RISC0_EXECUTOR=ipc RISC0_HOME="$HOME/.risc0"
export RISC0_SERVER_PATH="$zk/bin/r0vm" PATH="$zk/rust/bin:$zk/bin:$PATH"
export XAD_ZEROSYNC_GUEST="$CARGO_TARGET_DIR/$guest/guest/sha_guest"
export LD_LIBRARY_PATH="$root/build/sysroot/usr/lib/x86_64-linux-gnu"
unset RISC0_DEV_MODE
mkdir -p "$HOME" "$TMPDIR" "$XDG_CACHE_HOME"

archive() {
    local file="$zk/$1" hash=$2 url=$3
    if [[ ! -s "$file" ]]; then
        curl --fail --location --silent --show-error --retry 2 -o "$file.part" "$url"
        echo "$hash  $file.part" | sha256sum --check
        mv "$file.part" "$file"
    else
        echo "$hash  $file" | sha256sum --check
    fi
}

fetch() {
    mkdir -p "$zk/rust" "$zk/bin" "$CARGO_HOME"
    if [[ ! -x "$zk/rust/bin/rustc" ]]; then
        archive rust.tgz 100b597d605b706bec94e1d32bfaaf5851df8d75173f986d4b56a3e90916be53 \
            https://github.com/risc0/rust/releases/download/r0.1.97.0/rust-toolchain-x86_64-unknown-linux-gnu.tar.gz
        tar -xzf "$zk/rust.tgz" -C "$zk/rust" --exclude='*/share/doc/*'
    fi
    if [[ ! -x "$RISC0_SERVER_PATH" ]]; then
        archive vm.tgz 76a7b1459ebbf5ec664f8ab4d7b8d69735eaa993ec0fa444156e581aec03dbfc \
            https://github.com/risc0/risc0/releases/download/v3.2.0/cargo-risczero-x86_64-unknown-linux-gnu.tgz
        tar -xzf "$zk/vm.tgz" -C "$zk/bin" r0vm
    fi
    if [[ ! -x "$zk/bin/protoc" ]]; then
        archive protoc-31.1-linux-x86_64.zip 96553041f1a91ea0efee963cb16f462f5985b4d65365f3907414c360044d8065 \
            https://github.com/protocolbuffers/protobuf/releases/download/v31.1/protoc-31.1-linux-x86_64.zip
        unzip -q -j "$zk/protoc-31.1-linux-x86_64.zip" bin/protoc -d "$zk/bin"
        chmod +x "$zk/bin/protoc"
    fi
    hash -r
    cargo fetch --locked --target x86_64-unknown-linux-gnu
    cargo fetch --locked --manifest-path zerosync/Cargo.toml --target "$guest" --target x86_64-unknown-linux-gnu
}

build_guest() (
    cd zerosync
    local flags=(
        -C passes=lower-atomic -C link-arg=-Ttext=0x00200800
        -C link-arg=--fatal-warnings -C panic=abort
        --cfg 'getrandom_backend="custom"'
        "--remap-path-prefix=$root=/xad"
        "--remap-path-prefix=$CARGO_HOME=/registry"
        "--remap-path-prefix=$CARGO_TARGET_DIR=/build"
    )
    local encoded
    printf -v encoded '%s\x1f' "${flags[@]}"
    CARGO_ENCODED_RUSTFLAGS=${encoded%?} \
        cargo build --offline --locked --profile guest -p xad-checkpoint-guest --target "$guest" --bin "${guest_bin:-sha_guest}" "${guest_args[@]}"
)

if [[ ${1:-} == fetch ]]; then
    fetch
    exit 0
fi
if [[ ! -x "$zk/rust/bin/cargo" ]]; then
    echo "Run ./zerosync/run.sh fetch to install the local toolchain." >&2
    exit 1
fi
export RUSTDOC="$zk/rust/bin/rustdoc_tool_binary"
release=(--offline --locked --release)
case "${1:-demo}" in
    demo) exec cargo run "${release[@]}" --example zerosync ;;
    timings) exec cargo run "${release[@]}" --features zerosync-prover --example zerosync -- --timings ;;
    test) exec cargo test "${release[@]}" --test zerosync ;;
    guest) build_guest ;;
    paid-guest) guest_bin=paid_guest; guest_args=(--features paid-checkpoints); build_guest ;;
    paid-shell|paid-demo|paid-test|paid-prove)
        guest_bin=paid_guest
        guest_args=(--features paid-checkpoints)
        export XAD_ZEROSYNC_GUEST="$CARGO_TARGET_DIR/$guest/guest/paid_guest"
        case "$1" in
            paid-test)
                cargo test "${release[@]}" --features paid-checkpoints --lib -- paid_ zerosync::tests reward_split_covers node::templates:: relay::peer_observations \
                    ledger::live::tests immature_reward_slots_round wallet::scan::tests:: \
                    lid_wallet_checks_real_ticket_against_its_own_node
                exec cargo test "${release[@]}" --features paid-checkpoints --test paid_checkpoint
                ;;
            paid-demo) exec cargo run "${release[@]}" --features paid-checkpoints --example paid_demo ;;
            paid-shell) build_guest; exec cargo run "${release[@]}" --features paid-checkpoints,zerosync-prover --bin xad -- shell ;;
            paid-prove)
                build_guest
                run=$(mktemp -d "$jobs/paid.XXXXXXXX")
                echo "Writing paid checkpoints to $run"
                cargo run "${release[@]}" --features paid-checkpoints,zerosync-prover --example paid_checkpoint -- "$run/genesis.packet"
                exec cargo run "${release[@]}" --features paid-checkpoints,zerosync-prover --example paid_checkpoint -- "$run/next.packet" "$run/genesis.packet" "$run/first.block"
                ;;
        esac
        ;;
    shell)
        build_guest
        exec cargo run "${release[@]}" --features zerosync-prover --bin xad -- shell
        ;;
    prove-demo|resume)
        build_guest
        if [[ $1 == prove-demo ]]; then
            run=$(mktemp -d "$jobs/proof.XXXXXXXX")
            echo "Resume an interrupted second proof with ./zerosync/run.sh resume ${run##*/}"
            args=(--prove "$run/receipts")
        else
            [[ ${2:-} =~ ^proof\.[a-zA-Z0-9]{8}$ ]] || { echo "Expected a proof run name" >&2; exit 2; }
            args=(--resume "$jobs/$2/receipts")
        fi
        exec cargo run "${release[@]}" --features zerosync-prover --example zerosync -- "${args[@]}"
        ;;
    *) echo "usage: ./zerosync/run.sh [demo|timings|test|guest|shell|prove-demo|resume RUN|paid-guest|paid-shell|paid-demo|paid-test|paid-prove|fetch]" >&2; exit 2 ;;
esac
