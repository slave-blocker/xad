# Public accounting with correlated possibilities

[Main findings and limits](README.md) · [Verification log](verification.txt) ·
[Signed experiment](prototype/README.md) · [Availability bound](PRECISION.md)

## One alternative to a secret balance

Replace a single running reservation with a public set of possibilities.
Each row contains two possible balances at the branch tip and whatever
records are needed to continue that particular interpretation. Nobody
marks which row is real. A singleton, tight interval or later join can
reveal a private amount. The set itself is entirely replayable.

[ReplaySets.lean](ReplaySets.lean) separates three jobs.

1. For each parent row, derive a list of possible gross debits and
   successor records from a common public event. Include the actual
   interpretation. For example, two positive sibling outputs share
   their ordinary payment's input value less its fee. Distinct,
   previously unspent old slots selected at renewal must respect that
   constraint, all previous selections, the old conversion and their
   individual fees. The new receipt is gross less fee. An ordinary
   transfer contributes zero migration. Keep the public serial check
   and existing ordinary payment validation.
2. Run `audit` on **all** resulting rows. Reject an empty set. Require
   each row to pass the [pinned integer transition](../serial-conservation/Xad/Public.lean),
   the exact miner payout and the same aggregate reduction. For each
   state (P,Q), debit d from P and carry Q in full. Require d ≤ P and
   fees ≤ Q+d. Credit Q+d+subsidy+earned award. Check legal height,
   both reserve tests, entitlement equality and the award range.
   Keep the individual fee, age, maturity, ring, payment, serial and
   reward-output checks as separate obligations. They are **not**
   implemented by this numerical function.
3. At a seal expire P−d and keep the clipped closing gross as old
   backing. Reset current to zero. A common reduction is sufficient to
   compute every wallet's exact new price, including when the gross is
   ambiguous below the limit. Expiry is exact in each interpretation.
   This candidate does **not** publish a unique expired amount or live
   stock. Requiring common expiry or stock is a stricter public interface.

The explicit input `Expand` is a mathematical parameter for a deterministic
public generator. It must not be a miner's list of preferred outcomes.
The code verifies all rows it receives. It does not derive complete
scenarios from XAD bytes. A parent with no compatible child can disappear
only with a justification independent of the monetary decision being
tested. Silently dropping a possible overdrawn or wrongly priced child
would turn a universal guarantee into mere existence of a good story.
An overapproximation is safe if it covers the actual path, but extra rows
can prevent acceptance. Computing all possible assignments may grow
exponentially in ring count and also depend on the size of the amount
domains. There is no practical general bound claimed.

### The two proofs do different work

* `survives`, `succeeds` and `no_overdraft` show universal checking,
  funding and propagation. Repeating the argument from genesis,
  `public_bound` proves that every covered path has valid pools, including
  stock plus reserve ≤ capacity, and
  `issued = stock + cumulative expiry + cumulative reductions`.
  Only the path's own losses enter this identity. The public gate never
  reads a private credit list. A correctly authorized reward stream and
  faithful public history remain essential.
* `credit_step` links the exact-debit interpretation to
  [Independent.charges](../pool-independence/Core.lean). Assume a covered
  book at the same tip, old residual credits ≤ old backing, current
  credits equal current backing, a burn-free interpreted body, checked
  payments, fresh distinct bound serials and matching height, fees,
  entitlement and gross debit. Then the next book again satisfies this
  relation, rewards total miner plus prover, and
  `previous live credits + issuance = next live credits + expired credits
  + individual haircut losses`. This uses the reference scalar and encoding
  assumptions, including modulus at least 2^254. Its historical evidence
  language is broader than solo payments. No batch is needed in the
  examples. The proof does not identify a v15 reservation with an actual
  debit. Replacing the latter by an upper bound invalidates the equality.

The exact reference test allows a reduction even when renewals occur.
As with other rules that decide scale only at the seal, a mixed set can
arrive at a seal with **no** common legal report. A safe implementation
would need to prevent such a history earlier, for example by ensuring all
possible current totals plus remaining subsidies fit L while uncertainty
persists. That variant can reject earlier or constrain subsequent awards.
The universal step alone gives no liveness theorem.

### A two-payment example

[Trials.lean](Trials.lean) uses two alternatives for one split of 374
atoms. The first gross is 100 or 274, the second is its complement. The
first public log leaves two possible balances. Both paths close at
exactly the same stock. Taking independent choices at the second step
would invent the impossible 274+274 branch and fail the check. This
example assumes the two slots must be used. The next section handles
unidentified selections from 16 candidates.

Other executable Lean examples check rejection of a wrong fee payout,
wrong entitlement, wrong cut loss, empty enumeration, and a pair of
different mandatory prices at the same clipped stock. They also check
the last label 7N, rollover to 3N+1, the largest permitted award, one
atom too much and an unfunded fee. Here N = 345,600. These are arithmetic
fixtures. The separate [Rust experiment](prototype/README.md) uses signed bodies.

## A sharp bound for repeated solo rings

The prior [exposure analysis](../renewal-inference/Exposure/Hidden.lean)
counts the excess of a repeated **position** only once. Distinct positions
can also share a single limit. This example uses a common ring of eight
pairs of ordinary outputs, each pair funded by a payment of the same
known net total S. Both slots are positive. Each of k solos has a distinct
selected slot, the same fee f ≥ 2 and a positive new output. All candidates
are mature, in the prior period, and available in the initial model.
Nothing requires shared keys, contact, joint submission or a new ordinary
field. The common ring and equal totals are analytical conditions, **not**
a recommended wallet selection strategy. Such repetition is observable.

Let p(x) be the previous cut's exact price for a nominal amount x.
Compute two maxima over the possible positive splits x and S−x.

* U is the largest p(x) with p(x) > f.
* V is the largest p(x)+p(S−x) with both terms greater than f.

Keep these maxima separate. Applying one floor to the pair total
can round differently. If no pair can pay two fees, at most one slot
per group is usable. If none can fund one fee, no positive renewal is
possible. The following theorem assumes both maxima are attained.
Without a reduction, S ≥ 2(f+1) gives U = S−1 and V = S.

For g interchangeable groups (g = 8 here), the tight upper bound is

```text
B(k) = k U                            for 0 ≤ k ≤ g
B(k) = (2g − k) U + (k − g) V          for g < k ≤ 2g
```

Every double uses one group and V ≤ 2U. The maximum uses as few doubles
as possible, exactly max(0,k−g). Choose splits realizing each active
group's own maximum. [Groups.lean](Groups.lean) proves both directions
by induction on the pair choices (`limits`, `upper`, `realize`, `sharp`).
This model allows independent choices of splits between groups. Additional
constraints may lower the maximum. If S is only a shared upper bound,
a demonstrated upper estimate may still be useful, but attainability
requires separate proof.

For a fixed master and positive k, `robust_gate` proves that every
interpretation clears the [v15 numerical room test](../renewal-inference/Capacity/Room.lean)
exactly when B(k) fits. This is a gate on the joint debit. It does not
rewrite the signed v15 reservation rule. The formulas require caps and
distinctness that actually hold on every interpreted path. They do
not independently authenticate the ancestry of a split.

### Numbers in atoms

Each row assumes the per-slot v15 nominal limit is S, an unreduced
opening, k = 15, f = 2 and 15 identical rings. The v15 column is 15S.
Even pricing a positive sibling separately at S−1 would charge 15(S−1).

| Synthetic setting | Net per pair | Available room | V15 | Joint maximum | Least sequential charge |
|---|---:|---:|---:|---:|---:|
| Last master of the second high-subsidy period | 16,499 | 131,992 | 247,485 | 131,991 | 132,005 |
| Last master of the fourth period | 374 | 2,992 | 5,610 | 2,991 | 3,005 |

* In the first row the previous backing left is 102,444,855. The carry
  is L−264,000−131,992. The master pays 264,030 to the miner and zero
  to the prover. Seven pairs pay both slots. One selected slot of the
  eighth can be any x from 3 to 16,498. Every total 115,493+x passes
  the exact closing transition. This gives **16,496 distinct debit
  totals**, with different expiry and closing stock. The same public
  fee, payout and zero reduction suffice for all of them. A report of
  either exact expiry or closing stock would distinguish them.
* In the second row there are two periods of 2,073,600,000 atoms of
  tail issuance and no extra awards. Earlier imports have left 2,992
  atoms. The synthetic mature ceiling equals this amount and the lock
  is zero. Even the overestimate plus carry and subsidy is far below L.
  The old budget is the binding test. This is `far_from_cut`.
* The Python test also puts eight much larger pairs of 150,000,000
  atoms each against the full 2,073,600,000 opening. The naive sum is
  2,250,000,000 and the joint maximum is 1,199,999,999. It does not
  require almost exhausting the old budget first.

The first two S values correspond to splitting 16,500 or 375 with a
one-atom ordinary fee. These fixtures assume the public funding bound,
slots, history and maturity context. They do not model probability of
drawing repeated rings, wallet preference, block packing or inclusion.

### Why changing the per-solo charge is insufficient

Suppose one solo arrives per master, with no later refunds of reservations.
Let a public cumulative charge T(k) cover B(k) at every prefix. Each new
solo must increase T by at least m = f+1, as in the v15
[minimum reservation check](../../src/pool/expiry.rs). The pointwise
least such schedule, for fixed possibilities at each prefix, is

```text
T(k) = k U                                 for k ≤ g
T(k) = g U + (k − g) max(m, V − U)          for k > g
```

The first segment must itself cover the sharp maximum and U ≥ m.
After g, both the new sharp maximum and the minimum slope apply. Taking
the larger slope suffices. `majorant`, `increments` and `least` prove
optimality. In the 374 case, eight renewals already require 2,984 and
seven more add at least 21. **Any** such irrevocable rule needs 3,005
even though every possible prefix fits 2,992 (`sequential_gap`).
The one-atom rise in B is a change in the worst case across different
assignments. No individual's debit is one atom. The formula bounds
public charging policies with these constraints. Each payment must
still cover its fee and have a positive output.

The set approach keeps the real fee and reconsiders which earlier
maxima are simultaneously possible. The historical debits in any one
world remain unchanged. Grouping a whole master for accounting never
requires any wallet to wait for a partner. The improvement across
masters requires keeping the correlation across masters too.

## Pruning, costs and what is missing

A validator can forget a checked prefix for **numerical replay** if it
keeps its full frontier and can reconstruct the same subsequent expansion.
`restart` proves this composition law for any suffix. At a cut, remove
expired sources from future spending. Keep the scale, surviving slots,
their membership and funding correlations, applicable old witnesses,
spent markers, maturity information and branch anchor. Preserve the
receiving data for wallet rescans. On a reorg restart at the corresponding
validated common state. A rotating height alone is not a branch key.
An archive can remember observations after a cut.

The theorem makes no claim that a bounded-size sufficient frontier always
exists, that a peer's snapshot is genuine or that a new node can validate
discarded history from absent data. Actual retained validation would need
a verified way to project the correlations and authenticate the boundary.
Local body pruning cannot change expiry, and retaining old evidence must
never reactivate the old outputs. No numerical theorem proves fork choice,
independent bootstrap under total failure, cryptographic anonymity,
network progress or automatic coordinated halting.

The repeated-pair formula takes constant arithmetic per k once U,V are
known. Without a reduction those values are immediate. The reference
test enumerates S−1 positive splits when pricing. It is an oracle for
small examples. The general state set can be very large. An implementation
would have to limit work without silently excluding the actual row.
Publishing a compact bound would still reveal the bound.
The [signed experiment](prototype/README.md#sizes) measures monetary
sections separately. No net change to deployed block size or latency
is inferred.

## Reproduce

From the repository root with Git, Python 3 and Lean 4.12.0 installed,

```sh
bash research/zero-knowledge-pools/verify.sh
```

Set `LEAN` to an absolute executable path if needed. The runner reads
70 dependencies from the pinned local Git tree, builds sequentially
under this directory's ignored `.check`, uses one Lean worker with
trust level zero and warnings as errors, and removes its scratch run.
[Audit.lean](Audit.lean) adapts the earlier kernel replay, checks named
theorems, examines dependencies of the integer and payment proofs and
allows only the three standard logical axioms listed in the log.
[check.py](check.py) independently enumerates small positive splits,
all 65,536 position subsets per full ring scenario, converted prices,
prefix budgets and disclosure classes. Run it alone with
`python3 -B research/zero-knowledge-pools/check.py`. The additional
[precision tests](precision.py) check heterogeneous group bounds and
the minimum rejection cost over small partitions.
No external packages, cryptographic experiments, Rust builds or network
access are needed.
