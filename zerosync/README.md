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
| `zerosync` | Show the checkpoint, SHA-256d work, current and next difficulty, and native work separately. |
| `zerosync prove` | Freeze the selected node's public tips, search for a SHA-256d nonce, prove locally and recheck the result. |
| `sync ID` or `sync ID STRAND` | Run normal synchronization, then ask for the linked peer's receipt even if the chain did not change. |
| `zerosync sync` | Select the linked peer offering the most verified checkpoint work above the local score, then run ordinary native sync. |
| `zerosync fetch ID` | Request the receipt alone. Skip stale offers and report a newer view that fails verification. |
| `zerosync export NAME` | Create `.xad-expiry/zerosync/NAME.packet` using a fresh name. |
| `zerosync import NAME` | Verify that packet against the selected node. |
| `save NAME` and `restore NAME NEW_ID` | Store an optional `.zerosync` file beside the ordinary snapshot. Recheck it after native restore. |

A peer can never initiate proof generation. The console waits for its
explicit prove command to finish. A caller using the Rust API can take
ownership of `Node::zerosync_request()`, release the node, call
`ProvingRequest::prove` locally and pass the result to
`Node::import_zerosync` after the chain has moved. The request contains
only heights, tip IDs, period anchors, a timestamp and the prior receipt if present.
The incoming result must still match the receiver's history.

## What crosses a cut

A node keeps one verified packet. The 788-byte public journal carries
the same fields before and after each cut. The succinct proof accompanies
the journal. No per-cut list is needed.

| Field | Bytes |
|---|---:|
| Format, guest image and network fingerprint | 72 |
| Checkpoint count | 8 |
| Cumulative SHA-256d work, big endian | 40 |
| Start time of the current difficulty interval | 8 |
| Latest SHA-256d header | 84 |
| Eight logical heights, tip hashes and period anchors | 576 |

Each strand starts with its genesis ID as anchor. At a 345,600-master
boundary, the anchor becomes that strand's sealed boundary ID. It stays
fixed until the next boundary. The guest checks anchor continuity and
requires the tip to equal the seal exactly at a boundary. The host checks
the final seals against its ledger. Logical heights keep advancing when
native labels rotate. Checkpoint each strand before its labels complete
an entire rotation, since a repeated label alone cannot identify a lap.

A running node can extend its checked receipt after the old masters are
discarded. A reorganization displacing a live checkpoint tip or a safety
halt clears it. A new receiver or snapshot restore requires a receipt whose
final view is still locally verifiable. Extend an old receipt before saving
if its final tips have already expired.

## Work and peer selection

The [guest](guest/src/bin/sha_guest.rs) and [host](../src/zerosync/prover.rs)
share the [checkpoint rules](../src/zerosync/protocol.rs). The guest starts
at the ordered genesis fingerprint or verifies the previous journal under
the same image. Each header commits to the previous digest, the eight-strand
view, a nondecreasing 64-bit time in seconds, difficulty and nonce. At least
one strand advances. Unchanged positions keep their IDs.

The initial difficulty is 20 bits. A little-endian SHA-256d digest must
be below `2^(256-d)` and earns exactly `2^d` units of work. Every 16
checkpoints the guest compares the 15 intervals to a five-minute target.
Below 2,250 seconds total, difficulty rises one bit. Above 9,000 seconds,
it falls one bit. Otherwise it holds. The range is 1 through 255. The
320-bit sum accommodates a 64-bit checkpoint count even at maximum
difficulty. Proving is manual. The target does not schedule a background job.

Nodes prefer more verified work, breaking ties by smaller checkpoint ID.
A linked peer can supply a sync candidate. A node accepts and forwards
a packet only after checking the final positions, anchors, timestamps and
side dependencies against native history. Receipt work never changes
RandomX fork choice.

The proof checks the SHA-256d sequence. It does not replay earlier XAD
ancestry, timestamps, tickets, signatures or transactions. A valid final
view alone cannot establish that every earlier view was native-valid.
Independent native boundary pins remain necessary after a cut.

The [verifier](../src/zerosync.rs) pins the guest and genesis fingerprint.
Version two uses a 16-byte `XADpkt02` envelope containing the payload
length and zero direct records, followed by the journal and one canonical
succinct receipt. The payload limit is 1 MiB. Version one packets are
incompatible.

Guest image ID for the checked-in packets

```text
bfb835a32558307f3a1f5ac341cccee124b9a1cc10b739955beff5a9c8702360
```

Changing the guest or its build can change this ID. Proof production
checks the compiled image before starting. An intentional image change
requires reviewing the new statement, updating the pin and regenerating
both test receipts.

## Check the sample headers with sha256sum

Run this in Bash from the repository root with GNU `dd` and `xxd` installed.
The 84-byte header starts at byte offset 144 in each version two packet.
The second SHA-256 pass takes the first digest as 32 raw bytes.

```bash
xad_checkpoint_id() {
    local digest
    digest=$(dd if="$1" bs=1 skip=144 count=84 status=none | sha256sum)
    digest=$(xxd -r -p <<< "${digest%% *}" | sha256sum)
    printf '%s\n' "${digest%% *}"
}
first=$(xad_checkpoint_id tests/zerosync/first.packet)
second=$(xad_checkpoint_id tests/zerosync/second.packet)
printf '%s\n' "$first" "$second"
parent=$(xxd -p -c 32 -s 148 -l 32 tests/zerosync/second.packet)
test "$parent" = "$first" && echo "Checkpoint link matches"
```

The two IDs appear in the same byte order as the XAD console.

```text
4adcdd86e2217f8a61c1272231e23d1de5a7522eadc539915b173cbc770d0000
bcc138e935ebdc1262cbe506343887c6dfa4d35451b03fd3734a71be31040000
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
| 8 | 1 | 2.279 s | 147.107 s | 280,156 | 32.97 ms |
| 15 | 2 | 1.000 s | 203.527 s | 280,162 | 31.49 ms |

The second proof consumes the first. Its encoded size can vary slightly.
Each timing excludes native master replay and compilation. At XAD's target
of one master per 120 seconds per strand, the combined average interval is
15 seconds. On this machine the prover can checkpoint a view covering
many new masters, but cannot produce a fresh receipt for every master.

## Short cutoff check

A separate local test build used one master per month on strand 0, with
signed development masters, simulated ticket work and real SHA-256d nonce
search. The test applied the shared transition directly. The two succinct
receipts above were generated separately under the regular parameters.

| Height | Oldest retained master | Checkpoints | Difficulty bits | Total SHA-256d work |
|---:|---:|---:|---:|---:|
| 1 | 1 | 1 | 20 | 1,048,576 |
| 32 | 17 | 2 | 20 | 2,097,152 |
| 46 | 17 | 16 | 20 | 16,777,216 |
| 48 | 33 | 17 | 21 | 18,874,368 |
| 49 | 33 | 18 | 21 | 20,971,520 |

The first 16 checkpoints spanned 1,800 seconds. That triggered the
increase at checkpoint 17. The cutoff itself has no effect on difficulty.
The regular unit test in [tests.rs](../src/zerosync/tests.rs) covers 180
synthetic months with a reduced test target, including two label wraps.
