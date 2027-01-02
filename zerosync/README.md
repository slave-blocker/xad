# XAD ZeroSync on CPU

**Every node verifies [paid checkpoints](PAID.md).** After the unpaid genesis
receipt, each proof must cover at least 20 new masters across the eight
strands combined. A second prover can
check the public monetary records. Each prover earns one atom per newly
covered master in its own batch. Both use a single on-chain receipt.
RandomX mining continues independently. On first use per strand, the
receipt travels in a [dedicated proof slave](PAID.md#proof-storage-and-recovery).
The default retention window is 4,320 masters on that strand, about six
days at target. Use `window zerosync all full` to keep proof slaves
throughout the retained history.

With the [local toolchain](#run-it) installed, use these commands
from the repository root. The demo, timings and test commands use the
[local test archive](../README.md#local-tests-and-research) with matching v19 recordings.

| Command | XAD v19 with version 5 receipts |
|---|---|
| `./zerosync/run.sh demo` | Check two saved receipts and all three payments on two nodes. |
| `./zerosync/run.sh timings` | Measure tip capture, snapshot encoding, native restore, receipt import and eight-strand bootstrap. |
| `./zerosync/run.sh test` | Check settlements, wallet accounting, proof pruning, peer recovery, replay and reorgs. |
| `./zerosync/run.sh shell` | Open the CPU prover console. See [the two prover commands](PAID.md#try-it). |
| `./zerosync/run.sh prove-demo` | Generate a genesis receipt and a paid 20-master successor with disposable wallets. |
| `./zerosync/run.sh resume RUN` | Continue from the first saved receipt using the printed run name. |
| `./zerosync/run.sh guest` | Build the v19 guest for version 5 receipts. |

Only proof generation requires the `zerosync-prover` feature and
the matching guest. Checking receipts works in every build. The guest
proves checkpoint work, the eight committed tips and any contributed
public monetary replay. The node still
has to validate the native blocks, payment proofs and reward claims.

On an empty node, connect peers and run `zerosync sync` for
[checkpoint bootstrap](PAID.md#fresh-node-bootstrap). This relies on
the strongest available settled SHA-256d history for discarded data.
Keep the retained slave bodies available on at least one linked node.

## Run it

For a fresh Linux x86-64 setup, install the normal XAD build dependencies
including RandomX, plus `curl`, `tar`, `sha256sum` and `unzip`. The optional
`./zerosync/run.sh fetch` command downloads the checksum-pinned RISC Zero
toolchain, CPU `r0vm` and `protoc`, and populates the two Cargo lockfiles'
dependency caches. Other commands run offline. The script reuses the
project's `target/zerosync/` directory for the toolchain, build cache
and saved proof runs. The normal node can verify receipts without these
proving tools.

## Which history can a node check?

A new node first connects to peers. It ranks the available settled
checkpoints by cumulative SHA-256d work, checks their links and verifies
the retained native blocks against the selected receipt. It needs the
original bodies, including any proof slaves absent from local storage.
RandomX determines the native fork choice.

A checkpoint does not contain the payments or prove that discarded
history was valid. See [the bootstrap assumptions](PAID.md#fresh-node-bootstrap)
and [what a public replay can infer](../src/ledger/LIVE_SUPPLY.md).
