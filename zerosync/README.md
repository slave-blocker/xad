# XAD ZeroSync on CPU

**[Paid checkpoints](PAID.md) are the default.** After the unpaid genesis
receipt, each proof must cover at least 20 new masters across the eight
strands combined. Settlement pays one atom per newly covered master.
RandomX mining continues independently. On first use per strand, the
receipt travels in a [dedicated proof slave](PAID.md#proof-storage-and-recovery).
The default retention window is 4,320 masters on that strand, about six
days at target. Use `window zerosync all full` to keep proof slaves
throughout the retained history.

With the [local toolchain](#run-it) installed, use these commands
from the repository root. The demo, timings and test commands use the
[local test archive](../README.md#local-tests-and-research). The version 2
proof demo also needs its recorded input blocks.

| Command | Default network (version 3) |
|---|---|
| `./zerosync/run.sh demo` | Check two saved receipts and the separate miner and prover payments on two nodes. |
| `./zerosync/run.sh timings` | Measure tip capture, snapshot encoding, native restore, receipt import and eight-strand bootstrap. |
| `./zerosync/run.sh test` | Check settlements, wallet accounting, proof pruning, peer recovery, replay and reorgs. |
| `./zerosync/run.sh shell` | Open the CPU prover console. Use `zerosync prove WALLET` with an open wallet. |
| `./zerosync/run.sh prove-demo` | Generate a genesis receipt and a paid 20-master successor with disposable wallets. |
| `./zerosync/run.sh resume RUN` | Continue from the first saved receipt using the printed run name. |
| `./zerosync/run.sh guest` | Build the version 3 guest. |

The default Cargo feature `paid-checkpoints` includes the verifier.
Proof generation requires `zerosync-prover` and the matching guest.
The previous `paid-*` commands still work. Start a fresh chain when
switching from version 2. Genesis IDs, masters and receipts differ.
The combined minimum changes the pinned version 3 guest. Older receipts
and blocks containing them require a fresh development history.

On an empty version 3 node, connect peers and run `zerosync sync` for
[checkpoint bootstrap](PAID.md#fresh-node-bootstrap). This relies on
the strongest available settled SHA-256d history for discarded data.
Keep the retained slave bodies available on at least one linked node.

## Run it

For a fresh Linux x86-64 setup, install the normal XAD build dependencies
including RandomX, plus `curl`, `tar`, `sha256sum` and `unzip`. The optional
`./zerosync/run.sh fetch` command downloads the checksum-pinned RISC Zero
toolchain, CPU `r0vm` and `protoc`, and populates the two Cargo lockfiles'
dependency caches. Other commands run offline. The script reuses the
project's `target/recursive-chainwork/` tool and build cache. Keep that
storage mounted if it lives on the external SSD.

## Version 2 reference

The rest of this guide describes the earlier network and its 15-master
example. Use `--no-default-features --features zerosync` for that network.
The `v2-` commands select its matching guest, verifier and test data.

**A checkpoint answers two questions.** Which eight tips did the prover
commit to, and how much SHA-256d work does its checkpoint chain carry?
A receiver can verify one recursive receipt without downloading a list
of previous checkpoints. To recover the ledger itself, the node needs
native XAD data.

## Follow one checkpoint

| Stage | What happens | What remains to check |
|---|---|---|
| [Native validation](../src/node.rs) | A RandomX ticket references eight tips and selects one strand. The node validates the signed master and its slaves. | Each receiver runs its own native validation. |
| [Capture](../src/zerosync/prover.rs) | The node copies eight heights, tip IDs, period seals, a time and the previous packet if present. | Masters arriving later belong to a future checkpoint. |
| [Proof](guest/src/bin/sha_guest.rs) | The guest verifies the previous journal, checks the new SHA-256d header and updates work and difficulty. | The guest does not replay native block ancestry. |
| [Peer choice](../src/network/zerosync.rs) | A node can rank verified receipts by cumulative work before fetching blocks. | A preferred peer can still have incompatible history. |
| [Admission](../src/zerosync.rs) | The receiver checks final tip IDs, positions, seals, time and [side dependencies](../src/node/maturity.rs) against local history. | A node without a common native parent needs an independent [boundary pin](../src/node/choice.rs). |

**What changed in version 2?** Version 1 compared heights at a fixed
difficulty. Version 2 compares the sum of work earned at each target.
For example, one 21-bit checkpoint earns the same work as two 20-bit
checkpoints. Total work measures the targets satisfied. It cannot tell
you the actual nonce attempts, elapsed years or RandomX hashes. The guest
requires nondecreasing checkpoint times. At import, the final checkpoint
time must fall between the latest included master time and two hours later.

The [native snapshot](../src/ledger/storage.rs) stores retained records.
The console saves these in `.chain`, validation data in `.pins`, and the
optional receipt in `.zerosync`. On restore it replays native data first
and imports the receipt separately. A failed receipt import leaves the
restored node usable.

[Measurements](#measured-example) · [Cutoff behavior](#what-crosses-a-cut) · [Header checks](#check-the-sample-headers-with-sha256sum)

## Run the version 2 demo

From the repository root, with the local toolchain and RandomX available, run

```sh
./zerosync/run.sh v2-demo
```

The demo replays 15 real development masters. Node 1 checks the saved
receipt at master 8 and its recursive extension at master 15. Node 2 first
refuses the proof at genesis. It then synchronizes the masters, validates
the received bytes itself, and rejects an altered checkpoint count. The
final strand heights are `[1, 1, 1, 4, 3, 1, 2, 2]` with native work 15.

| Command | What it does |
|---|---|
| `./zerosync/run.sh v2-timings` | Measure capture, snapshot encoding, native restore and receipt import without generating a proof. |
| `./zerosync/run.sh v2-test` | Run the receipt and network integration tests with the version 2 verifier. |
| `./zerosync/run.sh v2-shell` | Build the pinned guest and open the local XAD console with CPU proving enabled. |
| `./zerosync/run.sh v2-prove-demo` | Produce and verify two fresh receipts in a new directory under `target/zerosync/`. |
| `./zerosync/run.sh v2-resume RUN` | Check the first saved receipt and finish the second after an interruption. Use the run name printed by `v2-prove-demo`. |
| `./zerosync/run.sh v2-guest` | Rebuild the RISC-V guest from the separate locked workspace. |

To run this earlier demo directly, use
`cargo run --offline --locked --release --no-default-features --features zerosync --example zerosync`.
The `zerosync-prover` feature adds a local prover client. Use
`CARGO_BUILD_JOBS=2` and `RUST_TEST_THREADS=2` for manual builds and tests.

## Version 2 console

Start from an existing synchronized node, restore a snapshot or import
valid development blocks. An empty node has nothing to prove.

| Console command | Action |
|---|---|
| `zerosync` | Show the checkpoint, SHA-256d work, current and next difficulty, and native work separately. |
| `zerosync prove` | Freeze the selected node's public tips, search for a SHA-256d nonce, prove locally and recheck the result. |
| `sync ID` or `sync ID STRAND` | Run normal synchronization, then ask for the linked peer's receipt even if the chain did not change. |
| `zerosync sync` | Try the preferred linked peer, using verified work and the ID tie-break, then run ordinary native sync. |
| `zerosync fetch ID` | Request the receipt alone. Skip lower-ranked offers and report a failed import. |
| `zerosync export NAME` | Create `zerosync/NAME.packet` under the data directory printed by `help`. Use a fresh name. |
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

A verified receipt can be reused as a common prefix. Its work is included
in any valid extension. Comparing scores cannot tell a new node that the
prover independently repeated that work or that every earlier XAD view
was valid. A peer can offer a higher score at an older compatible view.
Check the heights as well as work when freshness matters.

`zerosync sync` tries one peer. If native sync cannot establish a common
parent, it stops. If native sync succeeds but the receipt fails local
checks, the node keeps the native sync result. Run `zerosync` to see
which checkpoint the node actually retained. A normal `sync ID` can
still fetch blocks from a peer with no receipt.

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
`./zerosync/run.sh v2-demo` to verify the receipts and the native XAD history.

## Measured example

Run `./zerosync/run.sh v2-timings` to repeat the measurement
on the 15-master fixture. All eight strands have advanced by the second
checkpoint. The prover already holds the first packet.

| Operation | Local release build | What the timer includes |
|---|---:|---|
| Capture all eight tips | 30.4 µs | Median of 101 requests, including copying the previous receipt |
| Encode the native snapshot | 137.4 ms | Median of 101 writes into a reusable RAM buffer |
| Restore the native snapshot | 4.08 s | One replay from RAM with an initialized RandomX engine |
| Import the second receipt | 32.0 ms | One proof verification and local history check after restore |

The native snapshot occupied 77,751 bytes plus 512 bytes of independent
pins. These figures exclude disk I/O. Native snapshot size and replay
time depend on the retained history. This small example does **not**
measure a full 32-month window.

### Generating the proof

Run `./zerosync/run.sh v2-prove-demo` to generate both packets on the CPU.

These are individual local runs on two CPU cores with the release build.
The verification column times a fresh process importing the saved packets
into a node that already validated the corresponding masters.

| Native masters | Sealed checkpoints | Nonce search | CPU proving | Packet bytes | Verification |
|---:|---:|---:|---:|---:|---:|
| 8 | 1 | 2.279 s | 147.107 s | 280,156 | 32.97 ms |
| 15 | 2 | 1.000 s | 203.527 s | 280,162 | 31.49 ms |

The second proof consumes the first. Its encoded size can vary slightly.
Nonce search and proving together took about 205 seconds for the second
packet. This excludes guest setup, prior proof checks, saving and network
delivery. The 300-second target is an input to difficulty adjustment.
It is neither a timer nor a guarantee that a checkpoint will finish in time.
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
The regular unit test in `tests/unit/zerosync/tests.rs` covers 180
synthetic months with a reduced test target, including two label wraps.
