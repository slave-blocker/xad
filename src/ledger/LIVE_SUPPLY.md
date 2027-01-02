# How to check the supply

This page describes the default v18 rules. The [v19 experiment](RENEWAL_CAPACITY.md)
changes the timing of the reserve and how to interpret the public shortfall.

Run `supply 2` to audit strand 2 from its pinned opening. Run
`supply 2 live` to see what the retained master statements alone
establish. Run `supply all` for the total across all eight strands.
All amounts below are whole atoms. One XAD is 10,000 atoms.

## Follow one renewal

Alice renews 100 atoms and pays a fee of two. Bob receives 98. The
miner receives those two atoms along with any other fees and the
scheduled subsidy. Suppose the largest possible source is 200 atoms.
A validator sees a gross debit between 3 and 200 and a commitment to
the amount moved. It never credits a wallet with the spare 100.

The miner earns the scheduled subsidy. The [two provers](../../zerosync/PAID.md)
each earn one atom per master newly covered by their own work. The
checkpoint covers the eight tips. Conservation work checks the public
monetary transitions and can trail the checkpoint. Each first settlement
counts both awards in full. A fee transfers money already in the system.

## Two balances and one total

A strand keeps the preceding period and the unfinished current period.
Each full period has 345,600 masters. Let `A` be the opening stock,
`M` the value renewed since that opening and `I` the miner and prover
issuance since then. At every step the same `M` appears on both sides.

```text
previous = A − M
current  = I + M
total    = A + I
```

[PoolLedger](pools.rs) carries an interval for each of `A` and `M`,
an exact integer for `I` and commitments to the two hidden values.
The maximum possible previous balance and maximum possible current
balance may require different choices of `M`. Adding those maxima
would double count money. The public upper bound on the total is
`A.high + I`.

A commitment is a curve point that represents an amount and a random
mask. Points can be added and subtracted without revealing either
part. A miner sums the commitments to the new renewal outputs and
adds the public renewal fees. Every validator checks this sum against
the payments and updates both pool commitments. No miner needs an
opening key, a private balance database or a second message from Alice.

## What the master signs

Every [master](../block.rs) uses format bits `0x70`. The high bit
indicates merged mining and the low three bits select a strand.
The [pool fields](../pool/mod.rs) have the following sizes.

| Field | Bytes | When present |
|---|---:|---|
| Two 4-byte prover rewards and a 2-byte renewal count | 10 | Always |
| Total renewal fees, upper bound and debit commitment | 68 | Once if there are renewals |
| Limit proof indicator | 1 | Per renewal |
| Public limit and range proof | 1,049 | Per attached proof |

One renewal therefore needs 79 bytes of pool fields, or 1,128 bytes
with a limit proof. The master already states the miner payment.
Subtract its scheduled subsidy to obtain all fees. Each slave summary
binds the body hash, payment and renewal counts and ordered key images.

## Checking a candidate

1. Check the ticket, ancestry, reward schedule and any checkpoint
   claim. Verify every payment and its serial. Recompute the signed
   fee totals, debit commitment and bounds from the bodies.
2. Each renewal must cover its fee plus one positive output atom.
   The [source calculation](../pool/splits.rs) counts distinct ring
   positions and limits both outputs of a split to their shared total.
   The signed ceiling must agree with the [master proof](../transaction/limit.rs)
   slot, including absence. For a declared limit `U`, the independent
   [serial verifier](../transaction/fail_stop/funding/compact.rs) checks
   the new output minus one in `[0, U − fee − 1]`.
3. Add the new minimum to `M.low`. Add the upper limit to `M.high`
   and cap it by the opening stock still eligible for renewal.
   Already locked rewards cannot fund a spend. Reject an empty range.
   The [payment trail](trail/mod.rs) also checks the actual retained
   holds, possible assignments and funding across payments.
4. Reserve room for all scheduled miner rewards through the cut.
   With any renewal, even the highest possible current balance must
   fit after those rewards. A checkpoint claim must also fit. Commit
   the new accounts only after every check passes.

An upper bound can still be loose. An early renewal that moved 100
with a limit of 150 can displace a later 50-atom renewal near the cap.
Different proposals can also compete for the same room. The rules
reduce false rejections without guaranteeing inclusion.

## Expiry, reduction and pruning

The last eligible master moves its renewals before expiry. The
unrenewed part of the old pool then expires. The current balance
becomes the next opening. Before that handoff, the strand must keep
room for a full period of tail subsidies and one maximum checkpoint
award. This leaves a retained limit of 182,374,487,137 atoms.

If public issuance alone exceeds the retained limit, no renewal
can have entered that period. The exact reduction is then the excess
of issuance over the limit. Convert each surviving receipt by
multiplying by the retained limit, dividing by the original total
and rounding down. Separate rounding may leave unspendable residue.

A [boundary](boundary.rs) commits to the opening interval, commitment,
losses, maturity data and authenticated source records. It preserves
which outputs share a payment limit. Local [pruning](compact.rs) keeps
the signed master, output records, fees, payment references and IDs
needed to recheck the attached Curve41417 proofs. A compact restart
relies on local v18 validation pins for the discarded serial proofs.
A fresh audit needs the original authenticated bodies. Expired outputs
cannot return.

## What a full replay establishes

The [retained audit](live.rs) checks the ordered master integers
without opening any commitments. If the preceding period is missing,
it derives a range for imports from that period. The authenticated
opening can give a tighter result. The pinned replay additionally
checks that the accumulated commitments and integer state match
the stored accounts.

The last line of the balance report counts masters where the public
ranges alone cannot guarantee funding for every combination. The
largest gross renewal must fit even the smallest older balance. All
fees must fit the smallest current balance plus the smallest gross
renewal. Failure of either test means the ranges are inconclusive.
An overlapping ring can make an extreme combination impossible.
This count is a diagnostic. Every validator still checks sources.

**Confidentiality.** Exact balances and gross debits are absent from
the wire. Public fees, known rewards, candidate amounts and the
sequence of bounds can still single out an amount. Complete replay
privacy is unproved.

Reading this history again is *replay analysis*. A *replay attack*
tries to spend or collect the same value again. Validators check
spent serials, key images and the settled checkpoint for that branch.
An observer can analyze public data without submitting anything.

**Soundness.** Integer arithmetic checks issuance, caps and possible
balances. Exact serial equations link each declared ceiling to the
selected source after conversion, even if every secret is known.
This result needs correct arithmetic, fixed public parameters and
the actual parent records. The [conservation argument](CONSERVATION.md)
separates that result from history validation and the Curve41417 proof.

**Availability.** One submission is enough for the protocol. Limits,
maturity, contention, fees and expiry can still cause rejection. A
smaller limit can improve admission while revealing more information.
