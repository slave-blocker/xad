# Horizon renewals • local experiment

## Mined ferry certificates and consensus payouts

The [design note](mined-openings/XAD-Mined-Ferry-Opening.pdf) proposes a
coinbase premium for the miner who publishes the first valid opening for
128 registrations. The [isolated Rust experiment](mined-openings/README.md)
checks the additional issuance, later settlement and replacement branches.
The [pdfLaTeX source](mined-openings/XAD-Mined-Ferry-Opening.tex) is standalone.

## Current direction

Use **one wallet message per renewal**, with no follow-up or exchange.
The user accepted early disclosure and excluded interactive variants.
The [ledger directory experiment](DIRECTORY.md) works on a fixed set
of previous-period outputs in the imported test archive. The first
[64-payment run](results/directory.csv) uses one independent signed
post per source, 6,324 bytes per on-chain record, 409,804 bytes overall.
A separate receiver recomputes all public checks and the integer debit.
An independent [second run](results/reorder.csv) obtains the same total
for two different miner orderings of the same submissions.

**Disclosure happens when the full set is available.** Any collector
can compute the total and both aggregate blindings before proof of work.
The 16-member CLSAG rings in this version hide a proposed permutation of
the spent sources. The group reveals which outputs were consumed as a set.
A missing participant blocks completion. The [privacy limits](PRIVACY.md)
still apply. No production change or general anonymity claim follows.

[Byte accounting](DIRECTORY.md#size-derivation-for-k--4) covers the new
format. [The work event](RELEASE.md) distinguishes discovery from public
acceptance. [Coverage](COVERAGE.md) derives public bounds for paired
outputs, and [connectivity](CONNECTIVITY.md) quantifies the trade-off
between graph size and ideal subgroup privacy. [Progress](PROGRESS.md)
tracks the experiments.

## Earlier comparison only

The following three alternatives predate the change in direction.
The two interactive cases are excluded from ongoing work. A work
solution can identify a particular ordered batch before broadcast.
The ticket and commitment alone do not supply a missing opening.

| Variant | What the wallet must know or send | Earliest disclosure to a collecting miner |
|---|---|---|
| Imported private trial | The fixture keeps every private opening | There is no release algorithm |
| Fixed roster, mode 0 | All one-use public keys in order before sending one payment with a masked share | Reception of the last required share, even before work |
| Ticket reply, mode 1 | One payment with a fresh public key, then one signed share after verifying the candidate and ticket | Reception of the last required reply, after discovery and potentially before acceptance |
| Reusable replies, mode 2 | One signed response for the identical ordered payments after checking a ticket | Any collector who receives all replies can open, including a later miner before it solves |
| Original timing objective | One independent submission without prior roster or follow-up | At discovery. Unresolved under a conditional privacy definition |

The fixed roster is an extra setup requirement. No suitable key directory
is assumed to exist in XAD. Both reply versions need wallets online again.
Any authorized opening can be remembered even if the miner never publishes
the block. Neither a peer vote nor acceptance on the best chain is used.

[Earlier measured costs](MEASUREMENTS.md) separate block sizes from
transport. [Retry schedules](RETRY.md) record the prior reply comparison.

See [the mathematical argument](PRIVACY.md) for precise limitations, including
a proof of the unconditional output contradiction, sharp interval bounds,
a restricted impossibility for independent one-shot messages, a component
privacy theorem for ideal masks and a small exhaustive cross-check. The
protocol should specify what an observer is already entitled to deduce
from the exact released totals. A literal guarantee against all individual
inference is impossible. No new confidentiality guarantee for XAD follows.

## Experimental flow of the earlier comparison

1. The source is the [23 December handover](../2026-12-23/HANDOVER.md),
   imported HEAD `1384286` plus 83 local changes. The test overlay compiles
   a separate copy of the imported source under the existing library test
   and experimental feature gates. The current node, wallet, git history
   and imported tree are left alone.
2. [Wallets and aggregation](bench.rs) use a fresh Curve41417 public key,
   proof of possession and key signature for each slot. The signed payment
   domain includes the strand and period through the prior epoch, release
   policy and one-use public key. Mode 0 includes the ordered key roster.
   In modes 1 and 2 the payment domain does not require the other public keys.
   The harness enumerates them up front for convenience. One payment per
   slot has one input with 16 members and one renewed output. The signed
   run checks the imported authorization, old receipt eligibility, monetary
   projection, distinct markers, fee and recipient opening. Its source
   archive is sparse. It does not replay a full production history.
3. [Masks](pads.rs) cancel in the amount and both commitment fields.
   Each participant independently derives four edge pads. No owner of
   all pad secrets is part of the protocol. A single-process harness
   simulates all wallets. The response carries 92 masked bytes and a
   104-byte signature. Both signatures and the aggregate opening against
   both commitments are verified. No response bytes enter the master.
4. [Work](chain.rs) separates a wallet admission stamp from miner work.
   The stamp covers the payment envelope and companion proof. Each miner
   links the complete ordered records with four-byte test nonces at an
   eight-bit target. A wallet cannot know several miners' different
   predecessors in one submission. If a wallet itself must perform the
   linked work, the prefix must be fixed in advance or another message
   is needed. The experiment makes the miner do that portion. The cost
   to extend a chain is linear and verifying it needs one hash per row.
5. The candidate binds the previous tip, strand, height, policy, roster,
   link nonces, signed payment records, full slave hashes, ordered key
   images, fees and final coinbase. It omits the yet-unknown total. An
   eight-leaf root enters the test RandomX input together with the original
   ticket bytes. Only the three sibling hashes for the selected strand
   need transmission. Competing miners can prepare independent roots.
   The lab instantiates strand zero at height 669,600 and seven empty
   commitments. The parent hashes are synthetic. Difficulty one and the
   three-bit selection test exercise the codec and work engine. The run
   does not model network difficulty, fork probabilities or merged mining.
6. In both reply modes an in-memory permit is constructed after ticket verification.
   The response code requires the correct batch and consumes the simulated
   wallet mail once. Real participants would have to reconstruct the
   candidate independently and persist their decisions before releasing.
   The harness shares one verification among simulated participants.
   A miner with public payments and just a ticket cannot call a local
   wallet service in a real implementation.
7. [Settlement](settle.rs) uses the imported 144-byte opening, including
   the ordinary proof and aggregate audit scalar. Each authorization and
   monetary attachment is still present. There is no new succinct batch
   ZKP. The winning key signs the final master. The test compares it with
   a locally constructed candidate and verified ticket, checks the seal,
   and applies two deductions and the credit with the imported integer
   PoolLedger. A 64 KiB cap includes each payment slave header. Only the
   master receives subsidy and fees. There is no new production decoder.

## Limits on acceptance

The one-input tests work in original units on a closed set of checked
old receipts, using a fixed fee and 16 distinct old months. They inherit
the setup, side-channel, eligibility and history limitations of the imported
proof experiments. A complete valid proof of hidden-inflation resistance
under joint cryptographic failure is outstanding. The numeric pool transition
is tested separately from the claim that every possible hidden receipt
is backed. The lab tests stale parents, altered seals and commitment sums,
reapplication at the same height, and two competing accounting histories at
the first cutoff. The monetary history starts with scheduled rewards and
no earlier migrations. It is not a full fork, pruning or network simulator.

Use fresh unrelated keys. A proposed real wallet must pin one immutable
roster and membership policy per underlying renewal across orphaned
blocks, restarts and replacements. Selecting fresh pad keys does not
remove previously disclosed equations. Retrying unchanged amounts in
a different group needs a separate privacy decision. The harness has
no durable wallet journal, selection fairness protocol, dropout recovery,
or proof of independent ownership. [A separate receiver](receiver.rs) verifies two complete public
proposals independently in mode 2. They have distinct winning keys,
reward destinations and work but identical ordered payment IDs.
The second collector checks the signed responses against the public
enrollment keys. It has no access to the first miner's inventory. The
two announcements are alternatives at the same height on the same
parent. Reusing the already signed master for the other winner fails.
The experiment does not establish that all replies reach both miners.

The original expiry rule remains
unchanged. An unconfirmed transfer can expire even if a private solution
was found. Production policy stays unchanged.

## Restarts and withheld blocks

[The separate consent model](consent.rs) reserves a decision by strand
and key image. A retry must match the roster, signed payment and context.
For mode 1 that context includes the solution. A private solution that
is subsequently withheld can therefore strand every participant who
answered it. No rollback occurs on a chain reorganization. The serialized
model uses a 12-byte header plus 149 bytes per input. It requires atomic
persistence and exclusive access before sending a response. These are
assumptions of the model. The isolated test has no actual storage driver.
Rolling back the wallet itself or using independent unsynchronized copies
can give incompatible decisions. Identical values moved via different
inputs can still be correlated. [Four small tests](results/consent.log)
cover conflicting requests, truncated snapshots, a simulated restart and
the explicit rollback limitation.

## Reproduce from the project root

Use the existing project-local Cargo cache and RandomX library. The setup
script extracts only the compiler files from the imported archive if needed.
All builds and temporary checkouts are under `target/horizon-lab/`. No
connection, deployment, remote repository or external miner is needed.
Set aside about 1 GiB for an initial run. Set HORIZON_COMPARE=1 to compare the
same block on one and two worker threads. CPUs 0 and 1 are separate
physical cores on this machine. Run the commands sequentially.

```bash
set -eu
mkdir -p target/horizon-lab
HORIZON_COMPARE=1 HORIZON_LANES=4 bash research/horizon/run.sh horizon::directory::benchmark_directory -- --ignored --nocapture --test-threads=1 >target/horizon-lab/repeat.log 2>&1
python3 -B research/horizon/directory_costs.py target/horizon-lab/repeat.log
python3 -B research/horizon/directory_costs.py --model
python3 -B research/horizon/check_directory.py
python3 -B research/horizon/check_privacy.py
python3 -B research/horizon/coverage.py
python3 -B research/horizon/connectivity.py
```

HORIZON_LANES selects the number of 16-member rings in the directory.
The lab supports 4 through 60. Large archives cost substantial CPU time.
[The model](results/directory-model.csv) is size arithmetic alone.
The capacity test uses simulated demand and a synthetic height. Results
never imply a production weight limit change. The archive and signatures
use fresh randomness. Keys, order, work attempts and timings vary. No
wallet openings or private keys are logged.
