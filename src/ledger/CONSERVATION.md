# From one debit to eight public balances

A serial answers **can this source pay twice?** The amount equations answer
**how much can it pay?** The public accounts answer **how much backing
survives this master?** All three checks matter. A graph of possible
sources cannot establish the amount of a private receipt by itself.

The [earlier report](../../research/serial-conservation/XAD-Serial-Conservation.pdf)
and [Lean package](../../research/serial-conservation/README.md) cover
the original serial accounting model. The [reservation model](../../research/renewal-inference/Reservation.lean)
separates the public backing in v15 from the exact hidden transfers.
These models assume checked equations and records. They do not certify
the Rust implementation or every cryptographic assumption.

## Claim and assumptions

Take one branch per strand, starting at zero. Assume correct execution,
canonical decoding, the checked public parameters, exact prime-order
group and pairing arithmetic, and the actual parent records at each step.
Assume the miner and checkpoint rewards are the amounts authorized by
the issuance rules. For a node starting after a cut, this includes a
correctly validated boundary and its source records.

Also assume the monetary equations bind each accepted credit to one
integer value, each debit consumes a distinct valid source, and the
public limit for every ring position covers its true value. Under these
conditions the total outstanding credits on a strand are bounded by the
sum of the public budgets. Who can authorize a spend, privacy and renewal
availability are separate questions.

The [payment verifier](../transaction.rs) checks the [range proof](../crypto/range.rs)
and the [monetary proof](../transaction/fail_stop/funding/compact.rs)
separately. The earlier theorem uses a fixed, nondegenerate
[monetary encoding](../../research/serial-conservation/Xad/Encoding.lean).
The reservation argument below assumes valid funding relations.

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
kept × old = before × (new + fee) + remainder
0 ≤ remainder < before
```

This is exact floor division. Each amount, fee and ratio component is
bounded by strand capacity `C`. The intermediate values satisfy
`2 C² + C < 2^78`. The scalar modulus exceeds `2^254`.

## 3. Induct over the public accounts

Let `P,Q` be the previous and current public budgets, `D` the sum of
renewal reservations, `M` the actual converted amounts spent in those
renewals, `F` all transaction fees and `J` authorized issuance.
The [miner schedule](../protocol.rs) pays 264,000 atoms at
heights 1 through 691,200 and 6,000 per master thereafter. On the paid
network, [coverage](../zerosync/consensus.rs) is recomputed against the
ticket's eight histories and the prior settled checkpoint. The
[paying strand](checkpoints.rs) checks that the amount is zero or the
eligible new coverage, at one atom per master. A public balance replay
checks the numerical bounds and reserve. Authenticating checkpoint
history and eligibility also requires the consensus checks.

[Block validation](../block.rs) recomputes the signed fees and each
[reservation](../transaction/expiry.rs) from the payment bodies and
authenticated sources. For an eligible source, conversion rounds down
and is monotonic. Taking the maximum over its ring therefore ensures
`M ≤ D` under the source-limit assumption. The [pool transition](pools.rs)
checks ordered positive deductions, the full current carry, maturity
holds, `D ≤ P` and `F ≤ Q + D`.

```text
P' = P − D
Q' = Q + D + J
```

Count each unconsumed credit at its effective value, even if nobody can
spend it. Ordinary payments replace current inputs by outputs less their
fees. Renewals remove `M` from the old claims and create current claims
less their fees. The miner receives the subsidy plus `F`. This changes
the total by precisely `J` and the current claims by `M + J`. Hence
current claims remain bounded by `Q'` and all claims by `P' + Q'`.
**Old claims can exceed `P'`.** The excess reservation `D − M` has
moved to the current budget. The node never issues it to a wallet.

At a cut, old claims cease to be spendable and `E = P'` of public backing
expires. Only current credits survive. A period containing reservations
must leave room for every scheduled miner subsidy up to the cut. Its
reduction `R` is zero. In the general transition `R = max(0, Q' − RETAINED_LIMIT)`.
If a reduction applies, individual conversions round down, so the sum of
floors is at most the floor of the sum. The new budgets are `(Q' − R, 0)`.
At the first seal and between cuts, `E = R = 0`. The public stock check
uses u128 atoms and this step’s losses.

```text
old backing + J = new backing + E + R
```

All changes are staged. An invalid debit, credit, reserve or arithmetic
result discards the candidate. A valid transition satisfies the identity
by substitution, including on the last permissible renewal. The
[retained audit](LIVE_SUPPLY.md) recomputes the surviving stock before
discarding history. Spent markers outlive every source they retire.
A reorganization applies the same argument to the replacement branch.
Local pruning relies on the exact previously validated records.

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

Use the repository's Rust toolchain and cached dependencies.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --lib signed_master_cannot_invent
cargo test --release --locked --offline --lib -- ledger::pools:: ledger::live:: ledger::trail::
cargo test --release --locked --offline --lib -- transaction::tests::privacy transaction::fail_stop::funding::compact::digits::
cargo test --release --locked --offline --lib wallet_to_block -- --ignored --test-threads=1
```

The [signed master test](../block/packing/tests.rs) changes both sides
of a carry by one atom and checks that the original parent still accepts
a correct successor. The [accounting tests](pools/tests.rs) inject local
corruption and use a test work verifier. The [wallet test](../node/payment_tests.rs) runs
RandomX, sends the four plain payment shapes, synchronizes two nodes
and compares balances and spent markers after pruning one node.
