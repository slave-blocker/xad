# Payment and reward confirmations

## Rule

For an output created in master F, the first confirmation is F itself.
A spending ticket needs nine more distinct masters that depend on F for
a payment, or 59 more for a miner or prover reward.
Each may be a later master on F's strand or a master on any other strand
that references F directly or through other masters. Each counts once,
regardless of difficulty or how many paths reach it.

Follow parent and side links backwards from the spending ticket's eight
committed tips. Only retained masters in that history can supply new
confirmations. The spending master itself contributes zero. A master on
a different strand that has no dependency on F also contributes zero.

For example, F plus four later local masters and five side confirmations
make ten. F plus eight other masters make nine, even at high difficulty.
With local confirmations alone, a payment in the first master after
rollover is eligible in the eleventh master and the reward in the 61st.
With 59 side confirmations both can qualify in the second master.
The count guarantees neither a fixed time in seconds nor a
specific probability of surviving a reorganization.

## Enforcing the rule

The [signed master](../block.rs) commits to two minimum local ages.
The high four bits of the final allocation byte encode `10 − payment age`.
The low four bits continue to encode reward slots. The coinbase has no
payments, so its previously zero payment count byte encodes
`60 − reward age`. The two fields add no bytes. A zero advance preserves
the original local lock. Difficulty cannot shorten either lock.

An age of `a` permits sources at least `a` local masters back in retained
order. Every master inherits `min(target, previous age + 1)` for each
class, including the first master of a new period. A ticket can lower
the age to release additional sources once they reach the target. The
minimum is one. The [boundary seal](../ledger/LIVE_SUPPLY.md) records
both closing ages so replay preserves releases across a cut.

This changes consensus at rollover. Upgrade participating nodes together.
Older nodes interpret the opening reward byte differently and can reject
the same master. The master and seal sizes are unchanged.

All 16 input ring members follow the same eligibility check. This covers
payments made from renewal receipts, change and swap settlements. Only
the first 60 heights after genesis prohibit payments during bootstrap.
Prior-period sources are eligible only for renewal. For example, a payment
from the final master reaches maturity with nine dependent side
confirmations. It can renew publicly in the first master of the next
period if the other 15 ring references also qualify. Ferry registration
requires a current-period fee payment. Only a later master can redeem
that seat. All four ferry rings must qualify. The new receipts start
their own counts in the master that confirms the renewal. Swap deadlines
and expiry remain unchanged.

The wallet and relay use the local tips as a preview. The command
`sides STRAND HEIGHT` reports the total including local confirmations,
both targets and both minimum local ages for the next local master.
A miner filters pending payments again against the actual ticket.
A fork that removes confirmations before inclusion can make a pending
payment unavailable. An accepted spend commits to its confirming ancestors.

## Counting each master once

In [ConfirmationIndex](maturity.rs) each master has eight ranks, one per
strand. Rank zero denotes the absence of a retained ancestor. Since every
master references its predecessor, its ancestors on one strand form a
prefix. The union of the eight parents' prefixes ends at their componentwise
maximum. Including the master itself advances its own component by one.
This gives the exact transitive ancestry by induction in dependency order.

For an output on strand s at rank r, the predicate `reached[s] ≥ r` is
monotone along each strand. Restrict each strand to the prefix committed
by the spending ticket. Binary search gives the first master in that
prefix that reaches the output's master. Count the masters from there
through the end of the prefix. The eight strands are disjoint, so adding
these counts includes each qualifying master exactly once.

Every master has a coinbase. Binary search finds the youngest qualifying
reward among the preceding 59 masters because confirming any master also
confirms its predecessors. Payments can be sparse, so the node inspects
at most nine younger local heights for them. Each strand contains
at most 691,200 masters during a transition. The index stores eight
32-bit ranks per master. That is 32 bytes of fields per master, up to
168.75 MiB across eight full windows before spare vector capacity,
temporary copies and container overhead. This is a calculation of field
sizes. The index is local and rebuilt after cuts and snapshot restoration.
Fork replacement truncates detached suffixes and indexes incoming masters
in dependency order.

## Replay and limits

A standalone strand cannot authenticate fresh claims of side confirmations.
`Replay::verify` rejects a new early release without that context.
`Replay::verify_against` takes an independently validated node and checks
the exact parent and ticket dependencies. The network audit also checks
the confirmations before revalidating full transaction bodies. A public
integer supply audit checks the timing of declared holds separately from
validation of the confirmations authorizing their release.

If an independent strand has discarded ancestors, they cannot support a
fresh claim. A previously validated release can survive a local restart
through the separately pinned snapshot manifest. Its side digest binds
the exact signed masters whose confirming history is no longer available.
A pin from the difficulty-weighted version cannot certify these releases.
A fresh audit without enough history fails closed. This can prevent
independent revalidation of a delayed block after a large disparity in
strand progress. It does not provide a trustless proof of discarded history.

## Local checks

The [node tests](maturity/tests.rs) use a simulated ticket digest with
real signed masters and transactions. They cover confirmation thresholds,
stale tickets, overlapping paths, side forks, partial and complete
histories, pruning and local snapshot restoration. A sparse rollover test
checks the final payment and reward at nine and 59 side confirmations
respectively, and rejects tickets one confirmation short. Another spends
the first split reward in the second local master with 59 side
confirmations and no renewal batch. The [wallet checks](../wallet/scan.rs)
exercise the release of several split rewards at once. The
[signed batch test](../transaction/renewal/tests.rs) starts at a sparse
synthetic boundary, prunes a 64-member renewal and attempts a payment
from that receipt in the following local master.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 CARGO_NET_OFFLINE=true
cargo test --release --locked --offline --all-targets --all-features -- \
  --include-ignored --skip benchmark --skip generate_radix_parameters --test-threads=2
```
