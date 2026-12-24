# Payment maturity from ten confirmations

## Rule

For a payment created in master F, the first confirmation is F itself.
A spending ticket needs nine more distinct masters that depend on F.
Each may be a later master on F's strand or a master on any other strand
that references F directly or through other masters. Each counts once,
regardless of difficulty or how many paths reach it.

Follow parent and side links backwards from the spending ticket's eight
committed tips. Only retained masters in that history can supply new
confirmations. The spending master itself contributes zero. A master on
a different strand that has no dependency on F also contributes zero.

For example, F plus four later local masters and five side confirmations
make ten. F plus eight other masters make nine, even at high difficulty.
With local confirmations alone, a payment in master 1 is eligible in
master 11. The count guarantees neither a fixed time in seconds nor a
specific probability of surviving a reorganization.

## Enforcing the rule

The [signed master](../block.rs) carries a minimum payment age `a` between
1 and 10. The high four bits of the final allocation byte encode `10 − a`.
The low four bits continue to encode reward slots. The encoding is
unchanged. A block that used the earlier difficulty-weighted rule to
release a payment with fewer than ten confirmations is now invalid.

At local height h, the newest eligible payment height is `h − a`.
The first height in a period uses age ten. Each subsequent height inherits
`min(10, previous age + 1)`. The newest eligible height therefore cannot
move backwards. A miner can advance it to a younger payment height
in the current period after checking that every newly released payment
height has ten confirmations. Empty heights require no proof.

All 16 input ring members follow the same eligibility check. This covers
payments made from renewal receipts, change and swap settlements. The
60-height reward lock, swap deadlines, expiry and the ten-height minimum
for old-period batch inputs remain in force. A payment must also have
sufficient eligible decoys.

The wallet and relay use the local tips as a preview. The command
`sides STRAND HEIGHT` reports the total including local confirmations,
the required ten and the minimum payment age for the next local master.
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

At most nine younger local heights need checking. Each strand contains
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
real signed masters and transactions. They cover the ten-confirmation
threshold, stale tickets, overlapping paths, side forks, partial and
complete histories, pruning and local snapshot restoration. The
[signed batch test](../transaction/renewal/tests.rs) starts at a sparse
synthetic boundary, prunes a 64-member renewal and attempts a payment
from that receipt in the following local master.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 CARGO_NET_OFFLINE=true
cargo test --release --locked --offline --all-targets --all-features -- \
  --include-ignored --skip benchmark --skip generate_radix_parameters --test-threads=2
```
