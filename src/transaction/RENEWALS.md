# Private solo renewals in XAD v19

The [capacity rule](../ledger/RENEWAL_CAPACITY.md) leaves room for
every otherwise valid, funded renewal. The sender signs one transaction.
The node derives a bound from the ring. No sender can set that bound.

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
period and minimum fee. You still need 15 eligible decoys and a miner
to include the transaction by the last eligible height.
The node never switches to a public amount as a fallback.

## What the wallet signs

The [v16 encoder](wire.rs) writes one shared payment statement, one
proof bundle and the input authorization. The final byte of the statement selects
the [ring rules](expiry.rs). Tag 0 selects a current payment and tag 11
selects a renewal. All other tags are invalid. The node checks that the
source period, number of inputs and outputs, fee and destination agree
with the tag. A claimant cannot turn a current payment into a renewal
by changing the tag.

| Renewal | Packed funding proof | Complete signed transaction |
|---|---:|---:|
| No conversion | 7,915 bytes | 10,411 bytes |
| Conversion after a reduction | 12,492 bytes | 15,300 bytes |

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
of 200 atoms and there is no conversion. Alice presses Send once.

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

### What travels with the payment?

The entire 32-byte nonce is random. The authorization binds the nonce,
fee, ring and output. Every new credit uses the same range from one atom
through strand capacity. Conversion adds a proof of the remainder.

Both relay phases carry a phase byte and the same signed transaction.
A master with renewals stores one aggregate fee total, upper bound and
debit commitment. These [pool fields](../ledger/LIVE_SUPPLY.md#what-the-master-signs)
take 78 bytes including the count and prover rewards. A pruned node
keeps the ring references needed to recalculate the bound.

### How several renewals share a limit

The [validator](../pool/splits.rs) looks up each ring position in
the parent. A payment with two positive outputs and a total limit of
200 gives either output a limit of 199. Together they can use at most
200. A position appearing in several rings counts once. After a
reduction, the node includes the protected offset once per output
and caps both outputs together at the original total.

The node combines these constraints to bound the possible total.
It can still overestimate the actual debit. The [ledger](../ledger/LIVE_SUPPLY.md) also checks
maturity, issuance, retention room and the common opening balance.
See [conservation and assumptions](../ledger/CONSERVATION.md) for what
the arithmetic can establish under cryptographic failure.
