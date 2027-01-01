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
export LIBRARY_PATH="$root/build/sysroot/usr/lib/x86_64-linux-gnu"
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
        cargo build --offline --locked --profile guest -p xad-checkpoint-guest --target "$guest" --bin "$guest_bin" "${guest_args[@]}"
)

if [[ ${1:-} == fetch ]]; then
    fetch
    exit 0
fi
export RUSTDOC="$zk/rust/bin/rustdoc_tool_binary"
release=(--offline --locked --release)
command=${1:-demo}
case "$command" in
    paid-prove) command=prove-demo ;;
    paid-shell|paid-demo|paid-test|paid-guest) command=${command#paid-} ;;
    resume) [[ ${2:-} == proof.* ]] && command=v2-resume ;;
esac

# The recorded blocks, receipts and their test programs live in the local archive.
case "$command" in
    demo|v2-demo|timings|v2-timings|test|v2-test|v2-prove-demo|v2-resume)
        if [[ ! -d tests/unit || ! -f examples/zerosync.rs ]]; then
            echo "Restore the local XAD tests and demos first. See README.md." >&2
            exit 1
        fi
        ;;
esac
if [[ ! -x "$zk/rust/bin/cargo" ]]; then
    echo "Run ./zerosync/run.sh fetch to install the local toolchain." >&2
    exit 1
fi

# Keep guest, verifier and fixtures on the same network.
guest_bin=paid_guest
guest_args=(--features paid-checkpoints)
if [[ $command == v2-* ]]; then
    guest_bin=sha_guest
    guest_args=()
    release+=(--no-default-features --features zerosync)
fi
export XAD_ZEROSYNC_GUEST="$CARGO_TARGET_DIR/$guest/guest/$guest_bin"

case "$command" in
    demo|v2-demo) exec cargo run "${release[@]}" --example zerosync ;;
    timings|v2-timings) exec cargo run "${release[@]}" --features zerosync-prover --example zerosync -- --timings ;;
    test)
        # Exercise the request threshold without running a CPU prover.
        release+=(--features zerosync-prover)
        cargo test "${release[@]}" --lib -- paid_ zerosync::tests ledger::checkpoints::tests \
            reward_split_covers node::templates:: relay::peer_observations \
            ledger::live::tests immature_reward_slots_round wallet::scan::tests:: \
            lid_wallet_checks_real_ticket_against_its_own_node
        exec cargo test "${release[@]}" --test paid_checkpoint
        ;;
    v2-test) exec cargo test "${release[@]}" --test zerosync ;;
    guest|v2-guest) build_guest ;;
    shell|v2-shell)
        build_guest
        exec cargo run "${release[@]}" --features zerosync-prover --bin xad -- shell
        ;;
    prove-demo|resume)
        build_guest
        if [[ $command == prove-demo ]]; then
            run=$(mktemp -d "$jobs/paid.XXXXXXXX")
            echo "Resume an interrupted second proof with ./zerosync/run.sh resume ${run##*/}"
            cargo run "${release[@]}" --features zerosync-prover --example paid_checkpoint -- "$run/genesis.packet"
        else
            [[ ${2:-} =~ ^paid\.[a-zA-Z0-9]{8}$ ]] || { echo "Expected a paid run name" >&2; exit 2; }
            run="$jobs/$2"
            [[ -s "$run/genesis.packet" && ! -e "$run/next.packet" ]] || { echo "Expected only the first receipt" >&2; exit 2; }
        fi
        exec cargo run "${release[@]}" --features zerosync-prover --example paid_checkpoint -- "$run/next.packet" "$run/genesis.packet" "$run/batch.blocks"
        ;;
    v2-prove-demo|v2-resume)
        build_guest
        if [[ $command == v2-prove-demo ]]; then
            run=$(mktemp -d "$jobs/proof.XXXXXXXX")
            echo "Resume an interrupted second proof with ./zerosync/run.sh v2-resume ${run##*/}"
            args=(--prove "$run/receipts")
        else
            [[ ${2:-} =~ ^proof\.[a-zA-Z0-9]{8}$ ]] || { echo "Expected a proof run name" >&2; exit 2; }
            args=(--resume "$jobs/$2/receipts")
        fi
        exec cargo run "${release[@]}" --features zerosync-prover --example zerosync -- "${args[@]}"
        ;;
    *) echo "usage: ./zerosync/run.sh [demo|timings|test|guest|shell|prove-demo|resume RUN|fetch] (prefix network commands with v2- for legacy receipts)" >&2; exit 2 ;;
esac
