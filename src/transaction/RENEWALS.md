# Private solo renewals in XAD v18

For the opt-in v19 network see [renewal capacity and cutoff conversion](../ledger/RENEWAL_CAPACITY.md).

A renewal spends one mature receipt from the preceding period and sends
the converted value less a fee to one ordinary address on the same strand.
The owner needs the wallet keys and an up-to-date view of that strand.
Only the owner signs. The recipient and all 15 decoy owners can be offline.

**Why does renewal have an extra check?** Consider a payment received
in month 8. Spending it in month 15 gives both the recipient and any
change the same month-32 expiry date. Renewing it in month 20 gives
the new output a month-48 deadline. Only the second transaction moves
backing to a later period. Either transaction can pay someone else.

## Wallet

Use `coins alice 2` to find a renewable receipt and its last spend height.
Replace `HEIGHT INDEX` in one of these commands with the displayed pair.

```text
renew alice 2 HEIGHT INDEX
renew alice 2 HEIGHT INDEX bob fee 5
```

The first command pays Alice a fresh output. The second pays Bob and
bids five atoms. An address in hex also works. The [wallet](../wallet/renewal.rs)
requires a fee of at least two atoms and a positive net amount.
It chooses 15 distinct passive decoys. All 16 members must be mature
and belong to the same previous period. They may share a month.

**Confirm before expiry.** The wallet’s `renewable` flag checks age,
period and minimum fee. It cannot guarantee that the chosen ring will
fit the remaining backing or that a miner will include the transaction.
The node never switches to a public amount as a fallback.

## What the wallet signs

The [v15 encoder](wire.rs) writes one shared payment statement, one
proof bundle and the input authorization. The last signed byte selects
the [ring rules](expiry.rs). Tag 0 selects a current payment and tag 10
selects a renewal. All other tags are invalid. The node checks that the
source period, number of inputs and outputs, fee and destination agree
with the tag. A claimant cannot turn a current payment into a renewal
by changing the tag.

| Renewal | Packed funding proof | Complete signed transaction |
|---|---:|---:|
| No conversion | 7,918 bytes | 10,414 bytes |
| Conversion after a reduction | 12,498 bytes | 15,306 bytes |
| Signed limit, no conversion | 4,102–7,918 bytes | 6,598–10,414 bytes |
| Signed limit and conversion | 8,680–12,498 bytes | 11,488–15,306 bytes |

The funding proof is part of the total. The CLSAG signature and serial
possession proof cover the same statement, including the fee and work
stamp. The old debit serial and key image cannot be reused. The new
output has a fresh one-time key and debit key. Its owner decrypts and
checks the amount from that output. Future spends carry no recursive
chain of earlier proofs.

The [normal block builder](../block/packing.rs) admits each renewal
independently. The miner receives the scheduled subsidy plus the exact
signed fees. Native and merged mining both use the same RandomX ticket
rules. There is no separate renewal job or pre-mining commitment.

## A renewal of 100 atoms

Alice owns a 100-atom receipt. She pays a fee of two atoms and renews
to Bob. Suppose the largest candidate in the ring has a public limit
of 200 atoms, there is no reduction and at least 200 atoms of headroom
remain. Alice presses Send once.

| Participant | What changes |
|---|---|
| Alice | Spends one 100-atom receipt |
| Bob | Decrypts a fresh 98-atom receipt |
| Miner | Collects two atoms in fees |
| Owners of the 15 decoys | Keep their outputs |
| Validator | Checks that the gross debit is between 3 and 200 atoms and moves its commitment |

The exact debit is 100. The master never books 200 as an actual debit.
A full replay sees the ring, the fee, the new output commitment and a
public upper bound. An observer who knows all candidate values may
learn more. In a ring of equal public rewards the debit is already known.

### When the ring’s limit is too high

Now suppose the current period can take only 150 more atoms after
allowing for future mining. The wallet signs that public ceiling in
the first eight bytes of the renewal nonce. Zero means the ring limit
suffices. The other 24 bytes are random. Ordinary payment nonces keep
their original meaning.

The [serial verifier](fail_stop/funding/compact.rs) checks the new
credit minus one from zero through `150 − 2 − 1 = 147`. That permits
a new credit of 1 through 148 atoms. The selected receipt must pay
exactly that credit plus the fee. The same rule applies after a
reduction, using the converted amount. The number of digits depends
only on the public ceiling and fee.

The wallet also uses the fresh output mask to prove two values are
nonnegative on Curve41417.

```text
gross − fee − 1
150 − gross
```

The [limit proof](limit.rs) uses one aggregated Bulletproofs+ range
proof. A public shift binds each side to the signed transaction ID, the
upper bound and its position. The 8-byte limit and 1,041 proof bytes
travel with the submission. A relay preserves them in both stem and
fluff. The miner stores the proof in the signed master. Each
validator checks that the master and payment name the same ceiling.
Removing the attachment invalidates the submission. Changing the
ceiling requires a fresh signed payment.

For example, a 300-atom limit and two-atom fee without a reduction
give a 7,552-byte signed payment and an 8,601-byte submission.
With no room beyond the fee and one atom, the only legal output
is one atom. The verifier still checks both binding coordinates.

A limit of 150 covers Alice’s 100. A limit of 100 also works. A limit
of 99 fails. For a single funded renewal at a fixed quote, choosing
a different valid ceiling cannot turn a failed room check into a pass.
The [local Lean study](../../README.md#zero-knowledge-master-pools)
checks this in `best_solo_quote`, including the wallet's digit encoding.

The public estimate may still be conservative. A miner has no private
mask with which to make a tighter proof. Two independent renewals can
each fit alone and exceed the remaining room together. A stale
submission may need to be rebuilt.

### How several renewals share a limit

The [validator](../pool/splits.rs) looks up each ring position in
the parent. A payment with two positive outputs and a total limit of
200 gives either output a limit of 199. Together they can use at most
200. A position appearing in several rings counts once. After a
reduction, the node rounds each bound down in the new units.

The node combines these constraints with any sender proofs. The
result bounds the possible total. It can still overestimate the
actual debit. The [ledger](../ledger/LIVE_SUPPLY.md) also checks
maturity, issuance, retention room and the common opening balance.
See [conservation and assumptions](../ledger/CONSERVATION.md) for what
the arithmetic can establish under cryptographic failure.
