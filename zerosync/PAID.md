# How one checkpoint pays two provers

A miner can include a single receipt that pays for two kinds of work.
The **ZeroSync prover** connects the eight strand tips to the previous
checkpoint. The **conservation prover** checks the public pool arithmetic
one master at a time. Both earn one atom per newly covered master, with
separate counts. The miner keeps the full subsidy plus fees.

An ordinary sender still uses `send` once. The provers work from public
records, so the sender can go offline. A miner can keep mining without
a proof. A ZeroSync prover can publish a checkpoint while the conservation
prover is still working.

The [v19 node](../src/zerosync.rs) accepts master format `0x78`,
version 5 receipts (`XADpkt05`) and snapshots `XADDEV33` and `XADLOC33`.
The verifier pins the v19 guest image. Receipts from the experimental
build use a different image and must be regenerated. Start a fresh local
history and upgrade every node together. Ordinary
payments use the v16 encoding in this development build.

## Try it

With the [local toolchain](README.md#run-it), run
`./zerosync/run.sh prove-demo` to generate the unpaid genesis receipt,
a 20-master conservation proof and a combined checkpoint. The example
uses disposable wallets and checks all three payments. To replay saved
fixtures, restore the [local archive](../README.md#local-tests-and-research)
and run `./zerosync/run.sh demo` or `./zerosync/run.sh test`.

For manual proving, start `./zerosync/run.sh shell`. Use open wallets
called `syncer` and `auditor` in this example. The first
`zerosync prove syncer` always covers genesis and earns zero. Once it
settles and the node has at least 20 new masters, try the following.

```text
zerosync
zerosync conserve auditor batch1 20
zerosync prove syncer batch1
zerosync
```

The first proof goes to
`.xad-expiry/master-pools-v19-tx16/zerosync/batch1.audit`. The optional last
number limits the work and defaults to 20. The `zerosync prove` command
reads this file and publishes one combined receipt. The operators can
be different people. They only need to share the public contribution and
agree on the same settled parent and branch. No wallet keys change hands.
Payment happens when the assigned strand settles the winning receipt.
Making a file or sending it to a ZeroSync prover earns nothing by itself.
A new settlement or a cutoff can make a pending contribution stale.

Omit the name after `zerosync prove syncer` to advance only ZeroSync.
The console shows the unproved counts, the settled receipt, the preferred
offer and the amounts eligible on its paying strand. Receiving a packet
never starts a prover.

## From proof to payment

1. The [conservation prover](../src/zerosync/prover/audit.rs) starts at
   the last paid position on each strand or the opening of the retained
   history, whichever is later. It checks contiguous public rows through
   the chosen endpoints. The [guest](guest/src/bin/paid_guest.rs) commits
   to the parent ID, positions, count, beneficiary and a digest of the
   opening and closing records. This proof stays off-chain.
2. The ZeroSync prover verifies that contribution against local history.
   The same guest, running its checkpoint program, verifies the prior
   checkpoint and any contribution. One 84-byte SHA-256d header commits
   to the previous ID, all eight tips and seals, the rewards and their
   addresses, time, target and nonce. It adds exactly `2^bits` to a
   320-bit work total. The two programs use distinct journal formats.
3. Before searching for a RandomX nonce, a miner can bind the checkpoint
   ID and two 32-bit counts to the ticket. An empty reference with zero
   counts requests no reward. The RandomX target is independent of the
   proof. Changing a reference changes the hash input.
4. The [node](../src/zerosync/consensus.rs) checks the referenced tips
   against the ticket parents and derives both counts itself. For a new
   conservation claim, it compares the proven endpoints with its own
   [accounting records](../src/ledger/conservation.rs). Each hash links
   the preceding hash, strand, height, signed master ID, public inputs
   and the public accounts before and after the master.
5. Checkpoint number `n`, starting at 1, settles on strand
   `(n − 1) mod 8`. Other strands can reference it. Only the first use
   on its assigned strand settles it. A master without a reference
   preserves the previous settlement. The next checkpoint must directly
   extend the strongest settled receipt in its ticket ancestry.
6. The [coinbase](../src/block/miner.rs) pays the miner in slots 0–15,
   ZeroSync in slot 16 and conservation in slot 17. An unpaid role has
   no extra output. The ticket, index and committed address determine
   each prover destination. Those rewards are publicly linkable. Each
   output rounds down separately at a reduction. A reorganization can
   remove both payments with their master.

## What conservation checks

The [integer replay](../src/zerosync/protocol/money.rs) checks scheduled
issuance, fees, prover amounts, renewal bounds, locked balances, reductions,
expiry and room for future mining. The public inputs include the fees and
bounds on the gross amount moved by renewals. No operator supplies a
private balance or the actual charge as a witness to this replay. A
tight bound or other information can still disclose a particular amount.

The guest does not verify each private serial equation, signature, RandomX
ticket or payment proof. Native nodes still do that work and enforce the
[public monetary limits](../src/ledger/LIVE_SUPPLY.md) independently.
Connecting the receipt to particular records depends on the proof system,
hashes and an authentic local history. See the [conservation argument](../src/ledger/CONSERVATION.md)
for the scope of the integer and private-credit guarantees.

## Proof storage and recovery

The [compact packet](../src/zerosync/seal.rs) holds a 16-byte envelope,
a 1,196-byte journal and one seal. The codec packs 31-bit words where
possible and copies repeated sequences of eight or more words. The node
reconstructs the exact original seal, checks the encoding and verifies
the proof. A separate conservation packet never goes on the chain.

The [ordered slave list](../src/block.rs) starts with payment slaves,
then allows one proof slave and ends with the coinbase. The proof summary
has no key images, count byte 255 and allocation byte zero. Its hash
commits to the entire slave. The slave contains its height, tag 0x4000,
a zero reserved field, the 32-bit packet length and one verified packet.
It has no transactions or reward. Its 38-byte summary, 12-byte header,
length and packet all count towards the block weight. The packet can
exceed the payment slave target of 64 KiB, subject to the packet and
block limits.

Each strand carries the full packet the first time it references a new
checkpoint. The console stops adding that receipt to new mining requests
after settlement. A ticket can still refer to it explicitly.
Reusing the active ID needs just the 32-byte ID and two
4-byte counts in the ticket. A missing, extra or misplaced proof slave
invalidates a block. Each node indexes a 32-byte link per retained master
and seals one link at the cutoff. This index adds no per-payment bytes.
See the [chain growth estimates](../BENCHMARKS.md#what-the-receipt-adds-to-the-chain).

The [local proof window](../src/ledger/checkpoints.rs) defaults to
4,320 masters per strand. At a 120-second target that is six days.
A proof first seen at height 100 normally becomes eligible at 4,420.
The node protects the receipts currently active and last settled on
each strand, plus those needed to reproduce a sealed boundary. An
overdue receipt becomes eligible as soon as the last protection ends.
Repeated references do not restart its age.

Set `window zerosync all full` on an archive peer to keep proof slaves
throughout retained history. Set `window zerosync 2 4320` to restore the
default on strand 2. Zero immediately removes eligible proofs. Changing
the payment window with `window 2 720` leaves proof retention unchanged.
Increasing either window permits `refill 2 HEIGHT` from connected peers.
The normal history cutoff still applies to every node.

Pruning retains the signed hash, original weight, public journal and
payment records. Only a separately pinned [local snapshot](../src/ledger/storage.rs)
can restore a journal without its seal. Block acceptance, audits, peer
bootstrap and independent replay require the original proof. If a fork
makes a pruned receipt active again, peer sync fetches it and checks the
signed hash and proof before switching branches. Without an available
copy the original branch stays in place.

## What earns a reward

After genesis a checkpoint must add **20 or more masters across all
strands combined**. The optional conservation batch has its own minimum
of 20. Both use logical heights, so native label rotation preserves
forward progress. Each strand must advance or stand still independently.

| Settlement | New checkpoint rows | New conservation rows | Prover atoms in total |
|---|---:|---:|---:|
| Genesis | 0 | 0 | 0 |
| First paid receipt | 21 | 20 | 41 |
| Reference to the same receipt | 0 | 0 | 0 |
| Next receipt, including the remaining row | 20 | 21 | 41 |

In this example both provers end up paid for 41 masters. The second
conservation batch can include the master that paid for the first batch.
A checkpoint cannot cover a later master than its own ticket parents.
A conservation batch cannot run ahead of that checkpoint.

Each strand starts its next conservation batch at the greater of its
previous conservation height and its opening boundary at the proposed
view. A row discarded before it was checked earns nothing. A zero
contribution advances only past such expired rows. A new claim needs
the opening and closing records to remain available when it settles.

At target speed, 20 masters take about five minutes network-wide.
There is no timer. A pending proof leaves both baselines unchanged.
Masters added during proving or while waiting for the assigned strand
can count toward the next proof.

## Why one receipt for two sets of positions?

The two provers can finish at different heights. A checkpoint stores one
position for each role on each strand. The checkpoint position names the
native history. The conservation position says how far public arithmetic
has been checked for payment. Neither position contains the wallet balances.

Two separately payable receipts would let a conservation prover collect
without waiting for a ZeroSync prover. Both would need a rule connecting
their tips to the same native branch. The current stand-alone contribution
has no independent settlement rule. Its parent and beneficiary are bound
before the ZeroSync prover includes it. The [size comparison](../BENCHMARKS.md#generating-receipts)
counts the proof bytes separately from native node snapshots.

Dividing one packet across blocks would spread out the download. The node
would need every part before it could verify the proof and issue rewards.
A [node snapshot](../src/ledger/storage.rs) stores much more information,
including retained native history. Two such snapshots would still require
a shared, consistent branch on restore.

## Competing proofs

Two eligible siblings add equal SHA-256d work. Miners and relays prefer
more checkpoint coverage, then more conservation coverage, then the
lower ID. Equal-work replacements earn no extra relay credit. A ticket
bound to a smaller proof can still settle it first. After a settlement
its siblings cannot replace it on that branch. Native fork choice stays
with RandomX.

## Issuance in atoms

Each reward is **one atom per newly covered master**. At the target of
5,760 masters per day across eight strands, full coverage adds 0.576
XAD per day for conservation alongside 0.576 XAD for ZeroSync. These
are issuance rates averaged over time. Actual payments arrive in
batches and depend on settlement. Fees transfer existing funds.

The [guest](../src/zerosync/protocol.rs) can count up to 2,419,200
masters per strand in one step from genesis. The two claims **together**
can be at most 19,353,600 atoms. The node [reserves](../src/ledger/pools.rs)
the remaining miner subsidies through the next cutoff under the
184,467,440,737-atom ceiling per strand. At each cut, it leaves room
for 345,600 mining subsidies plus one maximum combined award. An offer
that does not fit cannot settle. Neither claim can be partially paid.
After rotation, an entire four-period lap between checkpoints can lose
coverage information. Do not rely on indefinite catch-up.

Use `pool STRAND HEIGHT` to see the individual amounts. The
`supply STRAND` report shows each role’s retained issuance.

## Mempool and relay

For the [template panel](../src/network/templates.rs), each node first ranks
eligible links by public mempool similarity on that strand. Ties favor more
verified checkpoint advances, then a longer observed span, more inventory
observations and finally smaller peer ID. The existing latency diversity
rule still applies. Private stems stay out of the comparison. Packing reserves
the bytes needed for the ticket, proof slave and signed summary.

`sample ID STRAND` displays the local inventory score and the link's
checkpoint count and span. An imported receipt or a successful paid block
sync can earn credit for increasing the receiver's verified work. One sync
counts at most one block-delivered advance. Replays and equal-work ties
earn nothing. A simulated hour without improvement expires the score.
Disconnecting clears the link. A forwarder can earn relay credit without
being the prover. The two awards go to the addresses in the receipt. Peer scores never enter block validation or fork choice.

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

The [measured v19 run](../BENCHMARKS.md#generating-receipts) checked
20 masters in a 208,554-byte off-chain proof. A single 208,807-byte
checkpoint paid 20 atoms to each prover alongside the full miner subsidy.
A short proof run cannot predict the cost of replaying a complete
retained period.

At a fixed 20-bit target, a search takes about 1,048,576 trials on average.
The target can change every 16 checkpoints. A span below 2,250 seconds
raises the difficulty by one bit and a span above 9,000 lowers it by one.
The first window excludes the untimed genesis. These are checkpoint
timestamps. The target does not directly adjust the CPU cost of recursion.

Masters added during proving can earn a reward in the next checkpoint.
Producing the first proof does not guarantee settlement. The miner
selects a receipt and binds it to a ticket. The signed 20-master sample
occupies 313,426 bytes, including one 209,568-byte genesis proof slave.
Each of the eight strands can require its own copy of a receipt.

The guest checks SHA-256d linkage, work, the view and any public replay. Nodes still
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

The network test uses real receipts and
RandomX on a short history. It checks pending versus settled offers,
rejection of a future-dated tail and retry with another source. The
tests for the [bootstrap rules](../src/zerosync/consensus.rs) use a synthetic receipt
view over sparse periods to exercise the first cut, later cut and rollover.
The [replay regression](../src/ledger/replay.rs) uses a real genesis receipt,
a signed first retained master, synthetic boundaries and simulated ticket
work. It covers the first cut, a later cut and height rollover. A separate
integer replay runs through two cuts and applies a 5,529,600-atom payment
just after the first cut. A full production-length paid cutoff has not
been run.
