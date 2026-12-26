# XAD ZeroSync on CPU

An XAD node can offer a recursively verified SHA-256d checkpoint over all
eight strand tips. A linked node checks the receipt and compares its final
view with its own validated history. This works in XAD's isolated development
network. There are no public listeners.

**RandomX remains mandatory.** The receipt proves checkpoint work and links.
It cannot install a snapshot, validate a RandomX ticket, skip transaction
replay, replace missing bodies or add to the fork-choice score.

## Run it

From the repository root, with the local toolchain and RandomX available, run

```sh
./zerosync/run.sh demo
```

The demo replays 15 real development masters. Node 1 checks the saved
receipt at master 8 and its recursive extension at master 15. Node 2 first
refuses the proof at genesis. It then synchronizes the masters, validates
the received bytes itself, and rejects an altered checkpoint count. The
final strand heights are `[1, 1, 1, 4, 3, 1, 2, 2]` with native work 15.

| Command | What it does |
|---|---|
| `./zerosync/run.sh test` | Run the receipt and network integration tests with the default verifier. |
| `./zerosync/run.sh shell` | Build the pinned guest and open the local XAD console with CPU proving enabled. |
| `./zerosync/run.sh prove-demo` | Produce and verify two fresh receipts in a new directory under `target/zerosync/`. |
| `./zerosync/run.sh resume RUN` | Check the first saved receipt and finish the second after an interruption. Use the run name printed by `prove-demo`. |
| `./zerosync/run.sh guest` | Rebuild the RISC-V guest from the separate locked workspace. |

The default Cargo feature `zerosync` includes the verifier. A standard
build with cached dependencies can also run `cargo run --offline --locked
--release --example zerosync`. The `zerosync-prover` feature adds an
explicit local prover client. Build with `--no-default-features` to omit
both. Use `CARGO_BUILD_JOBS=2` and `RUST_TEST_THREADS=2` for manual builds
and tests.

For a fresh Linux x86-64 setup, install the normal XAD build dependencies
including RandomX, plus `curl`, `tar`, `sha256sum` and `unzip`. The optional
`./zerosync/run.sh fetch` command downloads the checksum-pinned RISC Zero
toolchain, CPU `r0vm` and `protoc`, and populates the two Cargo lockfiles'
dependency caches. Other commands run offline. The script reuses the
project's `target/recursive-chainwork/` tool and build cache. Keep that
storage mounted if it lives on the external SSD.

## Use it in the console

Start from an existing synchronized node, restore a snapshot or import
valid development blocks. An empty node has nothing to prove.

| Console command | Action |
|---|---|
| `zerosync` | Display the verified checkpoint, its ID, all eight positions and native work separately. |
| `zerosync prove` | Freeze the selected node's public tips, search for a SHA-256d nonce, prove locally and recheck the result. |
| `sync ID` or `sync ID STRAND` | Run normal synchronization, then ask for the linked peer's receipt even if the chain did not change. |
| `zerosync fetch ID` | Request the receipt alone. Skip stale offers and report a newer view that fails verification. |
| `zerosync export NAME` | Create `.xad-expiry/zerosync/NAME.packet` using a fresh name. |
| `zerosync import NAME` | Verify that packet against the selected node. |
| `save NAME` and `restore NAME NEW_ID` | Store an optional `.zerosync` file beside the ordinary snapshot. Recheck it after native restore. |

A peer can never initiate proof generation. The console waits for its
explicit prove command to finish. A caller using the Rust API can take
ownership of `Node::zerosync_request()`, release the node, call
`ProvingRequest::prove` locally and pass the result to
`Node::import_zerosync` after the chain has moved. The request contains
only heights, tip IDs, a timestamp and the prior receipt if present.
The incoming result must still match the receiver's history.

## Receipt lifetime

A node keeps one verified packet. **Current** means all eight positions
and IDs match the tips. **Retained prefix** means the final view still
exists in local history, including every required side dependency. A
newer receipt must advance at least one position without moving another
backwards. Checkpoint counts are never compared as work.

A conflicting reorganization, history cut or coordinate wrap invalidates
a packet when its final view no longer qualifies. A safety halt clears it.
The next proof can start a fresh sequence. Missing or invalid optional
evidence cannot prevent native sync or restore. Ordinary `.chain` and
`.pins` files are unchanged.

## What the proof checks

The [guest](guest/src/bin/sha_guest.rs) and [host](../src/zerosync/prover.rs)
share the [checkpoint rules](../src/zerosync/protocol.rs). The guest starts
at the ordered genesis fingerprint or verifies the previous journal under
the same image. It checks each new 80-byte header, including the previous
checkpoint digest, eight-tip fingerprint, nondecreasing checkpoint time
and fixed development target `0x1e0fffff`. Each view advances one or more
positions and preserves the ID of every unchanged strand. The host appends
one checkpoint per request, which can cover many native masters.

The [verifier](../src/zerosync.rs) pins both the guest and the genesis
fingerprint. A packet has a 16-byte `XADpkt01` envelope, a 480-byte journal
and one bounded canonical succinct receipt. The envelope contains the
little-endian payload length and a zero direct-record count. Version one
accepts only sealed views. The receipt limit is 1 MiB plus the envelope.

The journal exposes the final view. Earlier views are linked inside the
guest, which does not evaluate native XAD ancestry, signatures, RandomX or
balances. The receiver checks the final positions and their dependencies
with its own confirmation index. It keeps all existing native validation
requirements, including independent boundary pins after a history cut.

Guest image ID for the checked-in packets

```text
d78ef523b5fba00f9a840c4b940d901c7225520b5ee7ff07bf53aba9e329c470
```

Changing the guest or its build can change this ID. Proof production
checks the compiled image before starting. An intentional image change
requires reviewing the new statement, updating the pin and regenerating
both test receipts.

## Check the sample headers with sha256sum

Run this in Bash from the repository root with GNU `dd` and `xxd` installed.
The 80-byte header starts at byte offset 96 in each version one packet.
The second SHA-256 pass takes the first digest as 32 raw bytes.

```bash
xad_checkpoint_id() {
    local digest
    digest=$(dd if="$1" bs=1 skip=96 count=80 status=none | sha256sum)
    digest=$(xxd -r -p <<< "${digest%% *}" | sha256sum)
    printf '%s\n' "${digest%% *}"
}
first=$(xad_checkpoint_id tests/zerosync/first.packet)
second=$(xad_checkpoint_id tests/zerosync/second.packet)
printf '%s\n' "$first" "$second"
parent=$(xxd -p -c 32 -s 100 -l 32 tests/zerosync/second.packet)
test "$parent" = "$first" && echo "Checkpoint link matches"
```

The two IDs appear in the same byte order as the XAD console.

```text
1f5a9158f8ee119d86b74f6b41e6366619931ab461b7cc12c2855d7492090000
366dee5ba2dc98792350163f368524113cb427105cc165ee310231701a0e0000
Checkpoint link matches
```

This checks the header IDs and the second header's parent field. Run
`./zerosync/run.sh demo` to verify the receipts and the native XAD history.

## Measured example

These are individual local runs on two CPU cores with the release build.
The verification column times a fresh process importing the saved packets
into a node that already validated the corresponding masters.

| Native masters | Sealed checkpoints | Nonce search | CPU proving | Packet bytes | Verification |
|---:|---:|---:|---:|---:|---:|
| 8 | 1 | 0.481 s | 110.779 s | 279,544 | 34.46 ms |
| 15 | 2 | 1.075 s | 233.577 s | 279,542 | 33.61 ms |

The second proof consumes the first. Its encoded size can vary slightly.
Each timing excludes native master replay and compilation. At XAD's target
of one master per 120 seconds per strand, the combined average interval is
15 seconds. On this machine the prover can checkpoint a view covering
many new masters, but cannot produce a fresh receipt for every master.
The checkpoint clock uses 32-bit seconds. A native timestamp outside this
range prevents a version one proof without affecting native block admission.
