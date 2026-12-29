# Live supply across history cuts

The [retained verifier](live.rs) reconstructs the exact public backing on
one strand from its surviving masters. The amount includes immature funds
and any rounding residue in public pools. It can exceed the sum of amounts
currently spendable by wallets.

## Conservation

Let a period contain 345,600 masters. Let `L` be the [retained limit](../amount.rs).
Use integer atoms throughout. Let `A` be the previous period's balance at
its close, `M` the gross amount transferred out of that balance by solo
renewals and ferries during the next period, and `R` the sum of miner subsidies and
[settled prover payments](../../zerosync/PAID.md) in the next period.
Let `B` count atoms burned by registrations in that period, one per seat.
The default reserve includes the next period of tail subsidies plus
room for one maximum-span prover payment.

At genesis both pools are zero. Within each period, after any prefix with
gross transfers `m`, subsidies `r` and registration burns `b`, the pools contain

```text
previous = A - m
current  = r + m - b
```

Each master consumes the entire current carry and deducts its migration
from the previous pool. It credits the sum plus issuance less the burn.
The signed [master pool](../pool/mod.rs) commits to the burn in bits 2–30
of its layout word. Validators count seats in the registration transactions
and check that the burn matches. The miner gets the subsidy plus signed
fees less this burn. Settlement bids come from the old receipts and appear
exactly once in the miner's reward. Neither pool may become negative.

At the last master of the period, include its transfers, subsidy and burn first.
The previous pool expires. The public reduction and closing stock are

```text
expired   = A - M
reduction = max(0, R + M - B - L)
closing   = A + R - expired - reduction - B
          = min(L, R + M - B)
```

The opening balance cancels. The closing stock becomes the next previous
pool and the current pool starts at zero. This proves the same invariant
at every subsequent cut. The first period ends without a cut and its
subsidies fit below the limit. The first actual cut includes the last
26.4000 XAD miner subsidy. Subsequent miner subsidies are 0.6000 XAD
per master. A qualifying checkpoint earns a separate prover payment.

The retained history contains at most one completed period and a partial
successor. Only the completed period can import from discarded history.
Thus, at any tip, the sum of the two live pools equals

```text
retained subsidies + gross imports from outside the window
    - retained registration burns - retained cut reduction
```

Before the first cut both imports and reduction are zero. The identity
uses no count of previous cuts, cumulative issuance or historical losses.
`Supply.issued` counts subsidies in retained masters, including
`Supply.prover_issued` for the prover portion. `Supply.burned` counts
registrations in the same window. The boundary stores the burn totals
of the two periods involved in its cut so replay can check the opening
and closing balances. `expired` and `reduced` describe the latest cut.

## Bounded positions in version 8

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
transaction signs that 32-byte identifier, and renewal directories and
swap offers bind it too. An old signature therefore refers to a different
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
at `L` and must cover at least the preceding period’s miner subsidies
less that period’s registration burns. `LiveSupply.opening_floor` shows
the gross subsidy floor before this adjustment.
A quiet period can have zero imports, since its coinbases supply all 16
outputs. At offset `t` with minimum local
ages `p` for payments and `r` for rewards, if `t ≤ min(p, r)` then
all fees must come from the older pool. A [public renewal](../transaction/expiry.rs)
can pay its fee directly in the first master. A [ferry](../transaction/renewal.rs)
also needs earlier paid registrations funded from current-period receipts.

Each signed payment slave summary uses its allocation byte to count solo
renewals. It remains zero for slaves without one. A batch still occupies
a slave with one transaction and 64 key images. With `s` solos and `f`
ferries, the miner must receive at least `2s + 128f` atoms in fees and
gross migration must leave at least `s + f` atoms after those minimums.
Before current outputs can mature, even the actual fees must leave that
remainder. Full validation checks each signed renewal fee, the positive
remainder of each disclosure and the exact sum against the old pool.
The public verifier releases payment and reward holds separately, once per newly
eligible height.
Use `PoolLedger::apply_master` to replay the master pool with both ages,
burns and prover rewards.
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

For example, consider the same retained gross imports of `M` atoms with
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

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --locked --offline --release --lib ledger::live::tests
cargo test --locked --offline --release --lib only_a_contradictory_history_accepts_the_wallet_report
cargo test --locked --offline --release --lib quiet_strand_reaches_maturity_after_cut_without_a_batch
```

The [integer tests](live/tests.rs) stream synthetic public statements
through real period lengths, compare against genesis replay, and check that
one full rotation returns an identical pool state for repeating inputs.
The rotation test begins from a synthetic opening. The extreme amounts
test accounting limits without assuming wallets can form all the required
rings. The [signed history test](trail/tests.rs)
uses a test work engine and real payment blocks through height 61, checks
the replay, prunes local payment bodies and restores a pinned snapshot.
The [quiet strand test](../node/funding/tests.rs) starts at a synthetic
first cut with zero imports. It accepts 60 signed coinbase-only blocks
using a simulated ticket digest, then spends a matured reward at block 61.

The [fork tests](../node/choice.rs) compare short signed branches and
exercise rejection of a peer with a missing parent. The [renewal tests](../transaction/RENEWALS.md)
check paid seat registration and settlement after the internal coordinate
wraps, using a synthetic opening. These tests do not simulate a full network of eight
strands mining through multiple cuts.
