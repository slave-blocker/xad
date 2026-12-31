# Can a private XAD receipt renew?

**A confirmed renewal can hide the amount. A fully funded receipt can still
miss the cutoff.** These Lean proofs separate the two questions for v15.
The code here is research. It changes no transaction, wallet or node rule.

## Ten results to start with

All names below have the prefix `Renewal.Capacity`. The [index](../theorems.tsv)
lists exact source locations.

| Question | Lean result |
|---|---|
| How much room is left for the next renewal? | [`additional_gate`](Room.lean) |
| What limits the sum across masters, including calendar wrap? | [`Pressure.scheduled_bound`](Pressure.lean) |
| How are future miner subsidies protected? | [`period_schedule` and `period_budget`](Room.lean) |
| Can any 16-member ring meet the numerical checks? | [`Roster.any_iff`](Selection.lean) |
| Can the wallet draw such a ring? | [`Roster.wallet_iff`](Selection.lean) |
| When can a preference for similar decoys prevent that? | [`Roster.preference_loss`](Selection.lean) |
| How many draws succeed for a fixed catalog? | [`Roster.winning_iff` and `Roster.counts`](Draws.lean) |
| What happens to money and limits through splits and merges? | [`Branching.history_totals` and `Branching.history_gap`](Branching.lean) |
| How high can the sum of inherited limits get without larger decoys? | [`Branching.Tree.sharp_upper` and `Branching.Tree.sharp_history`](Trees.lean) |
| Can a fully funded receipt stay blocked until expiry? | [`Outlook.hard_shortage`](Outlook.lean) |

For the large-balance question, see [`Million.family` and `Million.known_floor`](Million.lean)
and the [signed test results](#signed-comparison-on-v15).

## What goes on the chain?

| Location | Information available |
|---|---|
| [Transaction](../../../src/transaction/wire.rs) | 16 references per input, public fee, policy and proofs. There is no numeric amount band or maximum field on a ring. |
| [Funding trail](../../../src/ledger/trail/mod.rs) | Nodes derive an upper limit for each position. Outputs of a split can inherit the same limit for the entire payment. |
| [Renewal check](../../../src/transaction/expiry.rs) | Take the largest of the 16 limits, convert it at the old period’s price, and round down. This is the renewal’s charge against backing. |
| [Master](../../../src/pool/expiry.rs) | Deduct the sum of those charges from the previous period and credit it to the current period on this strand. Ordinary payments contribute zero to that sum. |
| [Cutoff witness](../../../src/ledger/boundary.rs) | A referenced old position can carry an authenticated eight-byte nominal limit for replay. |

[`Pressure.master_sum`](Pressure.lean) proves the sum for a checked master.
One renewal alone exposes its charge in that sum. Even when many are
combined, a reader with the transactions and referenced history can
recalculate each charge. The master has no per-owner balance. Fees and
the scheduled miner and checkpoint rewards are public.

## A million XAD through twelve renewals

Suppose a payment has 1,500,000 XAD available after its fee. It sends
1,000,000 XAD to one output and 500,000 XAD to another. Both positions
can inherit a 1,500,000 XAD upper limit. Follow the first output through
twelve successful solo renewals with no conversion, no larger decoys,
and the minimum 0.0002 XAD fee per renewal. The other output is left
unrenewed in this example. Each renewal creates a fresh output. This
models repeated self-payment. The [wallet](../../../src/wallet/renewal.rs)
and [console](../../../src/app/renewals.rs) provide a manual renewal command.

| Stage | Owner’s amount in XAD | Upper limit on the next spend in XAD |
|---|---:|---:|
| Initial receipt | 1,000,000.0000 | 1,500,000.0000 |
| After first renewal | 999,999.9998 | 1,499,999.9998 |
| After twelve | 999,999.9976 | 1,499,999.9976 |

[`Million.family`](Million.lean) assumes a known split total, requires
positive change, and checks all twelve closing notices. The same
numerical observations are compatible with any start from 0.0025 through
1,499,999.9999 XAD in that projection. Even a watcher who knows the
entire path and an initial range of 900,000 to 1,100,000 XAD can only
shift that range down by 0.0024 XAD using these fees. The fee equations
preserve all 2,000,000,001 atom choices in that narrower range.

**Source anonymity is separate.** In one catalog, 15 candidates have
limits of 0.6 XAD. A watcher who knows the real amount was at least
1 XAD can identify the remaining source. In another catalog all 16
limits are large enough for that same lower bound. Both give the same
master charge. Passing that filter does not imply 16 equally likely
signers. The catalogs themselves are different public observations.

[`Rollover.paid_iff`](Rollover.lean) generalizes the fee calculation to
any fixed sequence of unreduced solo renewals. A positive final receipt
exists exactly when the starting amount fits the initial upper limit
and exceeds the total fees, subject to the modeled public checks.
[`Rollover.gap_identity`](Rollover.lean) tracks how a larger passive
decoy can widen the difference between the limit and the actual amount.

The million-XAD case assumes the initial private funding, available
records and confirmations. It projects each period to its closing
notice, the ring in use and accumulated scheduled subsidies. It checks
calendar wrap, the carried upper limit and the linked public budgets.
It does not build the intervening blocks, authenticate a chain from
genesis or estimate the likelihood of any amount. The smaller
[genesis example](../README.md#the-16474-values) has a separate
reference-ledger construction.

## What kind of failure is it?

| Situation | What can change |
|---|---|
| Bad draw | With 15 affordable decoys and one oversized decoy of the preferred kind, exactly one of 16 equal-probability draws succeeds when the owner fits. |
| Wallet preference | With 14 affordable peers, one oversized peer and one affordable fallback, the wallet takes all 15 peers. A mixed ring can fit the public checks. |
| Maturity hold | In the checked example the last 0.6 XAD of locked subsidy matures one master later. A previously unaffordable 1.5M charge then fits. |
| Insufficient backing through cutoff | With only 1.2M XAD of possible room, an output carrying a 1.5M limit cannot fit any ring before expiry on that branch. |

The last case can arise from **two outputs of one split**. Return to the
million and half-million receipts. Suppose 2.7M XAD of backing is left.
The first owner to renew uses 1.5M of it, leaving 1.2M. The other
owner cannot renew separately, even though 1.2M exceeds either actual
amount. [`Outlook.first_renewal` and `Outlook.hard_shortage`](Outlook.lean)
give a checked numerical first step and a proof for every burn-free
continuation before the seal. A reorganization can change the parent
state. The example is synthetic and provides no estimate of frequency.

### Exact room in a candidate master

Fix the parent, spend ages, proposed checkpoint payment and height.
For a positive charge the available amount is the smallest of

1. The reconstructed mature ceiling, or zero if reconstruction fails.
2. The remaining previous budget after its subsidy hold.
3. The retained limit after the current balance, this subsidy, this
   checkpoint award, and all scheduled subsidies through the seal.

Subtract other pending charges in this master. All subtractions saturate
at zero. [`additional_gate`](Room.lean) proves the exact equivalence with
the positive [packing test](../../../src/ledger/pools.rs). Zero has a
separate fast path. Other validation conditions still apply.

For a conservative upper bound on **every remaining candidate**, ignore
locks, later awards and future competing renewals. Take the smaller of
the remaining previous budget and the room left after the current balance
and all scheduled subsidies through the cut. [`Outlook.remaining`](Outlook.lean)
proves that this number can only fall as other charges and awards are
accepted. [`Outlook.quiet_release`](Outlook.lean) proves equality after
all holds clear on a continuation with no intervening charges or awards.
The result does not guarantee such a continuation.

### What can the wallet draw?

For any fixed catalog the owner must fit, and 15 other distinct eligible
IDs must fit. The [wallet](../../../src/select.rs) prefers the same kind
of output as the real one. Let `a` and `b` be the counts of preferred
and fallback decoys. Let `s` and `t` be how many in each group fit.
The wallet takes `j = min(15,a)` preferred decoys and `k = 15-j` others.

* A fitting combination exists across both groups if `s+t ≥ 15`.
* The wallet can draw one if `s ≥ j` and `t ≥ k`.
* Given an affordable owner, uniform independent sampling of rank
  subsets in each group gives the exact success fraction below.

```text
choose(s,j) × choose(t,k)
─────────────────────────
choose(a,j) × choose(b,k)
```

A zero denominator means fewer than 15 candidates. An oversized real
position makes every draw fail. [Selection.lean](Selection.lean) proves
the two criteria. [Draws.lean](Draws.lean) enumerates the distinct
rank subsets, proves their count and relates each winning pair to the
solo and room checks. Sampling uniformity is an external assumption.
The [examples](Cases.lean) and [signed Rust cases](../NODE.md#how-often-could-a-ring-exceed-the-remaining-room)
illustrate conditional outcomes. They do not measure live failure rates.

## Why ordinary splits can create trouble later

Repeated ordinary spending adds nothing to the renewal sum. A payment with
two outputs can still give each output the entire group limit. Adding
those two separate limits counts the group twice. A later merger may
use a tighter bound because the [funding trail](../../../src/ledger/trail/network.rs)
checks distinct positions and shared origins.

[Branching.lean](Branching.lean) models arbitrary funded histories with
one or two inputs and one or two outputs. Each input occurrence is
removed before reuse. Let `B` be the sum of the spent positions’ limits,
`U` the new payment group limit and `f` its fee. Widening is the
positive part of `U + f − B`. Tightening is the positive part of
`B − U − f`. Add one copy of `U` for a two-output payment. Across any
such history, summing each contribution once gives

```text
final private value + fees = initial private value
final sum of limits + fees + tightening
    = initial sum of limits + widening + extra copies
```

The sums cover just the positions being followed. Fees leave this set
and go to miners. The extra copies create no extra money. The projection
from the older checked payment model uses its exact funding equation.
It allows the Rust distinct-input solver to tighten the common group
limit, provided that limit covers the funded group and stays under the cap.

### A sharp bound for pure splitting

Start from one receipt with `A` atoms and limit `U`. For binary splits
with fees of at least one atom, no widening, and at least three atoms
per final receipt, `n` leaves require `4n ≤ A+1`. The maximum possible
sum of limits in this model is

```text
k = floor(log2 n)
maximum = n × U − ((k + 2) × n − 2^(k + 1))
```

[Trees.lean](Trees.lean) proves the upper bound and constructs a funded
tree reaching it for every feasible positive `n`. A balanced shape
minimizes the total depth of the leaves. Actual histories may have
larger decoys, tighter constraints or higher fees. The construction
does not guarantee eligible rings or block space.

### How many of the resulting receipts can renew?

[Pressure.lean](Pressure.lean) tracks any subset of renewals, in any
order, across a checked period. A positive total of charges plus all
scheduled subsidies and checkpoint awards has to fit the retained limit.
It must also respect the opening previous budget. The first renewal
window on a strand covers months 17–32. Before subtracting checkpoint
awards its upper bound is 9,113,608.7137 XAD. Later windows with only
the tail subsidy have an upper bound of 18,030,088.7137 XAD. Actual
available backing can be much smaller.

| Modeled splits, no conversion | 16 equal outputs | 32 equal outputs |
|---|---:|---:|
| Root, including one atom per split | 1,000,000.0015 XAD | 1,000,000.0031 XAD |
| Each final receipt | 62,500 XAD | 31,250 XAD |
| Each inherited limit | 1,000,000.0011 XAD | 1,000,000.0026 XAD |
| Sum of separate limits | 16,000,000.0176 XAD | 32,000,000.0832 XAD |

At most **nine of the sixteen** can renew separately in the first
window under these limits. The 32 cannot all renew separately in any
one unreduced window. A schedule attaining nine is not asserted.
These are conditional upper bounds for the constructed split trees.

## Verification and scope

From `research/renewal-inference` run `./verify.sh`. It uses Lean 4.12.0
and the Python standard library, one worker and the two pinned local
references. [Trials.lean](Trials.lean) emits reproducible inputs and
outputs for [check.py](check.py). The parent [replay](../Replay.lean)
checks theorem names, dependencies, and allowed logical axioms against
a fresh environment. See the [verification log](../verification.txt).

### Signed comparison on v15

Run `./Capacity/signed.sh` from the same directory to repeat two signed
checks using the local Rust cache and RandomX library. The script exports
`bcf3f419650356abd3a4d12f89a827f444ba303c` into a temporary directory
inside this project. It includes [two unit tests](probe.rs) and a
[test boundary adapter](probe_boundary.rs) in that export. It does
not edit the working node.

The first test signs the ordinary split and then spends the million-XAD
output back to its owner twelve times. Each step reads the preceding
output and its limit, chooses a 16-member ring, creates and verifies a
fresh transaction, then checks the closing master against a sparse
history. A different key image and debit marker are required every time.
The next boundary reuses the actual closing backing and expired totals.
The second test signs both owners’ renewals in both possible orders.
It checks each independently, attempts to include both, and checks the
remaining transaction again after accepting the first.

The fixtures use synthetic starting funds and old catalogs. They supply
the initial group limits, fill the intervening masters numerically and
use a deterministic work verifier. This tests real signatures, receipts,
pricing and accounting at the selected steps. It does not reconstruct
a continuously mined chain.

The signed runs confirmed 10,414 bytes at all twelve steps and a final
decrypted receipt of 999,999.9976 XAD. The inherited upper limit was
1,499,999.9976 XAD. Both orders in the separate 2.7M XAD scenario
produced identical first-master accounting bytes. After the first
confirmation the other payment still passed transaction verification.
The ledger rejected it with `insufficient private renewal room`.
The two experiments use different starting budgets. The Rust case
checks the competing renewals near the beginning of a window. The
corresponding Lean example starts after the subsidy holds clear.

The [saved rows](signed.txt) contain only fixture numbers. Each
`HORIZON` row records the zero-based renewal number,
height, old backing, charge, closing backing, new upper limit, decrypted
amount and signed bytes. Each `SIBLINGS` row gives the two original
amounts in attempted order, then the charge and remaining backing.
Monetary quantities use atoms.

The proofs separate checked arithmetic from confidentiality. They
assume the stated funding equations, distinct genuine spending,
authenticated records and appropriate aggregate and maturity inputs.
They do not certify the Rust implementation, hiding of the proofs,
unconditional inflation prevention after cryptographic failure,
or universal renewal availability.
