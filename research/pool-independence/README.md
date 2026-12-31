# Which public pools does XAD need?

**XAD can eliminate dedicated balance fields and counters in the monetary
model. Both balances remain publicly computable.** On every accepted
prefix, add the current period's issuance and gross renewals, then subtract
its burns. That gives the current balance. Subtract it from public stock
to get prior backing. Even the stock query is optional if the last closed
period's events are retained. The proof uses no hypothetical blocks.

The conservation result is conditional on the specified payment equations
and issuance checks. It does not establish unconditional soundness of
confidential transactions or security of the Rust implementation.

| Question | Lean result |
| --- | --- |
| Can transfers mint extra credits without the pool checks? | No, under the exact equations and issuance assumptions below. [Core.lean](Core.lean) proves `from_genesis`. |
| Can the carry and created fields be omitted? | Yes. [Public.lean](Public.lean) proves unique reconstruction. [Equivalence.lean](Equivalence.lean) proves the same accepted histories after projection, with the registration rule on both sides. |
| Can the two balance counters be dropped from storage? | Yes, if the public events needed to reconstruct them remain available. [Result.lean](Result.lean) proves the credit bound, public replay and both loss identities. |
| Can the validator avoid constructing the pair and preserve the modeled rewards and cuts? | Yes. [Policy.lean](Policy.lean) proves `events_iff`, `event_guarantees` and `pruned_audit`. |
| Can all equivalent information disappear while keeping the same public observations? | No. [Disclosure.lean](Disclosure.lean) decodes both balances from accepted histories, including the format with no carry or created fields. |
| Can a different schedule enforce the same live cap without reading a balance? | Yes. [Calendar.lean](Calendar.lean) gives a conservative example with smaller allowable checkpoint awards and different reductions. |

This is local research against the [serial conservation model](../serial-conservation/README.md)
of the paid v14 rules. The Rust protocol, serialization and consensus rules are unchanged.

## 1. Conservation without balances

The only state in `Book` is the height, two periods of source records,
their mathematically unconsumed occurrences, and two generations of spent
markers. The unconsumed lists and actual selections are proof witnesses.
A node need never learn them or evaluate their sum. `Admit` checks the next
height, externally authorized award and its numeric range, payment evidence,
fresh and distinct markers, and the sum of the actual reward outputs.

The proof starts at [Evidence](../serial-conservation/Xad/Verification.lean).
The interpreted selector and inverse equations bind a selected parent record
to its canonical debit serial. Swap settlements use the lock identifier.
The digit bounds and scalar equations lift to integer amounts for one or two
inputs, swaps, solo renewals and 64-member batches. A converted source is
priced by its checked floor quotient. The proof uses a fixed encoding,
nondegenerate mask direction, the stated algebraic laws and a scalar
modulus of at least 2²⁵⁴. It requires correct decoding, parameters,
arithmetic, canonical parent records and authorized issuance. It makes no
secrecy assumption. Exposing every secret can compromise ownership while
leaving these equalities intact. Acceptance of false equations, fabricated
history or incorrect entitlements is outside this guarantee.

Let `U,V` count unconsumed credits before the block, including stranded ones.
Let `M` be the sum of effective old inputs, `D` current inputs, `F` fees,
`B` registration burns and `J` scheduled mining plus the earned checkpoint
award. Every selected occurrence is still present by coverage and freshness.
Distinct serials prevent a second debit. The payment equations give
`outputs + F = M + D`. The reward check gives `rewards + B = J + F`.
Removing inputs before appending outputs and rewards therefore gives

```text
old remainder + M = U
new current + B   = V + M + J
```

At a seal the old remainder expires, including any balance left after the
last migrations. The current credits are individually scaled down and become
the new prior period. For any supplied scale, even a wrong one, this operation
cannot enlarge a credit. The scale must still be correct to preserve payment
terms. The resulting identity holds at every finite prefix from genesis.

```text
sum of authorized issuance
  = live credits + cumulative burns + expired credits + individual haircut losses
```

The loss index in `Path` is computed by its constructors. Admission never
checks that identity, a credit sum, a reserve or a pool. `conservation` also
handles a previously validated boundary, adding its live credits to the left.
[Replay.lean](Replay.lean) traverses the proof dependencies of
`from_genesis`, `calendar_cap` and `open_credits`. It checks that all three
use payment evidence and exact debits and rejects dependencies on the
listed public pool and acceptance declarations.

## 2. Preserve the existing monetary policy

The [Rust master pool](../../src/pool/mod.rs) contains a created amount,
deductions, fees, burns and the prover amount. In the abstract master the two
deductions are carry and gross migration. The body already determines
migration, fees and burns. An independent public replay needs the flow
`(height, prover, migration, fees, burn)` plus the independently checked
entitlement. A pruned node must retain these facts or an equivalent source.
Omitting the separate master deductions does **not** make migration private.

[Window.read](Public.lean) computes the current balance by starting at zero
and accumulating migrations and issuance less burns in the open period.
The prior balance is the previous period's closing total clipped to
`retainedLimit`, less migrations since then. Thus carry is the current
balance and created is carry plus migration and issuance less burn.
`audit_iff` proves uniqueness and characterizes malformed redundant fields.
A node parsing the existing format still has to reject inconsistent values.
Reading the event lists from scratch costs linear time in the retained
events per query. Caching the two balances makes updates constant time.
The proof gives no byte savings estimate or new privacy guarantee.

The reduced full validator keeps one dynamic award condition explicitly.

```text
reconstructed stock + remaining mining reserve + prover award ≤ capacity
```

It also requires each payment's registration burn to fit its own fee.
This follows the [registration fee rule](../../src/transaction/expiry.rs)
and [burn definition](../../src/transaction/renewal/booking.rs).
The reference evidence leaves the burn parameter of a current payment free,
so `format_iff` states this restriction on both sides. Only current payments
can burn. Their aggregate burn fits the current inputs. Exact debits also give
the migration and fee bounds. The reserve decreases by the next subsidy
between cuts, and the retained limit makes room at a tail cut. These facts
derive the public checks, including the post-step reserve. The parent backing
invariant used by `derive` is proved from genesis in `reconstruct`.

`format_iff` compares histories after dropping redundant fields. It does
not compare byte strings, signatures or hashes. `supply` proves

```text
live credits ≤ public stock ≤ 184,467,440,737 atoms − mining reserve
authorized issuance = public stock + burns + public expiry + public reduction
credit losses − public losses = prior backing − unconsumed prior credits
```

The last difference can be positive because floors apply per credit.
The current balance is exact. The public audit checks integer backing.
It cannot recover exact private rounding losses from that backing alone.

## 3. What accepted history reveals

Fix one strand and one branch. A prefix ends **after** the last accepted
block, including any seal. Write `S` for the public stock and `P,Q` for
prior and current backing at that point. All sums below run from the block
after the most recent seal through the tip, or from genesis before the first
seal. Use atoms, never displayed decimals. Let `R` be all reward payouts
including the prover, and use the symbols from section 1.

```text
Q + ΣB = ΣJ + ΣM
Q + ΣF = ΣR + ΣM
P      = S − Q
```

For example, at stock 25,000, issuance 12,000, migration 16,500 and burns
7,000, the split is 3,500 prior and 21,500 current. Even if the explicit
burn field disappears, rewards 12,015 and fees 7,015 give the same answer.
Sum both sides before subtracting. A single block can burn more than it
issues.

**Proof.** The open sum starts at zero. Exact debits and the payout
equation give the first equality by induction. Substituting
`R + B = J + F` gives the second. A seal includes its own payments in
the closing sum and resets the open sum to zero. The public identity
`S = P + Q` gives the third. [Receipts.lean](Receipts.lean) proves
`open_credits` directly from the credit machine, even for an arbitrary
choice of scale. [Disclosure.lean](Disclosure.lean) proves the public
identities separately in `tracks_history` and `accepted_history`.
`reduced_history` joins the two proofs on bodies stripped of the
redundant master fields. No decoder uses private selections, unspent
lists, a candidate next block or an expiry oracle.

The quantifier is over every `VerifiedRun` in the reference monetary
model. Restricting that set to histories with mandatory payments or other
consensus checks preserves the identities. No assumption that the empty
payment sequence is mineable is needed. There is no machine-checked
refinement from Rust bytes to `VerifiedRun`.

**Information bound.** By `distinguish_history`, if an observation in
any representation determines stock and the open net sum, two accepted
prefixes with that observation have identical balance pairs. More
precisely, `migration_iff` shows that at fixed stock, inflows and outflows,
the split and aggregate migration determine each other. This gives a
decoder, without asserting a minimum number of storage bits or that every
numerically possible pair occurs on a mined branch.

### Seals and pruning

Let `G` be the most recent closed period's gross sum computed by either
formula for `Q`, or zero before the first seal. Let `L = retainedLimit`. Without
reading stock the retained events give

```text
P = min(G, L) − ΣM
Q = ΣJ + ΣM − ΣB
```

`Tracks` proves that every subtraction is funded, that the open list has
`tip % period` entries even across rollover, and that at most one full
period of closed events is needed. `seal_report` proves expiry equals
the parent's prior backing less the final migration. The reduction is
`max(G − L, 0)`. The untrimmed `G` prices each surviving credit by the
original floor rule. At the first seal both losses vanish by
[`first_seal`](../serial-conservation/Xad/Public.lean).

Hiding individual migrations would change the public interface. Even
then, `seal_without_migration` recovers the **period total** from exact
reports at the seal. If `K` is stock just after the seal and `Z` its
reported reduction, then `G = K + Z` and `ΣM = K + Z + ΣB − ΣJ` over the
closed period. This does not identify migration timing within that period
or prove a general impossibility for a different disclosure policy.

The observation assumptions matter. Between seals, hiding the split
while reporting exact stock requires withholding the open net sum.
Suppressing only the master deductions, only the burn, or only the stock
query leaves at least one of the decoders above intact. A verifier that
reveals only acceptance would change what an independent auditor can
learn. None of these calculations recovers individual confidential
payment amounts from the two balances.

The [transaction projection](../../src/transaction/expiry.rs) reports
gross migration once per solo or batch. The [compact payment trail](../../src/ledger/trail/records.rs)
keeps migration and fees. It does not store a burn on each transfer.
The [master](../../src/block.rs) reports miner reward and prover reward
separately. The payout projection adds them once. In today's wire format
the prover amount and burn are in [MasterPool](../../src/pool/mod.rs).
Removing that structure would still require an authenticated source of
the award and the other facts needed for validation. A retained triple
of sums does not certify the underlying payments.

## 4. Preserving policy without a balance pair

[ByEvents](Policy.lean) uses checked payments, registration rules and
one test on the parent events. For either projection, call the two columns
`incoming, outgoing` (issuance and burns, or rewards and fees).

```text
min(G, L) + Σincoming + mining reserve + proposed award
    ≤ capacity + Σoutgoing
```

Open migration cancels. The proposed block's burn cannot fund its own
award. Only a seal needs to price credits, using the new closing gross.
`fits_iff` and `same_step` preserve the award decision and the credit
state. `events_iff` proves both directions of projected history equivalence
under the same registration rule as `format_iff`. `event_guarantees`
proves conservation, the reserve bound and recovery of the balances for
this validator. `pruned_audit` gives the same final reading or rejection
for any subsequent sequence of public flows as replay from genesis.
These results allow delayed computation of balances. They do not hide them.

### A different audit interface

[recover_balances](Necessity.lean) allows any internal state representation.
It assumes an exact stock query and an update returning the next state and
the expiry loss for every admissible public flow. Given the tip, simulate
zero transfers and zero extra awards to the next seal, at most 345,600 steps
away even across label rollover. Each such public step is admissible by
`idle_valid`. With no migration the reported expiry is precisely the original
prior balance. Subtract it from the original stock to obtain current.
Consequently two different valid balance pairs at one height cannot share
the same audit state. A retained event log qualifies as such state.

This lower bound concerns the reference public arithmetic interface.
It requires the ability to process those hypothetical continuations. It
does not cover a verifier reporting only a Boolean, a different loss policy
or an interface restricted to fully mined blocks with mandatory payments.

After a validated seal, `forget_older` discards older public events.
`audit_suffix` gives identical final balances or rejection for any proposed
suffix from equal boundary readings. For private validation, `step_covered`
and `keep_retired` show why recent spent markers survive rotation. Keep
canonical surviving records and their effective prices, or enough data to
recreate them. Pruning bodies is safe here only after validation. Historical
loss reports may need additional records. No theorem authenticates a supplied
snapshot, proves independent bootstrap from absent history or verifies Rust
maturity, checkpoint coverage, mining, fork choice or authorization.

## 5. A cap without dynamic balances

`calendar_cap` uses only the height, exact payment rules and a fixed policy.
It allows at most 56 earned prover atoms per block, chosen because
`maxProver = 56 × period`. It leaves the first seal unchanged. From height
691,200 onward every seal scales surviving credits by the fixed ratio
`182,374,487,137 / 184,467,440,737`, rounding down. The proof budgets the
remaining mining subsidies and 56 atoms per remaining block. At a tail seal
the fixed ratio restores the full budget even if the strand was at capacity.
This construction can reject larger genuine awards and reduce credits when
the original rule would spare them. It proves feasibility of a cap under
changed rules. It does not preserve v14 economics or the exact audit.

## 6. Checked limits and reproduction

[Examples.lean](Examples.lean) contains positive and negative checks.

* Both projections recover the first reward on an accepted monetary
  prefix. Separate arithmetic fixtures cover burns larger than issuance,
  pruning, and a one-atom reduction after a last-block migration.
* Two modeled prefixes of 102 heights accept the same next reward under
  `Admit`. Only one has room for it. With hypothetical maximum entitlement
  every height, 10,000 steps conserve all 196,176,000,000 issued atoms
  while exceeding the cap. These are external entitlement inputs to the
  abstract model. Real checkpoint eligibility is a separate constraint.
* Two valid public parents with equal total stock and the same closing flow
  reach identical sealed balances. Expiry differs by one atom. The reduction
  is zero or one, pricing a 16,500-atom credit at 16,500 or 16,499.
  Dropping migration from an audit flow can also hide a 16,500-atom difference
  in surviving backing. These are arithmetic states and flows.
* The same gross amount held as one or two credits can leave different
  rounding residue. Without exact amount checks, the same public projection
  can hide an extra atom. With arbitrary serial labels, 17 distinct labels
  can name only 16 possible sources. Neither weakened case establishes
  acceptance by the real validator.

Run from the repository root with Python 3 and Lean 4.12.0.

```bash
bash research/pool-independence/verify.sh
```

Set `LEAN` to an alternative 4.12.0 executable if needed. The script builds
the required sibling modules and these proofs sequentially in a fresh
directory under `target/pool-independence/`. It uses one worker, trust level
zero, warnings as errors, and kernel replay against a fresh Std environment.
The replay excludes compiler-generated unsafe and partial declarations and
checks the transitive logical dependencies of safe declarations.

Replay also checks that `ByEvents` and `splitStock` do not reference the
listed public pool declarations, and that the accepted-history proofs
do not depend on the idle-block or forecasting constructions.

[The recorded run](verification.txt) replayed 1,720 safe declarations,
including the imported reference proofs. The [independent Python checks](check.py)
covered 35,280 small debit and fee combinations, fresh scans of both
projections over 100 steps and ten toy seals, and a synthetic trace of
2,764,801 steps through eight seals and height rollover. These checks exercise
integer arithmetic only. No network, Rust build, external Lean packages or
production keys are required.
