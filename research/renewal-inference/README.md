# Solo renewal serials with inferred amount bounds

**Research result.** A wallet can renew a receipt alone using a single positive
output proof, with no announced amount band, in a family of numerical histories
starting from genesis. After twelve renewals the same visible history is
compatible with at least **16,474 different starting amounts**. This count
describes one example and one observer. It gives no minimum privacy guarantee
for other users.

The [v15 development node](NODE.md) uses private solo renewal by default.
It preserves ordinary payment shapes and the existing debit serial.
It uses a simpler conservative limit for each solo, with the existing
conversion proof after a reduction. The example above belongs to the
numerical model. It is not a measured distribution of payments on the node.

**Large balances and renewal availability.** The [capacity proofs](Capacity/README.md)
follow a 1,000,000 XAD receipt through twelve modeled renewals. They
also show how two fully funded outputs from one payment can compete
for the same backing, how a wallet can distinguish a bad draw from
an unavoidable shortage, and how repeated splits affect the limits.
The [signed comparison](Capacity/README.md#signed-comparison-on-v15)
checks selected transitions against v15 using sparse synthetic histories.
The general results are conditional arithmetic proofs.

**The trade-off matters.** The original accounting goal calls for exact
transparent master pools. The current node replaces some of those
readings with publicly computed integer bounds. The model proves an
exact conservation identity for the underlying ledger, conditional on
checked payment equations and records. An auditor cannot read every
exact pool balance. The pinned baseline at `e5a540d` serialized `moved`
and used it in the statement and aggregate check. Suppressing that
field alone would still expose the amount through equivalent totals.
The [earlier accounting identities](../ordinal-serials/Privacy.lean)
also recover gross migration as opening prior pool minus remaining prior
pool, or closing current pool plus burns minus its opening and issuance.

**Further research.** Keep the full-width, unquoted solo receipt
as the starting point. Infer a tight enough public bound from authenticated
records whenever possible. After a reduction, apply the
[fee-aware deduction test](Payable.lean) to every slot. If that fails,
an agreed [public ceiling](Ceiling.lean) may still allow the single
column. Record that restriction explicitly. If a wallet needs more,
the general conversion check remains available subject to admission.
A universal rule forcing the smallest cap onto all renewals would
discard much of the benefit.

## Reproduce

From this directory run

```sh
./verify.sh
```

The runner uses Lean **4.12.0** and Python 3 with its standard library.
Set `LEAN` to an absolute compiler path if necessary. It reads the pinned
local Git objects for the XAD numerical model at
`e5a540d1d4c307d283b739b1473c3b0bbe02555a` and the
[earlier ordinal model](../ordinal-serials/README.md) at
`4e0821810548f4f624eca4c72ed1f8dec85d3cfd`. No package downloads.
One worker builds under a fresh `.check` directory and removes that run's
files on exit. Each Lean process uses a 1,536 MiB memory limit. The
twelve closing calculations are checked separately from the proofs
about the shape and contents of the ring records. [Verification output](verification.txt) records the last run.

[Replay.lean](Replay.lean) replays safe declarations against a fresh Std
environment, checks named results, checks the allowed logical axioms and
examines dependencies of the numerical execution and supply proof. Its
declaration count includes pinned imports, definitions and generated code.
[Trials.lean](Trials.lean) and [tests.py](tests.py) compare the two Lean
evaluators with independent integer calculations and exercise boundaries.
The extra test parent states are synthetic. The long history is an induction
over the calendar with a separate compressed Python calculation. No node
mined or downloaded millions of blocks.

### What one payment can reveal

With one known input of `g` atoms and fee `f`, a single output must
receive `g − f`. With two positive outputs, the number of ordered
splits allowed by this equation is `max(0, g − f − 1)`. The
[indexing proof](V15.lean) maps each index to one distinct split
and covers them all. For a known miner share of 16,500 atoms and a
one-atom fee the count is 16,498, prior to additional observations.
The [signed examples](../../BENCHMARKS.md#same-size-payments-in-month-eight)
check three of those splits against the same month-eight test parent.
The 16,474 example above makes additional demands on the receipt
because it must survive twelve two-atom renewal fees.

[The v15 closing proof](V15.lean) also tracks the cumulative reservations,
issuance and paid checkpoint count within a period. A single renewal
rules out a reduction at the end of that period. The [size notes](NODE.md#when-the-longer-form-is-needed)
derive necessary conditions for the conversion form on the paid network.
The same model shows [what the public numbers reveal](NODE.md#does-a-master-need-both-numbers).
Knowing issuance and the closing balance determines the aggregate
reservation. Exact private conservation also requires payment checks.

### Earlier work and the new results

The earlier public debit and pool checks are present at `a6530d7`.
The shared funding relation at `63923d2` and conservation work at
`d536392` precede this experiment. The pinned `e5a540d` format still
exposes individual solo amounts and exact master deductions.
[`4e08218`](../ordinal-serials/README.md) studies private serial lengths.
Here the public numerical view drops the individual quote and derives
limits from authenticated records. The additional index for overlapping
rings is bookkeeping only. It never gives a wallet a second spend marker.

[theorems.tsv](theorems.tsv) lists each local theorem by name and source
line. The count includes supporting lemmas. The number of independent
guarantees is much smaller.

## What changes hands

| Object | Meaning and lifetime | Observable information |
|---|---|---|
| Debit serial | A canonical consumed credit marker. An accepted payment must select a funded source and pass freshness and distinctness. | The marker and the ring remain visible. |
| Renewal serial | An interval of ordinals in the current period's sequence of gross renewals. A payment with receipt `z` and fee `f` gets `[head, head + z + f)`. | The ordered transactions and the sum of their checked target bindings determine the encoded endpoint. The two integer endpoints and their difference stay internal. |
| Slot interval | Inclusive bounds on the value of one issued record. Recompute from the public history and keep spent decoys until their period expires. | All observers can infer the same bounds. These contain no additional secret bits. |

The serial is a position in the accounting sequence, never a new right to
spend or a second payment token. [Serials.lean](Serials.lean) proves that
these positions cover the used prefix exactly once, including the last
payment before a seal. The book resets at the seal and its period number
increments. A concrete name also needs its strand and branch context.
A wrapping physical height alone cannot identify a period.

Scheduled issuance creates funded positions. The pinned
`OrdinalSerial.transport` matches each output and fee position to a unique
input position by cumulative rank, including splits and merges. Ordinary
payments create no cross-period span. A solo renewal consumes its previous
record once and creates a fresh positive receipt in the current period.
Fees enter the miner reward after any permitted burn. An expired position
cannot return through the next table. A reduction keeps only the prescribed
initial part of each receipt. The book, individual amounts and rank
assignments are mathematical witnesses. A node need not enumerate atoms or
transmit any of these witnesses.

## Why the single proof works

1. Verify the existing selector and debit equations for all 16 authenticated
   ring members. Check the one output certificate on `z - 1`. Its range
   gives a positive output with a unique monetary reading. The public fee
   is at least two atoms. The payment equations bind the selected effective
   value to `z + f`.
2. Take the hull of the public value bounds of all ring slots. Intersect
   its lower end with `f + 1`. The unquoted route uses the usual full
   output certificate. A quoted route may additionally limit the gross
   upper end to `f + n` by checking `0 ≤ z - 1 < n` in the same column.
3. Subtract the fee to obtain the next receipt bounds. Propagate ordinary
   inputs by summing their ring bounds and subtracting the fee. Preserve
   both endpoints for a single output. For a split, each child gets zero
   through the whole net upper bound, clipped at the monetary ceiling.
   This conservative rule also covers zero-valued locks.
4. Check the public accounting rule below. When a receipt was reduced
   earlier, verify its effective value by the additional rules below as
   part of the payment check.

The unquoted path needs no new sender-supplied amount, width or cap.
[Payments.lean](Payments.lean) proves the projection exists for the
earlier interpreted scan. [Quotation.lean](Quotation.lean) and
[Column.lean](Column.lean) bind any tighter range to that same verified
receipt. The wallet cannot declare a smaller range as unchecked advice.

## The 16,474 values

[Families/Linked.lean](Families/Linked.lean) and [SoloOnly.lean](SoloOnly.lean)
construct an integer history with no quoted caps. The only spending is
one ordinary split followed by solo renewals. It covers the scheduled
subsidies, exact fees, authentic numerical slot membership, distinct
monthly positions, retained and spent records, expiry and height wrap.

| Quantity | Atoms | XAD |
|---|---:|---:|
| Original miner share | 16,500 | 1.6500 |
| First split fee | 1 | 0.0001 |
| Smallest positive change | 1 | 0.0001 |
| Largest starting receipt | 16,498 | 1.6498 |
| Twelve renewal fees | 24 | 0.0024 |
| Smallest start leaving a positive receipt | 25 | 0.0025 |
| Receipt after twelve renewals | 1 to 16,474 | 0.0001 to 1.6474 |

These are integer choices, including both endpoints. For each
`25 ≤ x ≤ 16,498`, the same public numerical log has one realization
ending with a live receipt of `x - 24` and stock of
`2,073,600,000 + (x - 22)`. The final two atoms go to that period's miner.
Earlier fees are in periods that have expired in this example. A one-atom
receipt cannot afford another renewal.

The experiment covers 13 periods or 4,492,800 master heights on one
strand. The public evaluator gives an inclusive final stock interval of
2,073,600,003 through 2,073,616,480. Constructed histories fill the interval
through 2,073,616,476. No claim is made for the four remaining values.
[Limits.lean](Limits.lean) proves that any always-correct interval
using this same numerical log must include the constructed endpoints.
It also proves that an exact final stock or exact accumulated loss cannot
be a function of this log. Publishing either would distinguish the
histories. In this example the final stock alone recovers `x` exactly.

The proof works for any affordable number `n` of renewals with
`2n < x ≤ 16,498`. The amount ceiling comes from one small miner share.
[Larger.lean](Larger.lean) checks a separate funding calculation using
`m` such shares, `m - 1` ordinary merges at one atom each, one split at
one atom and positive change. For the no-reduction budget studied here
the maximum is `min(16,499m - 1, 91,136,087,137)` atoms. Thus 607 shares
can fund 1,000 XAD with the same proof layout. This is a budget and
encoding result. It does not construct the calendar or rings for those
merges and adds no minimum balance to the design.

### What the observer learns

The observer sees heights, periods, slot lists, output counts, fees,
burns, reward recipients' public slots and amounts, awards, any caps and
the deterministically computed bounds. The observer may even know the
renewals are linked in the example. [Disclosure.lean](Disclosure.lean)
gives an exact inverse calculation for a linked chain with supplied
bands, fees and reductions. A sequence of changing public bands can
narrow the possible starts to just 8,195 and 8,196 atoms.
An exact known input, public side information or later disclosure may
remove all ambiguity. A count of feasible values gives no probability
distribution, entropy estimate or cryptographic hiding guarantee.

Amount ambiguity does not establish source anonymity.
[Rings.lean](Rings.lean) gives a separate local construction in which
each of 16 source positions can correspond to the same numerical sheets
in every affordable round. It assumes one wallet with 15 other fresh
375-atom credits per round, ordinary spending and no intervening reduction.
These are conditions of that example only. The long history fixes the
carried receipt's position. Its public pattern can make that lineage
conspicuous. Neither result proves a realistic decoy distribution or
indistinguishability of keys, markers, masks, timing, proofs or peer traffic.

## Public accounting

Everything here is per strand, in atoms. The pinned parameters are
`C = 184,467,440,737` for capacity, `P = 345,600` blocks per period,
and `L = C - 6,000P - 8·7P = 182,374,487,137` for retained capacity.
The scheduled reward is 264,000 through height `2P` and 6,000 thereafter.
The reference successor wraps `7P` to `3P + 1`.

[Scanner.lean](Scanner.lean) stores intervals for total stock `S` and
the new pool `V`, prior and current issued-record catalogs, remaining
counts and a bound on unassigned rounding dust. Let `I` be the sum of
the inferred gross renewal intervals, `J` the subsidy plus any eligible
prover award and `B` the total burn. Fees are already funded. The prover
receives exactly the checked award and the miner receives exactly
`subsidy + fees - B`. Award eligibility is independently supplied. Its
capacity check precedes the current burn.

For `k` unknown survivors of `N` records with interval endpoints
`loᵢ, hiᵢ`, [Counts.lean](Counts.lean) bounds the remaining value without
identifying the spent slots. Intersect the outer bounds
`[k min loᵢ, k max hiᵢ]` with the following interval for each threshold
`t ∈ {0, 1, 375, 16,500, C}`.

```text
lower = max(0, sum min(loᵢ, t) - (N-k)t)
upper = sum max(hiᵢ-t, 0) + kt
```

With zero survivors the value is zero. Add the previous rounding dust to
this interval to obtain `R`. Compute the gross new pool by intersecting
two independently justified bounds. Interval subtraction saturates at zero.

```text
G = (V + I + J - B) ∩ ((S + J - B) - R)
```

The strict rule accepts a singleton `G` or requires
`G.hi + scheduled subsidies still due this period ≤ L`, alongside the
other payment, reward, height, count and reserve checks. The final master
is included before the seal. The old remainder expires, the retained stock
becomes `min(actual gross, L)` and the next current pool begins at zero.
After a reduction, rounding dust on `k` retained outputs is at most
`max(k - 1, 0)`. It cannot be spent as an output.

[Results.lean](Results.lean) composes payment checking, debit conservation,
reward accounting, the indexed public calculation and the reference
history. Every covered branch satisfies

```text
outstanding live receipts ≤ actual stock ≤ public stock upper bound
public stock upper bound + reserved subsidies ≤ C
total authorized issuance = actual stock + burns + expiry + reductions
```

The strict variant determines the exact aggregate reduction, including
zero. Expiry and total loss can remain intervals. A public alternative
called `receipts` permits a further case at a seal. If `G.lo > L` and
every amount in every issued interval has a unique reduced price for
every possible gross total, the post-cut stock is exactly `L` and each
wallet can use `G.hi` to compute the correct price. The aggregate
reduction may then be hidden as well. This variant relaxes the exact
aggregate disclosure requirement further.

[Prices.lean](Prices.lean) and [Cutoff.lean](Cutoff.lean) prove the
pointwise test by comparing sums of integer floors at the endpoint
denominators. Every term is monotone, so no opposite changes cancel.
When a positive amount is possible, a gross interval straddling `L`
cannot satisfy that test. This is a limit of independently varying the
amounts and total inside the available bounds. Correlations might be
more informative. [FloorSum.lean](FloorSum.lean) and
[Efficiency.lean](Efficiency.lean) verify a Euclidean evaluation with
at most 76 recursion steps per endpoint and bounded intermediate
arithmetic for the specified per-record operation. This gives no
uniform bound on the number of records.

### Admission and failure

- [Dominance.lean](Dominance.lean) preserves admitted histories of the
  previous full-range rule under its `Broad` assumptions.
  [Separation.lean](Separation.lean) proves strict improvement for a
  first-cut family. Two full early periods exceed `L` by 102,312,863
  atoms. Merely allowing the whole monetary range as possible incoming
  value can block the renewal. The slot-derived upper bound admits it.
- [Progress.lean](Progress.lean) proves preservation of room for
  ordinary activity without incoming renewals or extra awards, subject
  to the other checks. This covers burns and scheduled subsidies.
  A valid private balance does **not** guarantee that a renewal or an
  additional award will fit.
- [Offers.lean](Offers.lean) and [FixedOffers.lean](FixedOffers.lean)
  provide an optional fallback. A single renewal can use the room left
  by the parent's current upper bound, the next subsidy and the later
  scheduled subsidies, after reserving any agreed extra allowance.
  A deterministic rule can reconstruct the cap from public context.
  The chosen mode and context still need agreement and authentication.
  Changing them can invalidate a pending proof. A cap can exclude a
  legitimate payment or reveal useful side information.
- In the synthetic stress case the uncapped gross interval crosses the
  cutoff. A ten-atom cap fits. That cap covers only payments of up to
  ten atoms. If a valid payment exceeds the available room, this rule
  offers no general rescue. In particular there is no guarantee of
  renewal before expiry.

### When can a funded receipt miss its deadline?

[Availability/Room.lean](Availability/Room.lean) gives a sufficient
condition for monetary room through the next cut. The upper bound on
stock plus scheduled mining plus a budget for additional awards must fit
under the retained limit. This concerns an otherwise eligible history.
It does not promise a miner will include a transaction.

[Availability/Failure.lean](Availability/Failure.lean) constructs a
numerical counterexample with 5,523,399 earlier solos. A funded 1.65 XAD
receipt can be blocked at every one of the last 327 master positions
through height 691,200. Even disclosing that receipt would not settle
the earlier uncertainty. An earlier private payment of 3,637 or 3,638
atoms puts the two possible final totals one atom apart at the threshold.
The new 16,498-atom receipt then has two different next-period prices,
16,498 and 16,497. [Availability/Information.lean](Availability/Information.lean)
shows why exact positive reduction in this family reveals the earlier
payment as the reported reduction plus 3,637. This is a mathematical
example excluding full traffic and mining constraints.

### Repeating an old reference across rings

[Exposure](Exposure/Book.lean) records which old positions have already
appeared. Relative to a common threshold, a position can contribute
its excess or deficit at most once to the cumulative bound. No real
source is selected publicly. For two independent solos in the same ring
with fifteen 16,500-atom slots and one 30,000-atom slot, the largest
joint debit is 46,500 atoms. Counting the largest twice gives 60,000.
[The example](Exposure/Example.lean) fits the next cut using the tighter
bound. [Hidden.lean](Exposure/Hidden.lean) covers every distinct pair
of selected positions with independently variable amounts from 3 up to
the appropriate slot limit. [Limits.lean](Exposure/Limits.lean) still
admits a blocked family. This refinement has not been activated in Rust.

### Simpler public reservations in Rust

[Reservation.lean](Reservation.lean) studies the sum of per-solo ring
upper bounds. It accounts separately for scheduled issuance, public
backing retired and actual expiry. The unallocated previous budget can
be smaller than remaining old receipts. The sum of both budgets bounds
outstanding value under the checked equations. Each uncertain period
must still leave room for every scheduled miner subsidy with no reduction.
The `ring_price` theorem checks that pricing the largest nominal bound
gives the same reservation as taking the largest priced bound. The
numerical check rejects missing and repeated positions, a nonpositive
maximum net payment and an optional amount cap supplied by the sender. Ring eligibility,
authorizations and payment equations still require separate validation.
[Recurring.lean](Recurring.lean) applies that check to the twelve
closing notices in the earlier example. It compresses the intervening
subsidies and retains only the sixteen positions read at each closing.
The first two reservations are 16,500 atoms. They fall by two atoms
per renewal thereafter. The final gross reservation is 16,480, the
net ceiling is 16,478 and the actual final receipts range from 1 to
16,474. The closing budget is 2,073,616,480 atoms for all of them.
This check concerns the modeled closing decisions. It does not show
that a Rust node replayed 4,492,800 signed masters.

The proof covers an abstract public catalog. It neither certifies the Rust
trail estimator nor proves implementation equivalence. See the [node
notes](NODE.md) for wire and storage costs.

### Recovering a receipt after a cut

[Recovery.lean](Recovery.lean) asks what an offline wallet needs after
a cutoff. Assume the backup holds the right keys, the retained statements
open correctly and the live records have distinct spend markers. Fresh
outputs also have to avoid earlier markers still in the index. The
`recovered` theorem proves that filtering the wallet's opened receipts by
retained markers gives exactly its remaining outputs on any such accepted
branch. At a cutoff, `restore_at_seal` needs only the newly retained
period's records, that period's markers and the public closing budget.
The conversion leaves ownership and markers unchanged. A renewal in the
closing master is included.

The proof treats correct decryption as an assumption and models ordinary
receipts. It does not derive keys or recognize encrypted outputs. The
`collision` example shows why uniqueness matters to recovery. Two
records with the same marker can disappear from the wallet scan when only
one was debited. This can strand value even when monetary conservation
holds. The [signed fixture](NODE.md) separately tests the Rust reader
starting from a pre-payment backup.

## A single column after a reduction

Let `g` be the public upper endpoint at the **prior** accepted seal,
`d = max(L,g)`, and `p(x) = floor(xL/d)`. For every authenticated old
record this equals the actual reduced value. A wallet can compute both
`p(x)` and the unique remainder `xL mod d` from its own receipt. It
needs no other owner's amount or cooperation.

A direct shortcut uses a fixed public deduction for each slot.
[Offsets.lean](Offsets.lean) proves that `loss(x) = x - p(x)` never
decreases. Testing the two endpoints of a slot hull therefore suffices
when the deduction is constant throughout the hull. The deductions may
differ across the 16 slots.

[Payable.lean](Payable.lean) sharpens that test. For a fee `f` and net
certificate width `n`, only values with `f < p(x) ≤ f + n` can pay.
Intersect the raw slot interval with that inverse image and compare
deductions at the resulting endpoints. Empty intersections have a
deterministic convention. Every slot stays in the ring. For a valid
interval the test succeeds exactly when one deduction can serve every
eligible raw amount in that interval.

[Single.lean](Single.lean) proves that a verifier can apply the public
deduction to each normalized binding and check the usual delta rows
against the adjusted bindings. The selected equation lifts to the
natural numbers as `x = z + f + deduction`. The two-sided theorem
`Payable.exact` forces `p(x) = z + f`, even when other slots include
zero or cannot pay the fee. The original source and debit marker are
preserved. The auxiliary rows used to refine the earlier proof are
mathematical witnesses. The actual adjusted rows must be checked and
authenticated. No existing signature is assumed to carry over.

For a positive excess `g - L ≤ 11,052,329` and every raw slot upper
bound at most 16,502 atoms, each positive value loses exactly one atom.
This includes split intervals beginning at zero under the fee-aware
test. At excess 11,052,330, a full-width receipt and fee two fail that
test on `[0,16,502]`. A gross cap of 16,499 restores it for a smaller
set of payments. If any slot fails, the general conversion check still
requires a separately ranged remainder in this construction. These
tests concern the previous price. The next master must independently
pass admission.

### How far a common ceiling goes

[Ceiling.lean](Ceiling.lean) gives a ring-independent option. For a
prior gross denominator `g > L`, put `t = floor(L / (g - L))`.
Amounts `t + 1` and `t + 2` both reduce to `t`, with different losses.
For a fee below `t`, the largest gross cap guaranteed to pass the
constant deduction test on **every possible valid slot interval** is
therefore `t - 1`. Every positive payment below `t` loses exactly one
atom at the previous cut. Narrower authenticated intervals can do
better. No bound on incoming value is needed for this particular
calculation when `g ≤ L`.

| Prior excess in atoms | Common gross ceiling | Maximum net with a two-atom fee |
|---:|---:|---:|
| 1 | 182,374,487,136 | 182,374,487,134 |
| 11,052,329 | 16,500 | 16,498 |
| 11,052,330 | 16,499 | 16,497 |
| 2,092,953,600, the maximum | 86 | 84 |

For a single renewal take the smaller of that ceiling and the available
forward room after the agreed award allowance. If at least 86 atoms of
room remain and the fee is two, the ceiling always covers a net width
of at least 84. This is enough for the standard single-column layout.
The verifier can compute it without a private amount. At the maximum
reduction, a public cap of 86 atoms is only 0.0086 XAD. It substantially
limits both eligibility and ambiguity. In particular, a candidate
interval containing 88 and 89 can need the general route to cover a
gross payment of 87. The ceiling is optional. It proves nothing about
the actual wallet balance, fee availability, probability of acceptance
or the number of likely amounts on a real strand.

## Data cost and uniformity

The following numbers count **packed funding fields only** under the
pinned v14 one-input layout in [digits.rs](../../src/transaction/fail_stop/funding/compact/digits.rs)
and [packed.rs](../../src/transaction/fail_stop/funding/compact/packed.rs).
These calculated sizes exclude the rest of the transaction, relay
framing, signatures and any signaling of an optional rule. They are
independent of measurements of a modified client or the v15 node.

| Case | Funding bytes |
|---|---:|
| Single receipt column, including a successful public deduction | 8,728 |
| Single receipt column plus general prior conversion | 13,689 |
| Earlier two-column comparison without prior conversion | 13,114 |

[Uniform.lean](Uniform.lean), [Greedy.lean](Greedy.lean) and
[Packing.lean](Packing.lean) prove contiguous representation, a
constructive writer and field sizes. For any net width from 73 through
`C`, use 14 base-six digits and two binary digits with public positive
weights. The full range matches the previous plan. The width is the
number of possible positive outputs covered by the certificate, **never
a 73-atom minimum payment**. Below 73 the same strictly positive weights
cannot fit. A shorter plan fits inside the same byte envelope with
padding. Active rows, the public cap and whether conversion is needed
can still be visible. A uniform envelope across these conversion cases
would have to budget the larger size in this design.

[Tables.lean](Tables.lean) proves that an inclusive interval fits in
76 bits, or 10 bytes byte-aligned. That is local payload per stored
pair, excluding indexes, actual runtime object overhead, slot and
authentication data. A million packed byte-aligned pairs take 10 MB.
[Stored.lean](Stored.lean) proves that retaining one raw interval index
and a common seal denominator suffices for both the shortcut and
priced lookups. Keep the survivor count and the aggregate tallies for
the priced table. [Index.lean](Index.lean) and [Fast.lean](Fast.lean)
prove equivalence of the indexed numerical evaluator and the list
specification, including continuation from a validated prefix. This
does not authenticate a snapshot, prove independent bootstrap or
verify rollback across arbitrary reorganizations.

### Signed sizes

[The pinned signed measurements](signed-sizes.txt) include the complete
transactions. Run `./wire.sh` to recreate them against the local Git
reference in an isolated source export. The v14 baseline public solo
measures 11,368 bytes or 16,641 after a reduction. Replacing the 145-byte
projection with tag 10 removes 144 bytes in each case. The new
[development chain tests](NODE.md#reproduce-the-checks) exercise the
modified client separately.

## Scope of the proofs

The arithmetic soundness theorem quantifies over histories satisfying
`Checked` and `Audit`. It uses no computational hardness assumption.
It assumes correct interpreted equations, the stated scalar laws and
encoding, a nonzero direction, `q ≥ 2^254`, canonical records, correct
spent-marker checks and independently determined reward entitlement.
It does not verify the implementation, point decoding, signatures,
authorization, theft protection or privacy under cryptographic failure.
[Limits.lean](Limits.lean) gives an explicit unfunded fee at genesis
that passes the numerical filter alone and cannot satisfy the payment
checks. Running the filter alone would be unsound.

The long history has a separate existence proof at the integer and
reference-ledger level. [Families/Path.lean](Families/Path.lean) spells
out `Realized`, the projection, exact reports and full slot rows. It
does not construct signed proof bytes, prove that all these histories
have identical cryptographic transcripts, or model required minimum
traffic, block packing and wallet decoy sampling. Actual confidentiality
depends on the hiding of the encodings, the user's behavior and other
information available to an observer. The [node](NODE.md) checks public backing and signed payments.
Its conservative reservations can exhaust the available budget.

## Proof entry points

All names below are in the `Renewal` namespace unless explicitly qualified.

| Question | Lean result |
|---|---|
| What does repeated renewal reveal about a million XAD? | [`Capacity.Million.family`, `Capacity.Million.known_floor`](Capacity/Million.lean) |
| Could waiting or different decoys help? | [`Capacity.Outlook.quiet_release`, `Capacity.Outlook.hard_shortage`](Capacity/Outlook.lean) |
| What fraction of the wallet’s possible draws fit? | [`Capacity.Roster.winning_iff`, `Capacity.Roster.counts`](Capacity/Draws.lean) |
| What is the largest sum of limits for a binary split tree? | [`Capacity.Branching.Tree.sharp_upper`, `Capacity.Branching.Tree.sharp_history`](Capacity/Trees.lean) |
| Can funded descendants run out of renewal room? | [`Capacity.Pressure.scheduled_bound`, `Capacity.Pressure.early_nine`](Capacity/Pressure.lean) |
| Do all twelve closing notices fit the simpler budgets? | [`Recurring.compatible`, `Recurring.linked`](Recurring.lean) |
| How does a wallet recover with just retained receipts and markers? | [`Recovery.recovered`, `Recovery.restore_at_seal`, `Recovery.collision`](Recovery.lean) |
| What limits the private principal during a reservation? | [`Reservation.reserve_covers`, `Reservation.prior_allowance`, `Reservation.conservation`](Reservation.lean) |
| Why does a public reservation give the right conversion? | [`Reservation.ring_price`, `Reservation.price_exact`](Reservation.lean) |
| Can an earlier full-range scan be rendered without a cap? | [`no_extra_data`](Payments.lean), [`dominates`](Dominance.lean) |
| What proves an actual improvement at the first cutoff? | [`strict_gain`](Separation.lean) |
| Which checks justify debits and the gross bound? | [`Report.debits_paid`, `Report.gross_exact`](Evidence.lean) |
| How does a checked step preserve the ledger? | [`Report.install_step`, `Report.losses`](Refinement.lean) |
| Why does any accepted history conserve value? | [`verified_execution`](Results.lean) |
| What prevents ordinal reuse within the active period? | [`Serials.disjoint`, `Serials.append`, `Serials.serial_history`](Serials.lean) |
| Do different realizations cause different numerical decisions on the same suffix? | [`no_extra_numeric_observation`](History.lean) |
| How are the starting balances constructed? | [`Families.one_public_history`](Families/Linked.lean), [`alone`](SoloOnly.lean) |
| Which exact totals would distinguish these histories? | [`Families.no_exact_stock`, `Families.no_exact_total_loss`](Limits.lean) |
| How can the owner compute the general conversion? | [`personal_remainder`, `survives_fee`](SoloOnly.lean) |
| Which prior deductions need one column? | [`Payable.criterion`, `Payable.exact`](Payable.lean), [`Single.one_column`](Single.lean) |
| How large is a common guaranteed ceiling? | [`Ceiling.largest`, `Ceiling.layout`, `Ceiling.admitted`](Ceiling.lean) |
| Which state is sufficient for continued numerical replay? | [`Stored.one_index`](Stored.lean), [`Fast.replay_eq`, `Fast.resume`](Fast.lean) |
