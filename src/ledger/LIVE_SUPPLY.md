# Live supply across history cuts

The [retained verifier](live.rs) reconstructs public backing on one
strand from its surviving masters. This includes immature funds, rounding
residue and the slack in private renewal reservations. The two budgets
do not measure private balances in their respective periods.

## Conservation

Let a period contain 345,600 masters. Use integer atoms throughout.
Let `A` be the previous closing budget and `L` the [retained limit](../amount.rs).
Let `M` be the sum of [renewal reservations](../transaction/RENEWALS.md)
in this period. Let `R` be the sum of miner subsidies and [settled prover
payments](../../zerosync/PAID.md) in this period. The default reserve
includes the next period of tail subsidies plus room for one maximum-span
prover payment.

At genesis both budgets are zero. Within each period, after any prefix
with reservations `m` and subsidies `r`, the public budgets are

```text
previous = A − m
current  = r + m
```

Each master debits the entire current carry and the sum of the new
reservations. It credits the sum plus issuance. The signed [master pool](../pool/mod.rs)
stores a reservation flag in the high bit of the created field. The
flag must be set exactly when a deduction names the previous period.
The signed renewal count, the full payments and the pruned trail must
agree with it. Replaying a signed pool independently checks the flag
against the deduction even when the body is unavailable.

The layout word contains only the numeric format bit and a deduction count
of zero, one or two. The miner receives the scheduled subsidy plus the
exact validated fees. Neither budget may become negative.

At the last master, include its reservations and subsidy first.
At a cut the previous budget expires. Public losses and closing stock are

```text
expired   = A − M
reduction = max(0, R + M − L)
closing   = A + R − expired − reduction
          = min(L, R + M)
```

The first period ends without a cut and its subsidies fit below the limit.
The first actual cut includes the last 26.4000 XAD miner subsidy.
Subsequent miner subsidies are 0.6000 XAD per master. A qualifying
checkpoint earns a separate prover payment.

Once a private reservation enters the current period, each subsequent
master must leave enough room for the remaining scheduled miner subsidies
through the cut. In such a period the reduction is zero. This prevents
the node from computing a conversion ratio from uncertain private
principal. It can also prevent a funded owner from renewing.

The closing stock becomes the next previous budget. The current budget
resets to zero. At most one completed period and a partial successor
survive. Only the completed period can import from discarded history.

```text
live backing = retained subsidies + reservations imported from discarded history
             − retained cut reduction
```

Before the first cut both imports and reduction are zero. The identity
needs no lifetime issuance or historical losses. `Supply.issued` counts
retained subsidies including `Supply.prover_issued`. The fields `expired`
and `reduced` describe the latest cut. The [conservation argument](CONSERVATION.md)
explains when these public totals bound private receipts.

## Bounded positions

Let `N = 345,600` and `H = 2N = 691,200`. Genesis is always zero.
Each subsequent block has a public number in `1..=H`. Accepted history
contains fewer than H masters, so a retained number has at most one match.
A candidate may temporarily complete the window before the cut.

The [block encoding](../protocol.rs) uses a 32-bit number followed by a
32-bit phase, both little endian. The internal coordinate used by
`height()` and output IDs is `phase × H + number`. Only coordinates
1 through 7N are legal. The console and `number()` show the public number.

| Internal coordinates | Public numbers | Phase | Subsidy per master |
| --- | --- | ---: | ---: |
| 1 through 2N | 1 through H | 0 | 26.4000 XAD |
| 2N + 1 through 3N | 1 through N | 1 | 0.6000 XAD |
| 3N + 1 through 4N | N + 1 through H | 1 | 0.6000 XAD |
| 4N + 1 through 6N | 1 through H | 2 | 0.6000 XAD |
| 6N + 1 through 7N | 1 through N | 3 | 0.6000 XAD |

After 7N the coordinate returns to 3N + 1. This subtracts 4N, exactly
two public number cycles. The initial reward and first 60 bootstrap
masters are unreachable from the loop. The scale slots advance from 0
to 5, then repeat 2 through 5. There is no stored lap count.

Immediately after that wrap, the older retained period still holds its
original IDs in 6N + 1 through 7N. For age and pool arithmetic only,
subtract 4N from those positions. Their closing pool can be debited only
under its canonical accounting label 3N. The labels 3N and 7N cannot
fund two separate deductions. The following cut removes the old IDs.

The sealed parent immediately before a period identifies it. Each
transaction signs that 32-byte identifier, and swap offers bind it too. An old signature therefore refers to a different
period when the same coordinates recur, assuming the usual integrity of
hashes and signatures. Fork choice locates actual common block IDs,
orders entries from the retained parent and compares work on the two
suffixes. Even an entire temporary window on eight strands has at most
`8 × H × (2^64 − 1)` work, which fits in 128 bits.

The [difficulty window](../difficulty.rs) compares timestamps modulo
2^48 seconds. It requires the samples to span less than half that cycle.
The isolated relay uses a separate monotonic millisecond clock for
five-second template rounds and pending deadlines. Neither clock counts
chain cuts. Changes to the tip still trigger fresh checks of pending
payments, including their expiry period.

## How much prior backing was necessary?

The first opening at height 345,600 includes all initial miner subsidies
through that height and any prover payments. Later openings are capped
at `L` and must cover at least the preceding period’s miner subsidies.
`LiveSupply.opening_floor` records that minimum. A quiet period can have
zero imports. At offset `t` with minimum local ages `p` for payments and
`r` for rewards, if `t ≤ min(p, r)`, all fees must come from the older
period. A [renewal](../transaction/expiry.rs) can pay its own fee
directly in the first master.

Each signed payment slave summary counts renewals. For `s` renewals,
fees must cover at least `2s` atoms and the older reservation must
cover at least `3s` atoms. Before any current output can mature, the
reservation must cover the actual fees plus at least `s` atoms.
Full validation recomputes each reservation from its 16 authenticated
positions and verifies the positive credit and exact signed fee.

The verifier releases payment and reward holds separately, once per
newly eligible height. Use `PoolLedger::apply_master` to replay signed
masters with both ages, the reservation flag and prover rewards.
[Confirmation counting](../node/MATURITY.md) separately checks that the
ticket commits to 10 distinct confirmations for payments and 60 for
rewards. Local and side confirmations count equally.

The [boundary](boundary.rs) pins both closing ages in the high bits
of its height field without extra bytes. Each age can increase by at
most one per local master, including at rollover. An earlier release
may already have funded a payment and cannot be locked again.

The verifier checks every import prefix. At offset `t`, the signed
reward age `r` leaves `max(0, r − t)` rewards locked in the previous
pool. For example, at offset one the default age of 60 leaves 59 old
rewards locked. An age of one releases them all. For a reduction
`d`, a slot of value `x` retains `floor(x × L / (L + d))` atoms. Rounding
applies to each output individually. The retained payment trail uses
the actual signed split and reward, including fees.

Where old headers are unavailable, split the subsidy alone into each
possible count from 1 through 16. Sum the converted slots separately for
each count and use the smallest sum as a lower bound per locked reward.
For any fixed count, adding fees can only increase or preserve each slot.
With no reduction every split gives exactly the subsidy. Immature payments
and actual fees can require additional backing.

Even the largest permitted reduction must leave room for the imports
and these locked subsidies. A reduction can only have occurred at an
opening equal to `L`. Every smaller opening owes the full subsidies. Hence
the reported lower bound is the largest prefix sum of imports plus locked
full subsidies, capped at the opening limit after the feasibility check.
With a validated boundary, the [integer ledger](pools.rs) additionally
checks the actual opening balance and reduction at every deduction.

## What a new node can verify

- `LiveSupply::from_masters` checks a complete ordered window for a specified
  strand and tip. `Replay::audit_live_supply` runs this check on received
  masters without consulting the sender's boundary. Both use a fixed amount
  of working memory. Neither installs state.
- `Ledger::audit_live_supply` compares the result with every stored pool,
  the last reduction and the live total. Snapshot restoration and full
  replay include this check. On a normal cut both periods are available.
  The node rebuilds the outgoing period, checks it against its seal, and
  reconciles exact expiry and reduction before discarding anything.
- [Full replay](replay.rs) checks work, signatures, slave bodies, transaction
  proofs, spends and old ring witnesses. An independently validated parent
  binds the opening. A parent supplied solely by the same sender gives a
  conditional result about the suffix.

For example, consider the same retained reservations imported of `M` atoms with
opening balances of `M`, `M + 1` and `M - 1`. Assume the first two meet all
prefix obligations. They expire zero and one atom respectively and give
identical live stock. The third is overdrawn. The retained monetary
statements alone cannot tell which opening was real. This example compares
integer statements only. The authenticated parent identifiers can differ.
Proving the actual origin of the old credits without an independent parent
would require further evidence of the discarded transitions' validity.
A live supply calculation alone cannot certify that history or prove the
backing of individual confidential receipts.

## Reproduce locally

Restore the [local tests](../../README.md#local-tests-and-research) first.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --locked --offline --release --lib ledger::live::tests
cargo test --locked --offline --release --lib only_a_contradictory_history_accepts_the_wallet_report
cargo test --locked --offline --release --lib solo_renewal_needs_only_one_wallet_and_an_ordinary_block_after_wrap
```

The integer tests compare public statements through
real period lengths against replay from genesis. Some fixtures use
synthetic numeric transfers to exercise reductions and accounting limits.
They do not represent signed v15 transaction histories. The signed tests
use synthetic parents, validate actual renewal proofs and exercise cutoff
recovery. They do not simulate eight strands mining through multiple cuts.
