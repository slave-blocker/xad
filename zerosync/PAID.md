# Paid checkpoints on the local XAD development network

RandomX mining continues with no receipt, a reused receipt or a stale
receipt. The miner keeps the entire scheduled subsidy plus validated fees.
A verified ZeroSync proof earns a separate XAD payment for newly covered
masters. SHA-256d adds checkpoint work and has no separate subsidy.
Both amounts enter the same public expiry pools.

The default Cargo feature `paid-checkpoints` enables these rules in
ordinary builds. Masters use formats 0x50 and 0x40 with version 3 receipts
(`XADpkt03`). Start a fresh chain when switching from the previous network.
The genesis IDs and master encoding differ. Earlier split-reward masters
are also incompatible. For [version 2](README.md#version-2-reference)
use `--no-default-features --features zerosync`.

## Try it

Run from the repository root with the [local toolchain](README.md#run-it).

```sh
./zerosync/run.sh demo
./zerosync/run.sh test
```

The demo uses a real signed master and two saved receipts. Two nodes
synchronize, advance the checkpoint and check a new master. The tests
include competing receipts, replay, payout redirection, reorganization,
snapshot restore, a synthetic cutoff boundary and the mempool ranking
rule. The competing receipts cover one and two masters from the same
settled genesis receipt.

`./zerosync/run.sh prove-demo` makes both proofs again with disposable
wallets and verifies what each wallet received. It uses the local CPU and
r0vm. For a manual session use `./zerosync/run.sh shell`, create a
wallet with `wallet new NAME`, then run `zerosync prove NAME` to start
the checkpoint chain. The first receipt covers genesis even if mining has
already started. After settlement, the same command proves the latest
eight tips. `zerosync` shows the settled checkpoint and its cumulative
work separately from the preferred offer, its paying strand and the
claimable amount. Proving is manual. Receiving a packet never starts a prover.

## From proof to payment

1. The [paid guest](guest/src/bin/paid_guest.rs) starts at the eight genesis
   tips or verifies the previous receipt and advances at least one tip.
   One 84-byte SHA-256d header binds the previous ID, a fingerprint of all
   eight positions and period seals, the payout address, time, target and
   nonce. The proof adds exactly `2^bits` to the 320-bit work total.
2. Before searching for a RandomX nonce a miner may bind the checkpoint ID
   and coverage count to the ticket. An empty reference with zero coverage
   requests no reward. This path remains available even when a node has
   cached a valid proof. The RandomX target is independent of the proof.
   Changing the ticket reference changes the hash input.
3. The [node](../src/zerosync/consensus.rs) verifies a referenced proof
   against the eight parents in the ticket. It checks that every covered
   tip belongs to that history. It derives new coverage by subtracting
   the previous settled proof’s logical heights from the new ones. A new
   ID on a strand carries the receipt. Reuse inherits the verified receipt
   by ID. A false payment, fabricated receipt or incorrect coverage
   invalidates the block.
4. Checkpoint number `n`, starting at 1, settles on strand `(n − 1) mod 8`.
   Every strand can reference a pending proof. Only the assigned strand's
   first reference settles it. Competing claims for that number must
   compete on the same native branch. A master without a reference preserves
   the settlement record. The next checkpoint must directly extend the
   highest settled receipt in its ticket ancestry and add work. A delayed
   paying strand can delay checkpoint progress. It cannot stop RandomX.
5. The [coinbase](../src/block/miner.rs) retains 16 miner outputs. A positive
   prover subsidy adds a 17th output at index 16. The ticket, index and
   public address determine the destination, which makes these rewards
   publicly linkable. A reorganization removes a payment with its master.

## What earns a reward

Each native master counts once when a new receipt first covers it.
For example, advances of 3, 5 and 2 masters on three strands, with five
unchanged strands, give 10 newly covered masters. The node uses logical
heights recorded in both recursive statements, so crossing a native
height rollover preserves the count. The genesis receipt and references
to an already settled checkpoint cover zero new masters and mint nothing.

One SHA-256d header binds the entire batch. Its difficulty changes how
much work the checkpoint adds to the chain. The payment goes to the prover
for extending verified coverage. Difficulty, nonce attempts, proof time
and distance from the latest tips have no effect on the payout. Masters
mined while the prover runs remain available for the next proof.

## Competing proofs

Before settlement, nodes check that a pending receipt still fits the
retained history and that the paying strand can fund the claim. A cut
can make an unpaid receipt ineligible. The last settled checkpoint
remains the starting point for the next proof.

When two eligible proofs extend the same settled checkpoint, their
SHA-256d work is equal. Miners and relays prefer the proof covering more
new masters across all eight strands. For example, 500 new masters beat
100 even when the smaller proof has the lower ID. Equal coverage goes to
the lower checkpoint ID. Equal-work replacements earn no extra relay credit.

This preference guides new tickets. A valid ticket already bound to the
smaller proof can still settle it first. Once either proof settles, the
other cannot replace it on that branch. Native fork choice is unchanged.

## Issuance in atoms

The prover earns **one atom per newly covered master**. The first
settlement on the assigned strand pays the entire sum to the address
in the receipt. One wallet can earn both the mining and proof rewards.

| New masters across all strands | Prover atoms | Prover XAD |
|---:|---:|---:|
| 0 | 0 | 0.0000 |
| 1 | 1 | 0.0001 |
| 41 | 41 | 0.0041 |
| 5,760 (one target day) | 5,760 | 0.5760 |
| 8 × 345,600 (16 months) | 2,764,800 | 276.4800 |
| 8 × 691,200 (first subsidy interval) | 5,529,600 | 552.9600 |

For example, suppose the only settled receipt covers genesis and all
eight strands reach the first cutoff. The next proof at exactly those
tips earns 552.96 XAD in a single payment. Discarding the older half
of each strand leaves its logical height intact. If proving starts late,
settle the zero-reward genesis receipt first. The actual count includes
any additional masters in the captured tips.

The reward keeps increasing past 40 masters. The
[guest height encoding](../src/zerosync/protocol.rs)
limits one step from genesis to 2,419,200 masters per strand, at most
19,353,600 atoms across eight strands. After rotation the guest can
distinguish less than one full four-period cycle between successive
rotating positions. A long pause spanning an entire cycle can lose
coverage information. Do not rely on indefinite catch-up.

`pool STRAND HEIGHT` shows both allocations and `supply STRAND` audits the
two retained issuance totals. Fees come from withdrawals. The
[public replay](../src/ledger/pools.rs) protects the 184,467,440,737-atom
ceiling per strand by reserving all remaining miner subsidies through
the next cutoff. If the full payment cannot fit, the local miner leaves
the receipt out. The proof can settle later if it is still eligible.
There is no partial payment. At a cut, the reserve covers the next
345,600 mining subsidies plus space for one maximum-span proof.
This additional reserve can increase the reduction applied to retained
funds when the strand is close to capacity.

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

## Fresh node bootstrap

Use `zerosync sync` on an empty node in the isolated development network.
The [receiver](../src/network/zerosync/bootstrap.rs) independently verifies
the receipt packets offered as settled by its direct peers. It ranks
non-genesis settlements by 320-bit cumulative SHA-256d work and breaks
ties by smaller checkpoint ID. A pending receipt can earn a future
payment but cannot anchor discarded history.

For the same winning receipt, observed checkpoint service and public
mempool similarity order the sources. The receiver can fetch missing
slaves from any connected peer. If every source for that receipt fails,
the node stays empty. It never silently downgrades to a weaker receipt.
Without an advanced settlement, ordinary replay from genesis remains
available when the whole history is present.

The node decodes each opening boundary, checks its witnesses and replays
every retained master with its slaves, including RandomX and signatures.
The signed parent links and recomputed period seals connect each opening
boundary to the exact tip in the receipt. The eight tips must form a
dependency-closed view with a compatible timestamp. A later master on
the assigned strand must settle that receipt with the correct reward.
The node checks the remaining blocks before installing any strand.
If a covered tip predates its strand's opening boundary, bootstrap needs
a newer settlement or a locally pinned snapshot. Ordinary mining can
continue during that gap.

**Trust after a cut.** The strongest available settled history is assumed
honest for the discarded portion. The receipt cannot prove discarded
RandomX tickets or establish that a stronger history is unavailable
elsewhere. Only the covered prefixes can rely on expired side references
and confirmation evidence. The node locally pins those prefixes after a
cut, which can prevent a reorg below the checkpoint. It copies no peer
validation pins. Initialized nodes keep native fork choice and ordinary
`sync ID` still requires a known common ancestor.

## Timing and limits

These two-thread CPU measurements use the same guest. Both successors
start from the same genesis receipt and cover masters on strand 0.
The winning proof pays on strand 1. These samples do not establish a
steady-state average.

| Receipt | SHA-256d search | Recursive proving | Packet bytes |
|---|---:|---:|---:|
| Genesis | 3.13 s | 144.50 s | 280,462 |
| One new master | 1.28 s | 201.96 s | 280,460 |
| Two new masters | 0.08 s | 204.65 s | 280,462 |

The [version 3 benchmark](../examples/zerosync.rs) runs with
`./zerosync/run.sh timings`. With one master and a settled genesis receipt,
median capture of the eight tips took 354 µs and snapshot encoding took
8.63 ms over 101 runs. A single restore took 283 ms and importing the
successor took 33.3 ms.

The second stage settles that successor on strand 1 and mines six more
masters, leaving one master per strand. Five fresh receivers each connected
to one local source. Median bootstrap took **2.254 s** with a warm RandomX
engine, including receipt verification and replay through all eight tips.
The benchmark checks the tips and prover issuance after each run. It
excludes setup, mining and proof generation. No cutoff occurs in this run.

At a fixed 20-bit target, a search takes about 1,048,576 trials on average.
The target can change every 16 checkpoints. A span below 2,250 seconds
raises the difficulty by one bit and a span above 9,000 lowers it by one.
The first window excludes the untimed genesis. These are checkpoint
timestamps. The target does not directly adjust the CPU cost of recursion.

At 15 seconds per master, 202 seconds corresponds to about 13 masters.
Masters added during proving can earn a reward in the next checkpoint.
The strand can keep mining. The CPU prover parallelizes
parts of one proof. A prior comparison measured 442.53, 228.08 and 158.99
seconds on one, two and three physical cores for the same statement.

Only the nonce search has a random number of trials. Recursive proving
runs a prescribed computation. Two provers can compete on hardware speed,
coverage and delivery time. A miner chooses which eligible receipt
to bind. Finishing first gives no automatic right to payment. The first
new-format master was 285,675 bytes. Each of the eight
strands can require a separate copy of the same receipt.

The guest checks SHA-256d linkage, work and the committed view. Nodes still
validate native ancestry, RandomX, signatures, payments and fees. A receipt
cannot reconstruct the ledger. External replay of referenced proofs needs
the other strands via `Replay::verify_against`.

At the first cut, the ticket for master 345,601 still names the seal at
345,600. Replay checks that exact parent against the authenticated boundary
and uses the settlement recorded there. The seal contributes zero new
confirmations. A receipt ending at the seal uses its recorded timestamp.
For older references outside the available history, independent replay
still requires the missing history. Local snapshot restoration can use
previously validated pins.

The [network test](../tests/paid_checkpoint.rs) uses real receipts and
RandomX on a short history. It checks pending versus settled offers,
rejection of a future-dated tail and retry with another source. The
[bootstrap checks](../src/zerosync/consensus.rs) use a synthetic receipt
view over sparse periods to exercise the first cut, later cut and rollover.
The [replay regression](../src/ledger/replay.rs) uses a real genesis receipt,
a signed first retained master, synthetic boundaries and simulated ticket
work. It covers the first cut, a later cut and height rollover. A separate
integer replay runs through two cuts and applies a 5,529,600-atom payment
just after the first cut. A full production-length paid cutoff has not
been run.
