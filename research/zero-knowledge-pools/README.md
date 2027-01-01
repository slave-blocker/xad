# Can XAD hide the accounts from replay?

[Open the offline illustration](demo.html) · [One-send prototype](prototype/README.md)
· [Privacy and rejection costs](PRECISION.md)

**The [working cryptographic prototype](prototype/README.md) takes one
Send.** In its main mode the wallet gives nobody a balance opening.
Validators advance hidden pool commitments using the payments already
signed. They check public bounds and, when needed, a wallet-generated
range proof carried at the master level. The two clear reward categories
are the miner and ZeroSync prover. Conservation earns zero. V15 fees,
rings and numerical constraints are still observable.

In this study “renewal charge” means the gross amount crossing between
pools. That amount includes the fee. The fee itself is a field in the
unchanged v15 transaction. Its visibility is a separate limitation.

**No single design here satisfies all the requirements.** A serial can
prevent the same funded source being counted twice under the checked
equations. Its uniqueness gives no numeric value. V15's reservation is a
function of public records. A verifier that reproduces that function also
gives it to every observer. Removing the function changes the policy.

**A useful improvement is possible.** Keep track of which outputs share a
funding limit. In one synthetic tail example, 15 independent renewals need
at most **2,991 atoms** of the **2,992** available. V15 charges **5,610**.
The error occurs with total stock at 2.27% of the retained limit. No owner
has to recruit another owner. The improvement depends on verified funding
and distinct sources. It cannot certify arbitrary private credits after
those links are lost.

This is local research at `06769b62127e3103b0c22531adfbf21caa38c485`.
The prototype runs in a disposable test build. The working node, wallet,
ordinary transactions and mining rules are unchanged. Monetary examples
use integer atoms per strand and branch. No frequency or typical
anonymity set is inferred.

## Proof sizes

The [existing v15 measurements](../renewal-inference/NODE.md#what-changes-on-the-wire)
give these sizes in bytes, excluding relay and block framing.

| Payment | Funding proof | Complete signed transaction |
|---|---:|---:|
| Solo, unreduced | 7,918 | 10,414 |
| Solo, previous reduction | 12,498 | 15,306 |
| Ordinary, across four shapes | 7,918–14,594 | 10,414–18,720 |

The totals include the funding proof. Deterministic joint accounting
needs no additional per-solo proof **if** all required group data can
already be reconstructed. Storage, replay and boundary costs remain.
The [new monetary section](prototype/README.md#sizes) uses **zero**
additional range-proof bytes when the public limits suffice. An extra
solo limit proof is **1,041 bytes**. A separate exact comparison needs
**1,145 bytes** of proof per master and a private witness holder.
Framing and signatures are listed separately in the experiment.

The initial five Lean modules contain 44 theorem declarations in 833
lines. [Constraints](Constraints.lean), [Ceilings](Ceilings.lean) and
[Precision](Precision.lean) add 38. These [82 theorems](#lean-theorem-counts)
are included in the repository total.

## What must remain true

| Property | Result |
|---|---|
| Confidentiality | Multiple numerical histories can survive the same observation. That establishes ambiguity for that projection only. Exact public values, decisions, timing and future disclosures may separate those histories. |
| Soundness of backing | Every covered interpretation in the proposed universal check obeys the integer debit, fee, issuance, reserve, cut and stock equations. A public rule needs independently correct entitlements, history and scenario coverage. |
| Soundness of receipts | With the interpreted payment equations and canonical serials, live credits remain backed. Without an enforceable link to amounts, an unchanged ordinary split already defeats a universal private-credit guarantee on the public funding projection. |
| Availability | Shared limits remove some false rejections. An observation compatible with both a permitted and a forbidden debit forces rejection under worst-case soundness. Even if both are permitted, their required next prices can disagree. |

Here **false rejection** means that a specific, otherwise eligible, funded
payment would pass the specified rule with exact information but fails
because of uncertainty. Mining delays, competing spends, fees that leave
no output, expired sources and actual capacity shortages are separate.

There are two policy comparisons. The [v15 implementation](../../src/ledger/pools.rs)
moves **reservations** and forbids a cut reduction in any period with a
private reservation. A smaller charge can change its public expiry,
opening and future award room. The **exact reference** moves effective
debits and applies the prescribed reduction to the true closing gross.
The alternative below models this second arithmetic, with the v15
no-reduction gate studied separately. Exact v15 decision equivalence
would preserve its rejections by definition.

## Public replay and the hidden variable

Let A be the opening old backing, I the issuance since the last seal, M
the sum moved and L = 182,374,487,137. For v15 use its reservation sum as M.
For the exact reference use the sum of converted inputs, including fees.
There are no registration burns in this specialization.

```text
old = A − M                     current = I + M
stock = A + I                   new M in one master = Δcurrent − issuance
expiry = A − M                  reduction = max(0, I + M − L)
opening at the next seal = min(L, I + M)
```

Include the last master before taking the seal. The first seal at 345,600
expires nothing. The first actual cut at 691,200 includes the last
264,000-atom subsidy. Subsequent subsidies are 6,000. The cap per strand is
184,467,440,737. The reserve at a tail opening covers 345,600 subsidies
and one maximum prover award of 19,353,600. The proposed award must be
earned, individually legal and fit the parent's mining reserve test.
Fees move existing value to the miner exactly once. After a reduction d,
a surviving slot of nominal value x keeps floor(x L / (L+d)). Unassigned
rounding residue is backing, never another output.

* [Pool independence](../pool-independence/README.md) shows why even a
  log without balance fields reconstructs the accounts. In v15
  [ring_reserve](../../src/transaction/expiry.rs) prices the largest
  nominal limit in a ring. Position limits, the scale and the references
  expose each charge. The [master](../../src/pool/expiry.rs) discloses
  their sum. [V15.lean](../renewal-inference/V15.lean) also recovers the
  period sum from closing stock and issuance under the v15 guard.
* With exact transfers and hidden M, stock alone cancels M within a period.
  Exact expiry plus A discloses M. Closing stock **and** reduction give
  I+M. Either disclosure recovers the only solo if there was just one, or
  the remaining unknown after other amounts are known. With multiple
  unknowns a total need not identify their order or each amount.
* An ordinal interval of atoms merely renames a debit. Two public endpoints
  give its length. Hiding them loses the public length check. Public unit
  markers or visible denomination counts also give the length. Padding
  must either consume actual room or distinguish real units from padding
  by an independently enforced rule.
* An owner may learn the exact receipt. Every node and observer sees the
  ring, policy, fee and time. Known payouts, shared funding constraints and
  observing later spends can narrow the choices. No result here implies
  16 equally plausible signers. Private solo renewal uses one input,
  15 passive decoys and a positive output. The [renewal ring rule](../../src/protocol.rs)
  allows mature prior-period positions from the same month.

## Who can update the state?

| Candidate | Who performs the update? | Consequence |
|---|---|---|
| V15, including deletion of redundant fields | Every node and archive replays the public limits. | Charges and budgets remain computable. No exact private principal audit follows. |
| Exact plaintext running account | An updater needs the old total and the new debit. | A solo owner knows its debit. A miner sees public inputs. Neither generally knows previous private transfers. Giving everyone the total enables differencing. |
| Additive opaque accumulator | A miner can combine encoded deltas with an encoded prior state given a correct addition law. | Updating the encoding does not supply a nonnegative remainder, comparison, exact division or proof of a floor. A prover needing old openings cannot obtain them from the new sender alone. |
| Public limits and a private debit | Any miner can combine commitments. The sender can prove a bound during Send. | Nobody collects openings. Tight bounds help availability. Finer amount classes leak more information. |
| Proof of an exact hidden transition | A private witness holder can prove the step. The earlier proof supplies a statement's validity under its assumptions. | It does not generally supply its private witness. Assuming a binding state and sound proofs after those very properties fail leaves the independent check missing. |
| Public set of possible histories | Any validator enumerates the same linked possibilities. | Works without an opening service. Exposes bounds and inferences, may need enormous state and rejects mixed cases. Coverage of the actual transition is indispensable. |

The main design requires no coordinator, threshold committee, prior
sender, joint signing session or ferry. The distinction between adding an opaque value and
learning the new plaintext is formal in [Boundary.lean](Boundary.lean),
`opaque_fold` and `local_update`. The prototype uses XAD's Curve41417
and Bulletproofs+ implementation. There is no new security proof of
those primitives or of privacy of the full transcript. Computational privacy in ordinary
operation and unconditional hiding of the full transcript are different
requirements.

## How much can a public decision hide?

[Visibility.lean](Visibility.lean) takes an arbitrary world and its
observable input. Group worlds by equal inputs. A sound verifier can
accept only groups where **every** member passes. This rule is maximal
for that observation. With a nonempty certificate type, existence of a
sound and complete verifier is equivalent to permission being constant
within each group (`maximal`, `certificate_iff`). This is a logical
characterization. Efficient computation does not follow.

Even arbitrary proof strings cannot rescue an identical public input
when soundness quantifies over all supplied strings and the required
answers differ. A checked signal that separates the two inputs changes
the observation. If some messages are impossible to supply in a given
world, that restriction needs its own justification. A computationally
bounded adversary or different public bytes are outside this collision
argument. The numerical examples do not assert identical signed bytes.

A Boolean answer may also leak information. For positive demand the
[v15 gate](../renewal-inference/Capacity/Room.lean) reduces to demand ≤
room, where room is the minimum of mature backing, unlocked previous
backing and headroom after current funds, issuance and pending subsidies.
If all eligible demands from three atoms up can be tested, two equal
public states must have the same room or both have room below three.
This is `room_leak`. Only a test between the two rooms is necessary.
With a public executable comparison, binary search suffices. Existence
of a certificate is a weaker, mathematical observation. Neither a
hypothetical supply of eligible payments nor a block oracle is inferred
from passive chain access.

### A one-atom boundary and the next period

The pinned [availability family](../renewal-inference/Availability/Information.lean)
starts at numerical genesis. The same 16,500-atom solo paying two atoms
is funded after either of two earlier private debits, 3,637 and 3,638.
For **each of the final 327 positions**, including scheduled subsidies
still due, the proposed gross is L or L+1. The earlier study proves
failure for its particular policies. `any_gate` extends this to every
certificate verifier seeing the same input on the pair and required to
enforce the no-reduction guard. The low case fits and is necessarily
refused. These are separate counterfactual positions on the stipulated
quiet suffix. No mining frequency is inferred.

Allowing a reduction admits both outcomes under exact accounting, but
at the cut their identical new 16,498-atom receipt must next be priced
at 16,498 or 16,497. By `forced_signal`, a verifier with a common input
that also lets this holder compute the exact price from the same local
information cannot accept a common certificate. This includes fixed
wallet secrets if they agree across worlds. A private distinguishing
signal to that wallet could change the premise. It would still need a
producer and a verifiable connection to the state.

There is a stronger disclosure result for the whole family. For earlier
x from 3 to 16,498, closing gross is L − 3,637 + x.

| Observation | Distinct classes |
|---|---:|
| Price of that one receipt | 2 |
| Closing stock | 3,635 |
| Reported reduction | 12,862 |
| Closing stock and reduction | 16,496 |
| Reduction and exact next-period two-award tests as below | 16,496 |

For x < y ≤ 3,637, both reductions are zero. In the next tail period
consider no renewals and two successive award amounts
`maxProver + (3637 − x) − 3657` and `3657`. The first amount is in the
legal range and fits both. The second just fills capacity for x and
exceeds it for y. Thus even withholding closing stock cannot merge this
pair if all these exact tests are supported. See `award_separates` and
`report_and_room`. The tests assume eligible awards of those sizes.
Actual coverage, timing, work, full traffic and entitlement are **not**
proved reachable. The passive closing-stock and reduction calculations
do not need those future tests.

## How far does total failure extend?

The [serial result](../serial-conservation/README.md) and
[implementation notes](../../src/ledger/CONSERVATION.md) distinguish
loss of secrecy or spend authorization from loss of the mathematical
connection between debits and credits. Theft with unchanged totals is
outside this inflation question. If the checked equations remain exact,
the conditional credit proof still applies even if secrets are known.
The public backing identity alone says nothing about false private
amounts passing as true.

Two independent limits clarify what would have to survive.

1. For the existing ordinary funding projection, two positive outputs
   from a 16,500-atom input and one-atom fee can be (8,250, 8,249)
   or (8,249, 8,250). Without the amount link the same projection also
   permits the claim (8,250, 8,250). The extra atom is inflation.
   `projection_limit` uses the pinned 16-payment example, including
   feasible rings and distinct serials. The full checked equations
   reject this example. No accepted forged transaction is asserted.
2. More generally, suppose two independently usable positions have
   fixed net funding T. For the same entire public transcript suppose
   truthful left amounts x and y are both possible. If each usable
   left claim can coexist with each usable right claim, the maximum
   exposure is at least T + |x−y|. Combine the larger left with the
   larger right. This bound is tight for every interval. A safe exact
   budget T then determines the split mathematically. `diameter`,
   `tight` and `exact_split_decodes` prove this even when the observation
   includes arbitrary metadata. For T = 16,499, supporting every
   positive split this way would require 16,497 extra atoms of slack.

The second result requires independent **coexistence**, stronger than
independent wallet operation. A joint consistency condition can prevent
mixed claims. A first-come shared pot can also cap redemption by denying
a later claim. The first needs a surviving check. The second sacrifices
independent redeemability and does not detect the issuance of excess
claims at validation. The decoder is logical, with no speed guarantee.
These limits apply to the specified interfaces. More general private
ledgers can have different interfaces and assumptions.

[The constructive study](ACCOUNTING.md) gives the public alternative,
its exact joint bound, sequential limitation, pruning requirements and
reproduction instructions.

## Lean theorem counts

At commit `031823c`, XAD contained **1,190 explicit theorem declarations**
across **136 Lean files**. The file count includes support modules.

| Research area | Lean files | Theorems |
|---|---:|---:|
| [Renewal inference](../renewal-inference/README.md) | 83 | 710 |
| [Serial conservation](../serial-conservation/README.md) | 27 | 268 |
| Zero-knowledge pools | 9 | 82 |
| [Pool independence](../pool-independence/README.md) | 11 | 73 |
| [Ordinal serials](../ordinal-serials/README.md) | 6 | 57 |
| **Total** | **136** | **1,190** |

The [kernel replay log](verification.txt) reports 1,880 theorem
declarations for this study and its imports, including lemmas that Lean
generated. That figure overlaps the source count. Counting declarations
alone does not verify their proofs.

Run these commands from the repository root to reproduce the table.
The pattern matches the two declaration styles used at this revision,
including three theorems marked `@[simp]`.

```sh
git ls-tree -r --name-only 031823c |
  awk -F/ '/\.lean$/ { files[$2]++; total++ }
    END { for (area in files) print area, files[area]; print "Total", total }'
git grep --threads=1 -c -E '^(@\[simp\] )?theorem[[:space:]]' 031823c -- '*.lean' |
  awk -F'[:/]' '{ count[$3] += $NF; total += $NF }
    END { for (area in count) print area, count[area]; print "Total", total }'
```
