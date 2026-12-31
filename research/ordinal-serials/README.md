# Renewal serials with private lengths

**A wallet can renew a receipt alone without stating its amount, even in a period with no other renewal.** The proposed serial represents a consecutive span of atom positions. Its endpoints are masked. The wallet certifies how long the span can be. Nodes check that every possible length gives the same reduction before closing the period. Nobody has to come back online to open a total.

Two costs matter. The public audit gives **bounds** on backing and expiry where v14 gives exact amounts. Near the reduction threshold the upper bound can exclude a valid spend or checkpoint award. Exact prices and payouts are preserved for admitted histories. The accepted set can shrink. This is a research alternative to the exact transparent pool interface.

The [verification log](verification.txt) covers Lean 4.12.0, integer simulations and calculated field sizes at XAD `e5a540d1d4c307d283b739b1473c3b0bbe02555a`. No Rust files, ordinary payment shapes, debit serials or signature schemes changed.

## What stays hidden in the experiment?

**Solo only.** The `solo_only` test starts one receipt at 5,300 atoms and another history's receipt at 8,100 atoms. Each history has exactly one renewal per period, no batch, no registration and no extra issuance. The same 16,384-atom ceiling and two-atom fee apply to both. The public integer observations agree at every sampled prefix and seal for 12 periods, while the actual gross and backing differ every time. The two histories do not share the same group encodings.

**Solo and batch.** Consider two histories. Start with separate 16,500-atom miner shares and pay two atoms to split each one. Keep the same batch of 64 receipts in both histories. Change one solo receipt and its private change. Merge two change outputs in each history. In every subsequent period renew the solo receipt and the batch with two-atom fees. Use a common 16,384-atom upper bound per lane. Here and below a lane is one input, one renewed output and one fee.

| Quantity | History A | History B |
|---|---:|---:|
| First solo gross | 5,300 | 8,100 |
| First gross across all 65 renewals | 519,316 | 522,116 |
| Twelfth solo gross | 5,278 | 8,078 |
| Last public backing interval | 2,073,600,151–2,074,664,916 | 2,073,600,151–2,074,664,916 |

All 12 pairs of integer reports agree, including the observations after the solo and after the batch. The exact stocks differ. Even granting a link across all 12 solo spends, **16,360** possible initial values from 25 through 16,384 pass the fee and interval constraints alone. This is a count of possibilities under stated constraints. The count measures only the remaining numerical possibilities. The Python fixture condenses unrelated rewards, uses hypothetical eligible checkpoint awards and omits mining, signatures, ring construction and networking.

A wallet that always picks the smallest fitting power of two leaks more. Starting at 8,195 and repeatedly paying two, the ceiling drops from 16,384 to 8,192 after two renewals. Only 8,195 and 8,196 match that sequence. Use a common ceiling chosen from public circumstances. Keep it stable while possible. If clipping is needed, clip to available public room for everyone with that offer. A 16,384 ceiling is an illustration, too small for a full bootstrap share. A 32,768 ceiling covers that share. Larger receipts need a wider class or the unrestricted form.

## The serial and its lifecycle

Use the canonical branch, strand, period anchor and event order as the namespace. Never use a repeating height alone. Let D be the normalized two-coordinate mask direction of the [v14 funding binding](../../src/transaction/fail_stop/funding/compact.rs). In scalar notation write B(v,r) = (D₀ r, v + D₁ r). Only the group encodings go on the network.

* **Issuance and ordinary transfers.** Keep the existing rules. For accounting, assign each reward slot local ranks from zero up to its value, excluding the upper endpoint. Concatenate selected inputs in order. Partition that many ranks among outputs followed by the fee. The same rank identifies exactly one input atom and one destination. Slots distinguish equal amounts. This works backwards through splits and merges. No atom list or ancestry label travels with a payment.
* **Renewal.** The existing debit marker still retires a source once. Check the same 16-member monetary selection and the same effective price. For gross g, fee f and net n, require g = n + f and n ≥ 1. Compute T from the actual output binding plus B(f,0). At period start the endpoint E is zero. The renewal serial is the ordered pair (E, E + T) in the event namespace. Its mathematical span is [used, used + g). Its last f positions fund the fee. Advance E by T. The sender signs its own increment, ceiling and context. Nodes derive its position from canonical order, so the sender needs no other participant or final block position. An endpoint gives no spending authority.
* **Batch.** Apply the same rule to every member in canonical order, adding each signed fee once. A 64-member record can sum all increments. Each member proves its own length bound. The serial requires no new communication among senders. A batch sums its lane proofs and targets, including each fee once. Existing ferry registration, eligibility and collection remain separate operational requirements for that route. A solo needs none of them.
* **Retirement.** At the seal, count the final block first. Unused prior backing expires. Scale each surviving current receipt by the exact v14 floor rule. Scaling keeps a prefix of each local span. Rounding dust may remain. Start the new namespace at zero. Never reissue ranks as spendable claims. Ranks describe transport, while the actual new monetary records remain the ordinary outputs.

The cursor is a derived ordering and audit record. It can be recomputed by addition. A verifier implementing only the supply bound can omit its storage. The new monetary restriction comes from the certified span limits and the cut test. Merely summing commitments supplies neither an integer upper bound nor exact pricing.

## One proof per independent renewal

Choose a public ceiling H with f + 1 ≤ H ≤ C, where C = 184,467,440,737. In the compact version, prove the normalized output minus one lies in [0,H − f − 1]. This is exactly the same group expression as T minus B(f + 1,0). The one proof establishes both the receipt range and the serial length range [f + 1,H]. The separate previous-cut conversion proof still uses its own exact remainder bound. See [Compact.lean](Compact.lean) and [one_proof](Endpoint.lean).

A fixed proof shape is also possible. Retain the output-minus-one check with maximum C − 1 and prove B(H,0) − T lies in [0,C − 1] using the opposite mask. The two offsets sum to H − f − 1. Field equality lifts to integer equality by the checked bounds. No guessed amount appears in the verifier. Both columns use the same size for every H. The existing two-column schedule is a layout candidate. The privacy of related masks and the complete proof transcript requires review.

When even the maximum possible migration fits, a block can use [0,C] without any new hint. Exact debit accounting already bounds the sum by the remaining old backing. Keep the ordinary full-range receipt proof in this case. A singleton range is an explicit public fallback. Never convert a private request to it silently.

| Candidate | Public information | Consequence |
|---|---|---|
| One transferable number per atom or public denomination | Count or sum per spend | Exact gross, substantial data or linkable change |
| Existing debit marker plus a fresh opaque identifier | Uniqueness, no checked width | Cannot price a cut from identifiers alone |
| Endpoint with exact public expiry or executable exact close | Period total or successive prefix differences | Exposes a lone renewal or each incremental amount |
| Endpoint with full uncertainty | Event, fees, rings and possible migration up to C | Works when total public stock including reserved subsidies fits below the threshold |
| Endpoint with certified width | Same metadata plus a public range | Usually more room for renewals. A wide early range can consume the available margin |

### Funding proof size

[layout.py](layout.py) reproduces the v14 [digit layout](../../src/transaction/fail_stop/funding/compact/digits.rs) and [packing widths](../../src/transaction/fail_stop/funding/compact/packed.rs) for a single input without a prior reduction. The baseline selector and funding range occupy 8,728 packed bytes. The two-column version occupies 13,114. A replacement single column with fee 2 and H = 16,384 occupies 6,153. With H = 32,768 it occupies 6,296. A common fixed outer size could pad the smaller version. The layout calculation assumes the new bound selects the same v14 digit planner. The `one_proof` theorem proves the monetary range implication and leaves byte-level integration open. Padding cannot conceal a published ceiling. No signed wire size, proof generation time or privacy property was measured.

## Public arithmetic and exact prices

Keep the public interval S for all backing and V for current backing. Each starts at [0,0]. Start the cursor anew at each seal. For each frame sum the certified bounds into [a,b]. Recompute fees F and registration burns B from the evidence. Independently validate the checkpoint entitlement p. Enforce the parent reserve against the upper total before counting this frame's burn. For issuance J = subsidy + p the miner gets subsidy + F − B and the prover gets p. Renewal fees are included in gross. They never increase J.

With natural subtraction saturated at zero on lower bounds, compute

```text
S' = [S.low + J − B, S.high + J − B]
V' = [V.low + a + J − B, min(V.high + b + J − B, S'.high)]
L  = 182,374,487,137
```

Actual debits precede credits. A burn must be covered by current payment fees. A block must fit the post-step mining reserve. If V' is uncertain, require its upper end plus scheduled subsidies still due through this period to be at most L. This leaves room for the remaining scheduled mining rewards without assuming future migration, awards or burns. It proves no liveness property about miners.

At a seal, V' is either exact or entirely below or at L. Thus the reduction equals max(0,V'.high − L). In a positive reduction the true denominator is known. Every amount w becomes floor(w × L / V'.high). Otherwise keep w. Expiry is bounded by

```text
[max(0, S.low − V.high − b), max(0, S.high − V.low − a)]
```

The new S clips both ends of V' to L. Reset V and E to zero. A period of exact transfers can recover exact closing stock even with an uncertain opening. Width does not accumulate forever. The excess of the current upper bound over actual current backing is at most the sum of widths added since reset. Upper bounds are never spendable.

The first period has no old inputs. At the first actual cutoff, even zero prover issuance and zero burns leave the all-renewed projection 102,312,863 atoms above L. The completely unrestricted range therefore fails that test. A bounded second period followed by an unrestricted third succeeds in the fixture.

### Limits under load

[exact_threshold](Privacy.lean) proves that a reduction is constant on a nonempty integer interval precisely when it is a singleton or its maximum is at most L. Additional knowledge can narrow that interval. The experiments checked 4,959 intervals around L. For a final solo with fee two and 10,000 atoms of public room, a fixed 16,384 ceiling admitted none of the 9,998 values that fit without a reduction. The next power of two admitted 8,190. A common ceiling clipped to 10,000 admitted all 9,998. This tests one step, with known prior room. It gives no network-wide admission rate.

An early small payment with a large ceiling can consume the entire remaining margin. Enforce class policies and budget ceilings against public room. Even that cannot eliminate strategic congestion. A later exact renewal cannot generally undo earlier uncertainty. Some genuine renewals or prover awards may be excluded, potentially causing expiry. An accepted positive reduction remains exact. A reduction in which earlier uncertainty persists is outside this design. Treat this as the principal deployment blocker.

## What was proved and what remains

[Ledger.lean](Ledger.lean) proves that each admitted frame refines a reference monetary step. The proof reconstructs the exact prior and current balances as mathematical witnesses. These balances are absent from public admission. [conservation](Ledger.lean) proves the following for every finite branch from genesis.

```text
outstanding credits ≤ actual backing ≤ public upper backing
public upper backing + mining reserve ≤ C
authorized issuance = actual backing + burns + expiry + reductions
```

The last line uses cumulative actual losses. An independent public observer can bound them and verify the checked equations. Exact integer loss reports would undo the privacy gain. For an opening A, exact expiry X gives period migration A − X. Exact closing stock K and reduction R give migration K + R + B − J using period sums. Running an exact public zero-migration close on successive prefixes would reveal each difference. These limits apply under the indicated observation interfaces. They are not general impossibility claims.

[Ordinals.lean](Ordinals.lean) proves coverage and uniqueness of rank transport. [Endpoint.lean](Endpoint.lean) connects the serial to checked single and paired payments, swaps, one-lane renewals and 64-lane batches. [Privacy.lean](Privacy.lean) proves the disclosure limits, expiry bounds, repeated band constraints, disjoint spans and a later rounding example. At a cut [seal_reset](Ledger.lean) retains the scaled current inventory and recent debit markers. Local pruning requires the validated boundary, actual surviving records and markers, price, interval state, authenticated evidence needed for replay and reorg data. A fork replays from a common sound state. The proof supplies no authentication of an arbitrary snapshot or independent recovery from discarded witnesses.

Monetary soundness uses exact decoded equations, fixed nondegenerate parameters, correct arithmetic, canonical parent records, fresh markers and correct issuance and burn authorization. Giving a spender every secret does not invalidate these integer implications. Accepting false equations or a substituted history does. No purely public range can certify arbitrary private receipts in that stronger failure model. [independent_receipts](Privacy.lean) shows why two distinct exact splits cannot share the same independently verifiable receipt interface under universal conservation.

Confidentiality depends on hiding the normalized coordinates, masks, selector and other transcript information. In the same fixed scalar interpretation the very same binding fixes a unique amount. No statistical or computational privacy theorem is claimed. Fees, timing, expiry, order, known change, ring membership, denominations, spent evidence, external knowledge and correlated ceilings can still identify a receipt. The design adds no real-slot field. It does not establish 16 plausible spenders. The simulations compare integer projections only.

A protocol experiment would have to replace the gross openings in [solo](../../src/transaction/expiry.rs) and [ferry](../../src/transaction/renewal.rs) validation, including the collector's gross reconstruction. It would also have to change master accounting, packing, retained trails, maturity checks, wallet bounds, snapshots and public supply reports. Keeping any exact migration channel defeats the change. The existing proof of the public pseudo-output total cannot simply be left in place. A full integration must separately check consistency of ordinary and monetary openings, authorization, relay and consensus. None of those changes were made here.

## Reproduce

From the repository root with local Git history, Python 3.10+ and Lean 4.12.0, run

```sh
bash research/ordinal-serials/verify.sh
```

Set `LEAN` to an absolute executable path if needed. The script reads pinned modules from local Git, uses one worker, writes only inside the ignored local `.check/` directory and replays safe declarations against a fresh Std environment. [tests.py](tests.py) uses transparent integer coordinates and independent monetary fixtures. No production keys or network access are needed.
