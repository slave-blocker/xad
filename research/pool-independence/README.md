# Which public pools does XAD need?

**The exact monetary equations conserve outstanding credits without public
pool balances.** The current public audit has a stronger requirement.
Any auditor that can report stock and expiry for every valid continuation of
the modeled public machine can recover both balances. Lean proves both results.

| Question | Lean result |
| --- | --- |
| Can transfers mint extra credits without the pool checks? | No, under the exact equations and issuance assumptions below. [Core.lean](Core.lean) proves `from_genesis`. |
| Can the carry and created fields be omitted? | Yes. [Public.lean](Public.lean) proves unique reconstruction. [Equivalence.lean](Equivalence.lean) proves the same accepted histories after projection, with the registration rule on both sides. |
| Can the two balance counters be dropped from storage? | Yes, if the public events needed to reconstruct them remain available. [Result.lean](Result.lean) proves the credit bound, public replay and both loss identities. |
| Can all equivalent information disappear while retaining exact stock and expiry audits? | No for the modeled streaming interface. [Necessity.lean](Necessity.lean) gives an explicit decoder for any such auditor. |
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

Let `P,Q` count unconsumed credits before the block, including stranded ones.
Let `M` be the sum of effective old inputs, `D` current inputs, `F` fees,
`B` registration burns and `J` scheduled mining plus the earned checkpoint
award. Every selected occurrence is still present by coverage and freshness.
Distinct serials prevent a second debit. The payment equations give
`outputs + F = M + D`. The reward check gives `rewards + B = J + F`.
Removing inputs before appending outputs and rewards therefore gives

```text
old remainder + M = P
new current + B   = Q + M + J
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
[Replay.lean](Replay.lean) traverses the proof dependencies of `from_genesis`
and `calendar_cap`, checks that both use payment evidence and exact debits,
and rejects dependencies on the listed public pool and acceptance declarations.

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

## 3. What an auditor must remember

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

## 4. A cap without dynamic balances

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

## 5. Checked limits and reproduction

[Examples.lean](Examples.lean) contains positive and negative checks.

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

[The recorded run](verification.txt) replayed 1,572 safe declarations,
including the imported reference proofs. The [independent Python checks](check.py)
covered 35,280 small debit and fee combinations plus a synthetic trace of
2,764,801 steps through eight seals and height rollover. These checks exercise
integer arithmetic only. No network, Rust build, external Lean packages or
production keys are required.
