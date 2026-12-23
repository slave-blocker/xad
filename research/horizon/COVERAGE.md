# How much of a paired source pool remains unknown?

A high participation requirement has a second effect besides availability.
The imported old-receipt fixture creates m split rewards. Each split creates
two one-use receipts whose gross values sum to 165 cents. Each receipt
contains at least one cent. Before any settlement, the sum of all 2m
eligible gross amounts is known. Publishing the aggregate for every
receipt would reveal no new number at discovery.

Consider just the count n of distinct receipts being renewed. Allow
any selection of that size and ignore further constraints from the
specific public rings. This gives a conservative outer interval for
a specific fixture and an exact result for the count-only model.

## Tight interval

Let p be the value of each pair, a the minimum receipt, with p ≥ 2a.
Let d pairs contribute both receipts and s pairs contribute just one.
Then 2d+s=n and d+s ≤ m. Consequently s ≤ min(n, 2m−n). This maximum
has the parity of n and is attained by choosing one receipt per pair
before taking any second receipt.

For given s, the attainable totals are all integers from dp+sa to
dp+s(p−a). Complete pairs contribute their full value. Every selected
singleton can take any value in [a,p−a], with its unselected sibling
taking the complement. Sum intervals have no gaps by the slack
distribution argument in [PRIVACY.md](PRIVACY.md). These intervals have
the same center np/2 and nest as s increases. With b=min(n, 2m−n)
the exact count-only set is therefore

    [(n−b)p/2 + ba, (n−b)p/2 + b(p−a)].

It contains b(p−2a)+1 integer totals. This count grows until half the
population is renewed, then shrinks to one. The argument does not use a
cryptographic assumption. It gives no probability distribution on totals.

For a uniformly sampled subset of n receipts, the number of ways to
have exactly s single pairs is

    binom(m,s) 2^s binom(m−s,(n−s)/2)

for feasible s, and zero otherwise. Counting the probability of one
selected member per pair gives E[s]=n(2m−n)/(2m−1). Uniform sampling
is appropriate for the fixture's random prefix, not a selection rule
that can be enforced against a miner.

## Examples and scope

* In a 50-of-64 trial at least 18 pairs are complete. At most 14 pairs
  contribute uncertain subtotals. The count-only gross total is between
  29.84 and 52.66 XAD inclusive, in steps of 0.01 XAD.
* In a 1,000-of-1,024 trial at least 488 pairs are complete. At most 24
  pairs contribute uncertain subtotals. The interval is 805.44 through
  844.56 XAD, again on the cent grid.
* At 1,024 of 1,024, the total is exactly 844.80 XAD. This is predictable
  before the first payment, conditional on that complete membership.
  A wallet can still be uncertain about individual amounts.

The range of the gross aggregate and individual privacy are different
questions. A known grand total tells nothing about how a single complete
pair was split beyond the constraints already assumed. In contrast, a
published subset that adds one remaining singleton to otherwise known
amounts can determine it. Actual source histories need not consist of
pairs, and public constraints or hidden eligibility can narrow the example
intervals. Public fixed fees simply translate the bounds on net credit.

Run `python3 -B research/horizon/coverage.py` to enumerate 288 small
populations and sample sizes across several positive minima. For each
case it checks attainable sums, multiplicities and means against exact
combinatorial formulas, then emits the [fixture table](results/coverage.csv).
