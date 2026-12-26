# Paid checkpoints on the local XAD development network

Enable `paid-checkpoints` to run a separate network with its own genesis IDs,
master encoding and pinned recursive guest. Every master on this network
requires both a valid RandomX ticket and a verified checkpoint. The default
build keeps [version 2](README.md) receipts optional.

## Try it

Run from the repository root with the [local toolchain](README.md#run-it).

```sh
./zerosync/run.sh paid-demo
./zerosync/run.sh paid-test
```

The demo uses a real signed master and two saved receipts. Two nodes
synchronize, advance the checkpoint and check a new master. The tests
include replay, payout redirection, expiration, snapshot restore, a
synthetic cutoff boundary and the mempool ranking rule.

`./zerosync/run.sh paid-prove` makes both proofs again with disposable
wallets and verifies what each wallet received. It uses the local CPU and
r0vm. For a manual session use `./zerosync/run.sh paid-shell`, create a
wallet with `wallet new NAME`, then run `zerosync prove NAME` before the
first ticket. After a master commits that receipt, the same command can
prove the latest tips. `zerosync` displays the lag and payout.
Proving is manual. Receiving a packet never starts a prover.

## From proof to payment

1. The [paid guest](guest/src/bin/paid_guest.rs) starts at the eight genesis
   tips or verifies the previous receipt and advances at least one tip.
   One 84-byte SHA-256d header binds the previous ID, a fingerprint of all
   eight positions and period seals, the payout address, time, target and
   nonce. The proof adds exactly `2^bits` to the 320-bit work total.
2. Before searching for a RandomX nonce, the miner binds the checkpoint ID
   and lag to the ticket. This also applies to merged mining. The first
   use on each strand carries the receipt. Reuse on that strand adds only
   37 bytes for the ID, lag and empty attachment length.
3. The [node](../src/zerosync/consensus.rs) checks the eight ticket parents,
   including their side dependencies. Their highest verified checkpoint
   work defines the watermark. Smaller checkpoint ID breaks a tie. A ticket
   may reuse the winner or carry its direct recursive successor. Changing
   a strand's checkpoint requires strictly more work on that strand.
   A later receipt arriving in a local cache cannot invalidate a ticket.
4. Lag is the sum of uncovered masters between the proof and those eight
   parents. Values 0 through 19 qualify. At 20 the miner needs an extension.
   Concurrent miners can see different parents, so this is a bound on a
   ticket's view, not a global count of payouts or a five-minute timer.
5. The [coinbase](../src/block/miner.rs) splits subsidy plus fees into 16
   outputs, with spare atoms assigned first. The prover receives the first
   slots and the miner the remainder. Nodes reproduce the prover's outputs
   from the ticket, slot number and public payout address. Changing the
   destination fails validation. These payouts are publicly linkable.
   A reorganization removes payments with the masters that issued them.

The chosen reward curve uses the new checkpoint's required work, independent
of a lucky nonce or time spent. At lag zero round `16 × work / (2^20 + work)`
to the nearest slot and clamp to 1 through 15. Multiply that count by
`(20 − lag) / 20`, round down and keep at least one slot. Whole slots give
neighboring lags the same payout in some cases.

| Target bits | Lag 0 | Lag 1 | Lag 10 | Lag 19 |
|---|---:|---:|---:|---:|
| 19 | 5 | 4 | 2 | 1 |
| 20 | 8 | 7 | 4 | 1 |
| 21 | 11 | 10 | 5 | 1 |

At 20 bits a fresh proof earns 13.2 XAD from an initial 26.4 XAD master
with no fees. Total issuance stays the same. Miners earn more by reusing an
older eligible proof, so the rule alone cannot guarantee immediate inclusion
of a newer one.

## Mempool and relay

For the [template panel](../src/network/templates.rs), each node first ranks
eligible links by public mempool similarity on that strand. Ties favor more
verified checkpoint advances, then a longer observed span, more inventory
observations and finally smaller peer ID. The existing latency diversity
rule still applies. Private stems stay out of the comparison. Packing reserves
the bytes needed for the ticket and any proof attachment.

`sample ID STRAND` displays the local inventory score and the link's
checkpoint count and span. An imported receipt or a successful paid block
sync can earn credit for increasing the receiver's verified work. One sync
counts at most one block-delivered advance. Replays and equal-work ties
earn nothing. A simulated hour without improvement expires the score.
Disconnecting clears the link. A forwarder can earn relay credit without
being the prover. Only the address committed by the proof receives the
prover payment. Peer scores never enter block validation or fork choice.

## Timing and limits

One local CPU run with two worker threads produced these measurements. The two rows represent
different workloads and do not establish a steady-state average.

| Receipt | SHA-256d search | Recursive proving | Packet bytes |
|---|---:|---:|---:|
| Genesis | 3.13 s | 144.50 s | 280,462 |
| First successor | 0.55 s | 199.30 s | 280,460 |

At a fixed 20-bit target, a search takes about 1,048,576 trials on average.
The target can change every 16 checkpoints. A span below 2,250 seconds
raises the difficulty by one bit and a span above 9,000 lowers it by one.
The first window excludes the untimed genesis. These are checkpoint
timestamps. The target does not directly adjust the CPU cost of recursion.

At 15 seconds per master, 199 seconds corresponds to about 13 masters.
If a proof arrives 13 behind, only seven more fit in that view before the
next proof is needed. A single serial prover at this speed can stall mining.
For a rough steady-state budget, a checkpoint must last through its own
proving time and the next proof's production. The 300-second window leaves
about 150 seconds per proof before inclusion or propagation delays. This is
an estimate at the target block rate. Block intervals vary. The CPU prover
parallelizes parts of a single proof, so more resources could reduce latency
without a consensus change. Scaling beyond two threads is unmeasured.

Only the nonce search has a random number of trials. Recursive proving
runs a prescribed computation. Two provers can compete on hardware speed,
view freshness and delivery time. A miner chooses which eligible receipt
to bind. Finishing first gives no automatic right to payment. The first
measured master was 285,660 bytes. Each of the eight
strands can require a separate copy of the same receipt.

The guest checks SHA-256d linkage, work and the committed view. Nodes still
validate native ancestry, RandomX, signatures, payments and fees. A receipt
cannot reconstruct the ledger. Paid replay needs the other strands via
`Replay::verify_against`. Cutoff boundaries retain a verified receipt and
restoring expired references requires independent local pins. The cutoff test
uses a synthetic native height with a real receipt. A full production-length
paid cutoff has not been run.
