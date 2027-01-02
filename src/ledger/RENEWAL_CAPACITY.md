# Renewal capacity in the v19 experiment

**A funded solo renewal cannot be refused for lack of public retention
room.** This includes the case where every eligible receipt requests
renewal. Each strand still enforces the same live cap, scheduled miner
subsidies, prover limits, maturity and expiry. A cutoff can now reduce
the value of all surviving receipts, including recent payments, mining
rewards, prover awards and renewals.

Use a fresh isolated chain with disposable funds. The default build
continues to use [v18](LIVE_SUPPLY.md).

```sh
cargo run --release --locked --offline --features renewal-v19 -- shell
```

With the [local prover toolchain](../../zerosync/README.md), use
`XAD_RENEWAL_V19=1 bash zerosync/run.sh shell`. All participants must
select the same rules. The experiment has separate master format bits
(`0x78`), boundary domains, snapshot tags, compact pins, console
directory and ZeroSync packet and guest IDs. There is no migration
of a v18 snapshot or proof. Keep backups and pending swaps separate.

## What is guaranteed

The input must be an unspent, mature ordinary receipt in the preceding
period. It must cover the selected fee and leave a positive output.
The ring must contain 16 eligible distinct positions. The owner signs
alone. The public retention test accepts any otherwise valid batch of
such spends at the same parent, including alongside an admissible
prover award. The test does not depend on the ordering of those spends.

**Confirmation still requires block space and a willing miner.** No
finite block size can clear arbitrary demand arriving just before a
cut. A partition or reorganization can also prevent confirmation.
Use `coins` to check the deadline and renew early. A two-atom fee can
turn a three-atom receipt into one atom. The resulting output is real
and can be spent with other funds in the current period. It cannot
pay for another solo renewal by itself.

## Why the room check passes

Use whole atoms on one strand. Write C for the live cap, K for the
largest opening after a cut and R for the next period's reserve.

| Quantity | Atoms |
|---|---:|
| C | 184,467,440,737 |
| 345,600 tail subsidies | 2,073,600,000 |
| One maximum combined prover award | 19,353,600 |
| R | 2,092,953,600 |
| K = C − R | 182,374,487,137 |

The first 691,200 miner subsidies alone total 182,476,800,000 atoms.
If every receipt survives the first cut, this already exceeds K by
102,312,863 atoms. A more precise payment proof alone cannot remove
that deficit. With perpetual positive issuance, a finite cap and no
expiry of renewed money, preserving every atom forever is impossible.

Let A be the upper bound on the opening stock. Let I include issuance
through the candidate master, including its validated prover reward.
Let D be the remaining scheduled miner rewards through the cut.
The [ledger](pools.rs) maintains

```text
A + I + D ≤ C.
```

Before the first cut the reserve covers the entire initial mining
schedule. Each later period starts with A ≤ K, leaving R available.
A subsidy transfers the same number of atoms from D to I. Prover
awards must fit the unreserved balance. Fees transfer existing money.

Let H bound cumulative renewals, L be the amount still locked in the
old opening, and U the new batch ceiling. The existing update gives

```text
H' = min(H + U, A − L)
I + H' + D ≤ I + A + D ≤ C.
```

This is the v19 active retention check. Before signing, the possible
increase from the ring is at most A − L − H, which already fits.
Even if H reaches A, further genuine spends can increase the lower
bound without raising H. The actual cumulative debit of distinct mature
funded receipts is bounded by both H + U and A − L. Its public minimum
cannot exceed that debit. A large decoy, prior ceiling or shared source
therefore cannot by itself prevent this update. The existing optional
limit proof remains verifiable. The normal v19 quote needs no extra
attachment to pass capacity.

## What a receipt is worth

At the last eligible height the ledger processes renewals first.
Unrenewed old backing expires. Let B be the actual surviving nominal
backing and U its public upper bound, including issuance. Define

```text
d = max(0, U − K)
N = 345,600 × 8,448 = 2,919,628,800
P = 3
J = K − P × N = 173,615,600,737
q(x) = floor((J × x + P × d) / (J + d)).
```

The [wallet and validator](../amount.rs) use q once on each surviving
receipt when converting to the next period's units. With d = 0 every
receipt keeps its amount. With d positive the first three atoms are
protected and the excess rounds down. At the maximum possible d, a
receipt of 1, 2, 3 or 4 atoms becomes 1, 2, 3 or 3 atoms respectively.
The largest proportional reduction on the part above three atoms is
about 1.1912% per cut, plus less than one atom of rounding per output.
Repeated conversions can compound. A higher voluntary fee can require
a larger receipt.

The [reference encoding](../transaction/references.rs) provides
8,448 positions per height. A 32 MiB master and the enforced minimum
of 4,096 proof bytes per payment output allow at most 8,192 payment
outputs, plus the reserved reward positions. Thus at most N receipts
can survive one cut. The numerator and denominator use the same
public constants for everyone. No owner has to disclose an amount,
return online at the cut or coordinate with another owner.

### Proof of the conversion bound

For every nonnegative x, q(x) ≤ x because P × d < J + d.
For x ≤ P the numerator is at least x × (J + d), so q(x) = x.
For x ≥ P it is at least P × (J + d), so q(x) ≥ P. Every receipt
originally large enough to pay the two-atom minimum remains large
enough after conversion. No receipt gains value.

Let n ≤ N be the number of unspent surviving receipts and S their
nominal sum. Given funded credits, S ≤ B ≤ U ≤ K + d. Summing the
individual quotient inequalities gives

```text
(J + d) × Σ q(x) ≤ J × S + n × P × d
                 ≤ J × (K + d) + N × P × d
                 = (J + d) × K.
```

Thus Σ q(x) ≤ min(S, K). The next public backing interval applies
min(value, K) to both endpoints of the nominal interval. It contains
min(B, K), which covers all converted claims. The next stock plus R
fits C, closing the induction. This argument applies separately to
every strand and through the rotating height labels.

The actual backing retired is max(0, B − K). The public d is an
upper bound on that retirement. Individually converted receipts can
sum to less than the resulting backing. This difference has no owner,
cannot fund a new receipt by itself and expires with the old pool.
Loose public ceilings can therefore cost owners value even when
the exact total would fit. Splitting value into small outputs can
change who bears that cost. The bound covers all splits up to N.

### What validators check

The [serial verifier](../transaction/fail_stop/funding/compact.rs),
[detached funding check](../transaction/fail_stop/funding.rs) and
[range proof](../crypto/amounts.rs) bind the public offset in the
remainder equation. For a selected nominal amount x and gross renewal
y they require the equivalent of

```text
0 ≤ J × x + P × d − (J + d) × y < J + d.
```

The offset is public. It does not change the secret masks. With
amounts at most C, even the sum of both products, offset and remainder
is below 2^78. This leaves the same integer interpretation of the
bounded scalar equation as in the [v18 argument](CONSERVATION.md).

For two siblings of total T, the joint ceiling includes the offset
twice. The [shared calculation](../pool/splits.rs) also caps the result
by T and twice the single-slot bound. The [funding trail](trail/mod.rs)
inverts the same equation when checking how much nominal funding is
needed. The amount checks depend on the existing payment proof and
source assumptions. The public stock cap uses only integer arithmetic.

The opening commitment records the nominal amount before the private
loss. Subtracting subsequent converted debits gives the nominal residual.
It does not open the capped balance or prove a sum of rounded receipts.
The pinned replay computes d from the actual parent and signs the
result into the boundary. The [retained-only audit](live.rs) may have
a wider opening and gives only an upper bound on d. The
[ZeroSync replay](../zerosync/protocol/money.rs) independently reproduces
the public transition. Neither audit supplies missing payment bodies.

## Measurements

The local experiment repeated the [v18 synthetic workload](../../BENCHMARKS.md#renewal-capacity)
on a single strand, seed 202701, two ordinary split payments per
eligible height, steady arrivals and two-atom renewals. The following
run assumes sufficient service capacity and no prover awards. Every
eligible receipt requests renewal. The last column compares the sum
of individual balances immediately before and after the conversion.

| Month | Requested | Accepted | Largest batch | Value removed from receipts |
|---:|---:|---:|---:|---:|
| 32 | 6,220,680 | 6,220,680 | 19 | 0.0612% |
| 48 | 12,441,190 | 12,441,190 | 37 | 1.1848% |
| 64 | 18,661,350 | 18,661,350 | 55 | 1.1884% |
| 80 | 24,870,436 | 24,870,436 | 72 | 1.1867% |

Across these 62,193,656 requests there were zero public capacity
refusals. At month 32 the v18 comparison refused 697,431. In the
v19 run the first conversion cost 11,160.7883 XAD across the strand.
At 90% participation the exact total would have fit, yet the loose
upper bound triggered a conversion costing 10,602.1603 XAD. At 80%
there was no conversion through month 64.

With a modeled limit of 20 renewals per master, 5,530,390 requests
were still waiting at month 48. A separate simulation reserving entire
award heights for prover settlements left 111 requests queued over
three cutoffs. Neither workload had a refusal from the monetary check.
These rates depend on the assumptions. The simulator applies the
public replay per master and tracks receipts individually. It does
not execute signatures for every request, measure byte packing, model
fee competition or establish a real-world confirmation rate.

The local archive under `research/renewal-v19/` contains the Lean
arithmetic proof, native tests, workload scripts and raw results.
The signed tests use sparse parents and simulated ticket work.
The arithmetic proof assumes valid funding, count bounds and correct
integer inputs. It does not formally verify the Rust implementation,
cryptographic soundness, the full network or transaction inclusion.
Both guest images were rebuilt and checked against their pins. A new
recursive v19 receipt has yet to be generated and settled.
