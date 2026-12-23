# What an exact total can hide

## Statement and observers

Fix one strand, the relevant previous period, fee rule, public history,
ring lists, encoded lengths, batch membership and other public metadata.
Amounts are nonnegative integers in atoms, gross of the fee. Each
accepted opening must equal the sum of the authorized previous-period
debits. An observer remembers everything learned as a miner, wallet or
colluding group, including solutions never broadcast and superseded forks.

Two different goals matter.

1. **Individual uncertainty.** Every honest participant has at least two
   possible amounts given the observer's information.
2. **No extra information.** For two feasible executions consistent with
   the same public facts, coalition data and released sums, the additional
   observed messages have indistinguishable distributions. Before the
   first permitted release this comparison must also allow different sums.

The first condition fails in general. The second can meaningfully be
required even on inputs where the total determines an amount. For signer
ambiguity, vary the real slots as well while holding the public rings and
all other stipulated leakage fixed. No result below proves this stronger
property for the whole XAD transcript.

## Necessary leakage from the output

Suppose even an ideal functionality returns only S. With all but one
amount known, the missing value is S minus the known subtotal. This
holds for any group size, with a single miner and one valid solution.
A transaction count does not certify independent wallet ownership.

More generally subtract known amounts and call the remainder R. If
independent integer intervals [l_j,u_j] are the only remaining restrictions,
the possible values of x_i are precisely the integers from

    max(l_i, R - sum_{j != i} u_j)
    through min(u_i, R - sum_{j != i} l_j).

Necessity follows by bounding the other terms. For sufficiency, start all
other entries at their minima and distribute the remaining slack up to
each maximum in order. The interval guarantees enough capacity to do so.
An empty interval is inconsistent. A singleton discloses the amount.
Even with many honest participants, S equal to the sum of minima forces
every amount. Extra constraints, such as related receipts, can shrink this
interval. The one-cent source grid in this experiment also requires a
granularity check, or equivalently using cents for gross amounts.

For multiple releases, let each row of A indicate which underlying
amounts entered one learned sum. A reissued payment of the same value
must remain correlated where that fact is known. A feasible history
satisfies Ax=s together with bounds, integer constraints and auxiliary
facts. Over unrestricted rationals a coordinate is unique iff its unit
vector is in the row span. In one direction take the corresponding
linear combination of known sums. In the other, the null space is the
orthogonal complement of the row span, so a null direction changes that
coordinate. This latter direction need not give a feasible integer history.
Two allowed nested batches differing by one amount disclose that amount
from their totals alone. Arbitrary exact-size cohorts also give extra
equations. For n+1 participants with all n-element totals disclosed, the
sum of all totals is n times the grand total. Every omitted amount is
then determined. No actual miner needs to realize all such histories for
this to disprove an unconditional guarantee in a model that permits them.

Repetition of the same membership gives the same row. A disjoint fixed
partition, with retries confined to an unchanged cohort, allows at most
one such equation per cohort. This requires a rule across private forks,
wallet restarts and replacements. Canonical ordering on a single accepted
chain is insufficient. Neither block rejection nor expiry erases knowledge.
An incomplete cohort must stall if it cannot retain its members. Near a
cutoff that can mean loss of funds. Automatically reassigning members to
other cohorts trades away the stated bound.

The smallest change to the **privacy definition** compatible with arbitrary
auxiliary knowledge and exact totals is to allow deductions that follow
logically from those outputs and the stipulated prior information. For
actual individual uncertainty one must also restrict the inputs and prior
knowledge. With independent intervals the criterion above is necessary and
sufficient per coordinate. There is no universal safe minimum batch size.

## What work establishes

The production ticket encodes eight tips, one owner point and a nonce.
Its hash selects the strand before master assembly. Any two later bodies
on the selected parent give the same production ticket verifier inputs.
Consequently possession of that ticket alone cannot certify which of
those two bodies was selected before solving. Signing the completed
master binds the later choice. The experimental eight-leaf root addresses
this ordering issue, with a changed RandomX input and an explicit
collision-resistance assumption for the body commitment. Existing
production and merged-mining peers would not recognize this format.

For a separate release argument, let M be all submissions and public
context, S the total, and U fresh solver randomness independent of
(S,M). With ordinary public work a solution transcript T is computed
from M and U, including the successful nonce, computed hashes and any
owner signature. For any fixed M, the conditional distribution of T
does not depend on S. This also holds conditional on success with
nonzero probability given M. Thus I(S;T | M) = 0 in this model.
If two different totals are possible for the same submissions with
perfect hiding, a public solver seeing only these inputs cannot always
return the right one. If the messages already contain the answer in
computationally hidden form, this information-theoretic argument does
**not** exclude a new efficient computation becoming available with work.
It does exclude deriving a missing independent opening from unrelated work.

An independent hash target, a signature proving possession of a ticket
key already chosen by the miner, or simply refusing to call a function
until a flag is set supplies no conditional opening algorithm. A wallet
cannot use a future unknown solution directly as an encryption key at
submission. A specific conditional encryption scheme would need an
encryption algorithm for the future condition, correctness for all eligible
solutions and protection of each individual contribution even after the
solution becomes public. Generic per-row decryption with that same solution
would disclose every row. A timed computation alone gives no identity
between its completion and discovery of the winning RandomX ticket.

Homomorphic addition of commitments permits checking an aggregate opening.
It leaves the aggregate blinding terms to be supplied. Homomorphic
encryption with a separate decryption key leaves the question of who holds
that key, how decryption is restricted to this aggregate, and how the
release time is enforced. A zero-knowledge verification relation alone
does not give a miner the witness. Here the exact aggregate is absent
from the work preimage, so proof of a *particular public total* follows
release. The individual payment proofs can be checked beforehand.

## Masked openings with a roster

For the supported one-input receipts the gross amount x is between
0.01 and 1.64 XAD. The opening is a triple in the additive group

    D = Z/(2^64) × Curve41417 scalar field × audit scalar field.

The second and third coordinates open the ordinary and audit commitments.
The wallet sends its triple plus the signed sum of incident edge pads,
adding at the lower index and subtracting at the higher. Every edge
cancels exactly once in the full sum. At most 1,000 certified inputs
have total at most 1,640,000,000,000,000 atoms, strictly below 2^64.
The modular pad arithmetic does not authorize an overflow. The numeric
ledger independently enforces bounded debits and credit including
subsidy. The experiment checks the ordinary relation and imported exact
audit relation as well as that ledger. Neither a masked message nor its
signature is evidence of a valid amount.

**Ideal theorem.** Condition on the passive coalition's inputs and all
pads incident to it. Suppose the remaining edge pads are independent
uniform elements of D. The remaining shares reveal exactly one triple
sum per connected component of the honest induced graph. To see this,
subtract the known offsets. Every edge then stays inside one component,
so each component sum is determined. Conversely take any two assignments
with the same component sums. Their difference sums to zero within
each component. On a spanning tree route each leaf's difference over
its parent edge using the required sign and remove the leaf, updating
the parent. The root balance ends at zero. Translation by these edge
values bijects pad samples giving identical shares in the two worlds.
This proof is valid for a composite modulus and for disconnected graphs.

The conditioning includes aggregate blinding values. A recipient who sees
all responses reconstructs these *in addition* to the numeric sum. The
on-chain seal instead uses a proof of the ordinary opening and the audit
blinding sum. Equal-sum privacy of the complete commitments, aggregate
blindings, linkable authorizations, transport and proofs is a separate
obligation. This theorem concerns only the pad layer. Real pads use
ephemeral Curve41417 key agreement and domain-separated SHAKE streams
with rejection sampling. Replacing the streams by ideal pads is an
assumption. The code does not establish a joint security reduction,
unlinkability or active robustness.

In the radius-r cycle each participant talks mathematically to r neighbors
on either side, with 2r < n. The endpoints derive each pad independently
from public keys. Disconnecting surviving vertices requires at least two
distinct gaps each containing at least r removed vertices. With fewer
than 2r removals the remaining vertices connect in cyclic order except
possibly across one such gap. For n >= 2r+2, removing the 2r neighbors of
one vertex isolates it. Radius two therefore handles at most three
arbitrary passive removals in the worst case. This is optimal at degree
four since the neighbors of a minimum-degree vertex always suffice
when another vertex remains. Protecting all possible pairs of remaining
honest participants would require the complete graph, n-1 shared-key
computations per wallet. No topology handles a single unknown amount.
A malicious grouping miner has no obligation to select distinct owners.

An authenticated but inconsistent share can prevent settlement. A
signature authenticates who submitted it and does not show which pad
was wrong. Allowing one participant to withhold a required share can
also stall a valid batch. There is no committee fallback or silent
partial settlement in these experiments.

## Reproduction

Run `python3 -B research/horizon/check_privacy.py` from the project root.
The output is in [results/privacy.txt](results/privacy.txt). This checks
12,000 interval projections, all 243 five-coordinate worlds in a short
release history, 192 graph/modulus distributions (including modulus 4)
and deletion sets on 12-member graphs. These are exhaustive small cases,
not empirical estimates of anonymity on a live network.

## Boundary for a single submission

A stronger, scoped impossibility applies with no shared secret state at all.
Condition on a fixed public history. Give the wallets independent amounts
with a product prior over legal choices, and independent private coins
(including any independent private state). Let each wallet's sole message
depend only on those local values and the fixed public data. For any
fixed public messages of positive probability, Bayes' formula factors
the posterior into a product of the individual posteriors. If the total
can always be determined from those messages and independent solver
coins, its conditional variance is zero. By independence this variance
is the sum of the individual conditional variances, all nonnegative.
Hence each individual value has zero conditional variance as well.

This is an information-theoretic result. It neither gives an efficient
decoder nor rules out computational confidentiality. Correlated wallet
state violates the product hypothesis, and correlated amounts need
separate analysis. The ideal pad construction deliberately introduces
private correlations. Public lookup keys plus efficient key agreement
replace ideal correlations only under computational assumptions.

There is also a simple timing lower bound in the response model. If the
only extra information comes from a participant who first checks the
winning ticket and then emits a message, the miner must deliver the
ticket and receive that message. Under any positive communication delay
this cannot be instantaneous at private discovery. If all the information
needed to sum ready-made shares was already sent, the linear cancellation
can occur before discovery. Making the responses conditional on seeing
the accepted chain would change the disclosure event again and is
excluded here.

These results delimit the negative conclusion. The full literal set of
requirements is inconsistent even with perfect cryptography because of
output leakage. For the weaker, conditional notion of privacy the question
of a practical noninteractive opening tied to any winning ticket remains
open. Neither of the two measured alternatives proves global minimality
over all conceivable primitives.
