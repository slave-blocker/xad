# From one debit to eight supply limits

For the active reserve, protected conversion and cutoff induction,
see the [v19 accounting argument](RENEWAL_CAPACITY.md).

A serial answers **can this source pay twice?** The amount equations answer
**how much can it pay?** The public accounts answer **how much backing
survives this master?** All three checks matter. A graph of possible
sources cannot establish the amount of a private receipt by itself.

## What Lean checks

The [local archive](../../README.md#local-tests-and-research) contains
the v19 arithmetic proof in `research/renewal-v19/Renewal.lean`.
It covers the renewal budget and conversion under explicit funding
and count assumptions. The following theorem names refer to the earlier
`research/zero-knowledge-pools/` model. Those proofs cover the earlier
equations and do not certify the full v19 transition.

1. **Can the public counters exceed the cap?** `Accounts.public_bounds`
   starts at zero and uses integer comparisons alone. At each step the
   displayed upper bound plus the reserve for future miners fits the
   strand cap. `Accounts.network_bounds` adds all eight, even at different
   heights. This holds even if someone supplies misleading numbers that
   pass the comparisons.
2. **Do the spendable credits fit those counters?** `Execution.network`
   starts with the checked payment equations and the records of the
   branch. It bounds unspent credits by the backing, the backing by the
   displayed upper bounds and their sum by the eight-strand cap. It
   also accounts for every atom of issuance, expiry and reduction.

The first result stands on its own. The second needs a reliable link
between a private payment and an integer debit. Knowing the setup
scalars leaves the equations in force. Accepting a false equation or
substituting a different history would remove a premise of the proof.

## Claim and assumptions

Take one consistent branch per strand, starting at zero. Use canonical
decoding, the checked public parameters, exact field, group and pairing
arithmetic, and the actual ordered parent records. Each checkpoint
must refer to the branch positions and prior settlement actually seen
by its ticket. A pruned node needs the validated boundary, including
the original records of the slots it reads. A digest alone cannot
establish that premise if the history it authenticates can be replaced.

The model computes the funding limits, the locked miner subsidies and
the payment for newly covered masters. It checks which credits can be
spent once and how fees reach the coinbase. The local verification
script translates selected Rust expressions into Lean. The translator,
the interpretation of records and the remaining Rust implementation
still need review. The result is a proof about the stated checks,
with no end-to-end certification of the executable.

The [payment verifier](../transaction.rs) checks the [range proof](../crypto/range.rs)
and the [monetary proof](../transaction/fail_stop/funding/compact.rs)
separately. The earlier theorem uses a fixed, nondegenerate
amount encoding in `research/serial-conservation/Xad/Encoding.lean`.
The interval argument below assumes valid funding relations.

There is a separate, unconditional integer identity **for the public
accounts** given the public inputs. If history can be substituted, an
unearned checkpoint reward can be authorized, or the amount equations
themselves can be made to pass when false, that identity alone cannot
certify every confidential balance. For example, spending 100 atoms with
a one-atom fee leaves room for 99 atoms of outputs. Without a reliable
link to the private credits, the same public carry and fee would be
consistent with someone claiming outputs of 50 and 50. This illustrates
the missing information. It is not a passing transaction.

## 1. Count the source once

[Ring validation](../protocol.rs) restricts each ordinary input to the
current period and each renewal to the preceding period. The
[compact verifier](../transaction/fail_stop/funding/compact.rs) loads
the actual 16 credit records for each ring. Public reward slots have
their validated integer amounts. Private outputs carry two points.

Use scalar coordinates relative to the group generators for this
argument only. Let `(b0,b1)` be the direction returned by
`Binding::hidden([1,1])`. The amount verifier requires nonzero `b0`.
A [normalized binding](../transaction/fail_stop/funding.rs) for value
`v` has coordinates `(b0 r, v + b1 r)`. Thus every binding has a
unique projected value

```text
value(X,Y) = Y − (b1 / b0) X
```

The projection is linear and removes the mask. No node needs to compute
these scalar coordinates. A [wallet opening](../output.rs) must reproduce
the binding, and an ordinary opening must reproduce the debit key.

In [read_slots](../transaction/fail_stop/funding/link/compact.rs), write
`w_i = Y_i − b S_i` for the projected selector weights. The implicit
last slot makes their sum one. The header and shift equations allow
subtraction of the first slot equation times the header slope from
the second. This gives `(t − i) w_i = 0` for a single common `t`.
The 16 indices are distinct in the field. Exactly one weight is one
and all others are zero.

The same weights occur in every row. Subtracting the masked row times
`b` from the value row cancels the shared correction. The selected
source's key `K`, serial `S` and amount must satisfy

```text
a G = K                 a S = G
value(selected) = value(target)
```

The [two-ring verifier](../transaction/fail_stop/funding/link/compact/total.rs)
checks both key and inverse pairs separately and the last equality on
the **sum** of the two sources. Its target is outputs plus the fee.
These are monetary selections. Identifying them with the CLSAG signer
would require a separate authorization argument.

The equations force nonzero `a` and exactly one serial for a given key.
[Serial markers](../transaction/fail_stop/funding/serial.rs) store the
canonical point in a namespace disjoint from key images.
[Effects](../transaction.rs) rejects repeats within a payment, against
the parent and across the block. The mempool checks its own pending set
too. Even two outputs sharing a debit key cannot increase the spendable
total by sharing a serial. The same source can be selected at most once
while it lives. The [wallet](../wallet/mod.rs) checks both serial and
key image.

A swap lock has no ordinary debit key. Claim and refund share one
consumed output ID. Both use the same validated lock binding. The two
`verify_swap` equations force the residual after output and fee to be
a multiple of the mask direction, since the multiplier is nonzero.
The projected residual is zero. Locks settle within their funding period.

## 2. Bound every new credit

Field equality needs a range argument. Here is how the
[digit verifier](../transaction/fail_stop/funding/compact/digits.rs)
establishes it independently of the Curve41417 range proof.

1. Divide the advertised power coordinates by the corresponding nonzero
   setup scales in the argument. The setup and proof recurrences give
   `P3 = t P2`, `P4 = t P3` and `P4 = P2²`. The last relation uses the
   separately checked square scale. Both `P2` and `t` are nonzero, so
   `P2 = t²`. The remaining one-step and two-step recurrences give
   `P_i = t^i` for every power used.
2. In one row, let the two leading scales be `l,m` and their common
   geometric ratio be `a`, as checked by `KeyRow::import`. Divide each
   factor by its leading scale. `KeyRow::verify` checks every coefficient
   of the product of these two monic polynomials. By the binomial
   expansion in `targets`, the product is exactly
   `∏ (X + a t² + t c_i)` for the row's centered alphabet entries `c_i`.
   Unique factorization forces the degree-`k` factor to take a submultiset
   of size `k`. The other factor takes the remaining `r` entries.
3. Let `D` be the sum of the selected centered entries. The first
   coefficients are `l(k a t² + t D)` and `m(r a t² − t D)`.
   The setup checks `l u − m v = 1`. Their weighted combination with
   `u,v` is therefore `(l k u + m r v) a t² + t D`.
   The checked projection correction cancels the first term. Subtracting
   `b1 / b0` times the first binding equation from the second cancels
   the link and the remaining pad. Dividing by `t` leaves
   `value = max / 2 + Σ weight × D`.
4. `Alphabet::new` enumerates **every** size-`k` subset and checks that
   `D = digit − (radix − 1)/2`. Every digit is represented.
   `Schedule::places` starts with one covered integer, zero. Each next
   positive weight is at most the number covered, so the translated
   intervals touch or overlap. Their final size must equal `max + 1`.
   Consequently the centered offsets cancel exactly and the value is
   an integer in `[0,max]`.

Ordinary credits prove this for `value − 1` up to `CAPACITY − 1`.
Swap settlement checks `[0,CAPACITY]`. On a reduction the old amount
is selected first, and a separate range check enforces

```text
offset = 3 × (before − kept)
kept × old + offset = before × (new + fee) + remainder
0 ≤ remainder < before
```

This is exact floor division. Each amount, fee and ratio component is
bounded by strand capacity `C`. The intermediate values satisfy
`2 C² + 4 C < 2^78`. The scalar modulus exceeds `2^254`.

### The renewal limit

The **actual monetary debit** is the effective integer value of the
source selected by the serial equations. Call that value `D`, the
one new credit `N` and the public fee `F`. For every accepted renewal
with a declared gross limit `U`, the modeled equations imply

```text
D = N + F
F + 1 ≤ D ≤ U
```

The [normal wallet](../transaction.rs) needs no declared limit. An
independent signer can choose one before signing.
The [decoder](../transaction/wire.rs) reads it from the renewal nonce.
The [verifier](../transaction/fail_stop/funding/compact.rs) requires the
same limit in the master slot and checks `F < U ≤ C`. The ordinary
output proof would only establish `1 ≤ N ≤ C`. A limited solo instead
uses the same two coordinates as the debit equation to prove

```text
0 ≤ N − 1 ≤ U − F − 1
```

The [single-column schedule](../transaction/fail_stop/funding/compact/digits/single.rs)
uses digits with 27, nine or two choices. Even when `U = F + 1`
and no digit is needed, the two binding equations force the offset
to zero. Adding back one and the fee gives the asserted interval.
The selector fixes `D` directly for unchanged units. For a reduction
the bounded remainder fixes the exact quotient above. Both cases
use the very same `N + F`. Without a declared limit, the selector
still restricts the debit to a candidate from the parent.

The Lean theorem `ZeroPools.DebitLimit.declared_upper` does not assume
that a Bulletproofs+ proof is sound, that any scalar is secret, or
that a wallet supplied the true amount. The separate [master proof](../transaction/limit.rs)
is still checked. An arbitrary opening of its Curve41417 point does
not define spendable value. Only a credit that agrees with the
monetary binding can be spent in this model.

For several renewals, `References.interval` uses all the referenced
slots. The [parent calculation](trail/records.rs) checks every possible
single input or pair of distinct inputs for an ordinary payment. Two
outputs of the same payment share one limit. It subtracts the fee once
and checks that the stored limit covers the result. A solo uses its
own renewal ceiling. The same check runs before relay and acceptance.

For example, two positive outputs with a joint limit of 101 atoms
can each be worth at most 100. If only the second output appears after
pruning, its saved position and limit still give 100. If both appear,
their combined limit stays at 101. Repeating an output as a decoy adds
no capacity. `SlotIndex.complete` checks how the node counts each
slot once. `Retention.complete` checks that the saved records give the
same ceiling as the full records, even after a reduction.

## 3. Induct over the public accounts

Let `P` and `Q` be the older and current backing at a particular
opening of the commitments. Let `M` be the exact sum renewed in one
master after any conversions. Let `F` be the validated fees and `J`
the authorized issuance. The [miner](../protocol.rs) earns 264,000
atoms at heights 1 through 691,200 and 6,000 per master thereafter,
plus `F`. The [checkpoint verifier](../zerosync/consensus.rs) checks
any award against all eight ticket histories and the prior settlement.
Only the [paying strand](checkpoints.rs) pays for new coverage.
The public counters alone cannot authenticate that history.

[Block validation](../block.rs) recomputes the signed fees, aggregate
commitment and limits from the bodies. Each renewed receipt contributes
at least its fee plus one. Floor conversion is monotone. For a pair of
positive outputs with a shared nominal limit `S`, either alone can
contribute at most `q(S − 1)`, using the [receipt conversion](RENEWAL_CAPACITY.md#what-a-receipt-is-worth).
Together they contribute at most the smallest of `S`, twice that single
limit and `floor((kept × S + 2 × offset) / before)`. The
[split calculation](../pool/splits.rs)
uses these two increments once per distinct group. The largest `n`
increments cover any assignment of `n` distinct inputs. The sum of
the individual row ceilings also covers that assignment, so the
smaller of the two bounds is safe under the stated assumptions.

The code takes the first unused increment as a cutoff. It counts that
cutoff once per renewal, then adds the excess of each increment above
it. This gives the sum of the largest increments, including ties.
Every cutoff gives a safe upper bound. A loose bound can increase
the public conversion excess. `Native.tight_cost` proves when the result is exact.

`Execution.derive` combines this interval with the maturity check.
It follows the youngest reward slots across a cut and counts only
the subsidy they still cover after rounding. `Payments.charges`
derives the available funds and fee coverage from distinct unspent
sources. The proof uses no wallet observations.

The [native checkpoint check](../zerosync/consensus.rs) recomputes
the forward step on each strand. When both tips survive, the step
must match the number of retained masters between them. Once the older
tip expires, rotating height labels may lose whole laps. A prover can
then receive less than the full elapsed count. `Awards.no_extra_lap`
shows why the step cannot overpay an ordered branch. The checkpoint
number selects one paying strand, which remembers its latest settlement.

The [conservation batch](../zerosync/conservation.rs) has its own cursor
on every strand. It starts at the later of the previous cursor and the
oldest retained boundary in the captured view. A discarded gap earns
nothing. Each end lies between that start and the corresponding checkpoint
tip. The ledger compares both endpoints to links built from the signed
master IDs, monetary inputs and public accounts before and after each step.

`Awards.no_double_payment` proves that paid conservation work plus expired
gaps equals the movement of that second cursor. `Awards.once_per_master`
counts the payments for any one native position on a strand. Each role
can earn at most one atom for that position. `Execution.lanes` bounds
conservation payments by checkpoint payments and checkpoint payments
by the number of masters reached. The two rewards share the original
per-master allowance and have separate coinbase slots. Fees remain
outside both rewards.

Count each unconsumed credit at its effective value. Ordinary payments
replace current inputs by new credits less fees. Renewals remove `M`
of old claims and create `M` less their fees in current claims. The
miner receives every fee once. Before expiry the exact balances obey

```text
P' = P − M
Q' = Q + M + J
P' + Q' = P + Q + J
```

The [ledger](pools.rs) combines the lower and upper limits on cumulative
renewals with the common opening range. Distinct mature sources ensure
the true cumulative amount fits the available opening. Intersecting
the upper bound with that opening cannot exclude the real value.
A lower bound that exceeds the opening is a contradiction. Bounding
the total uses the opening plus issuance, so choosing the maximum
of each pool independently cannot inflate the total.

At the cut `E = P'` expires. The exact backing retired is
`R = max(0, Q' − RETAINED_LIMIT)`. The next opening is `Q' − R`,
with no current balance yet. Conversion uses the public upper bound
on R. The [conversion proof](RENEWAL_CAPACITY.md#proof-of-the-conversion-bound)
shows why the sum of converted claims fits the new backing even with
a separate protected offset on each receipt.

```text
old backing + J = new backing + E + R
```

Between cuts `E = R = 0`. The identity applies to each consistent
opening. A header can bound `E` even when its exact value is unknown.
The [retained audit](LIVE_SUPPLY.md) compares both the old and surviving
periods before discarding data. Spent markers outlive every source
they retire. A reorganization applies the same checks to the replacement
branch. Local pruning relies on the previously validated records.

The supply report counts rewards from the retained masters only.
`Execution.issuance_report` shows that adding back the miner and prover
rewards of the discarded masters recovers cumulative issuance. A coin
can outlive the master that issued it if its owner renews it in time.

The [capacity](../amount.rs) is 184,467,440,737 atoms per strand.
Eight times that at 10,000 atoms per XAD gives **147,573,952.5896 XAD**.
This is an upper bound on simultaneous public backing. Scheduled mining
reserves tighten it at individual heights. Tail issuance continues.

## 4. What triggers a halt

A bad transaction or proposed master fails validation without halting.
The [node](../node.rs) checks committed pool totals and the latest
master on relay, clock ticks and chain changes. An inconsistency triggers
a local replay. A full `supply STRAND` or `supply all` audit can also
find a mismatch outside the tip check. A confirmed contradiction stops
the node on all strands. A [notice](../safety.rs) contains only a tag,
strand and tip. Connected peers replay their own accounts at that tip.
Unrelated branches, healthy peers and isolated nodes need not halt.

The incremental [trail](trail/mod.rs) still checks public feasibility.
A free eligible source needs no search through older assignments.
Overlapping choices can require reassignment and shared funding checks.
Local template assembly reuses the admission check for a single payment
when the ticket imposes no stricter ages. Combined payments are checked
together. Block acceptance independently checks the entire candidate.
Neither the serial proof nor the stock identity requires reconstructing
the payment graph. A full trail replay is a separate diagnostic.

These conclusions concern the monetary checks. Other consensus rules
can reject a balanced block. Other safety proofs can halt a balanced
node. Passing these tests cannot establish uninterrupted service or
detection under arbitrary verifier or stored-history failure.

## Reproduce the checks

Restore the [local tests](../../README.md#local-tests-and-research). Use the
repository's Rust toolchain and cached dependencies.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
bash research/zero-knowledge-pools/verify.sh
cargo test --release --locked --offline --lib rejected_money_never_changes_the_parent
cargo test --release --locked --offline --lib -- pool:: ledger::pools:: ledger::live:: ledger::trail:: ledger::boundary:: zerosync::consensus::
cargo test --release --locked --offline --lib -- transaction::tests::privacy transaction::fail_stop::funding::compact::digits::
cargo test --release --locked --offline --lib wallet_to_block -- --ignored --test-threads=1
```

The accounting tests inject local corruption, verify peer replay and
check that a failed transition leaves the parent unchanged. The wallet
test runs RandomX, sends the four plain payment shapes, synchronizes
two nodes and compares balances and spent markers after pruning one node.
