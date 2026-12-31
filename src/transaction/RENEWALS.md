# Private solo renewals in XAD v15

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

## What travels on the wire

The [v15 encoder](wire.rs) writes one shared payment statement, one
proof bundle and the input authorization. The last signed byte selects
the [ring rules](expiry.rs). Tag 0 selects a current payment and tag 10
selects a renewal. All other tags are invalid. The node checks that the
source period, number of inputs and outputs, fee and destination agree
with the tag. A claimant cannot turn a current payment into a renewal
by changing the tag.

| Old receipt | Packed funding proof | Complete signed transaction |
|---|---:|---:|
| No conversion | 7,918 bytes | 10,414 bytes |
| Conversion after a reduction | 12,498 bytes | 15,306 bytes |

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

## What a node can check publicly

For each of the 16 positions, take its authenticated nominal upper
limit. A public reward has a known share. A private credit can have a
limit as large as the entire payment that created it. Convert the
largest limit using the previous period’s integer ratio, rounding down.
Call that reservation `R`. The signed proof checks the selected input,
conversion if required, fee and new credit. For a valid opening,

```text
fee + 1 ≤ converted input ≤ R
new receipt = converted input − fee
```

The [master](../pool/expiry.rs) subtracts the sum of reservations from
the previous budget and adds it to the current budget. The node checks
available mature backing and leaves room for all scheduled subsidies
through the cut. Unallocated old backing expires. Public counters track
these budgets. In general they cannot tell an auditor the exact sum of
private balances.

### What happens to 100 atoms?

[Try the offline example](../../research/renewal-inference/amounts.html).
Change the wallet’s private amount, advance through twelve renewal
periods or change how many renewals confirm in a period.

Suppose Alice owns 100 atoms and signs a renewal to Bob with a fee of
two atoms. One of the 15 decoys came from an earlier 200-atom split.
That split might have produced 80 and 120. The public record gives
the node an upper limit of 200 for either output. Suppose the other
limits are no larger and there was no reduction.

| View | What changes |
|---|---|
| Alice’s wallet | Spends one 100-atom receipt |
| Bob’s wallet | Receives 98 atoms |
| Miner | Collects two atoms in fees |
| Owners of all 15 decoys | Keep their outputs |
| Node | Moves 200 units of backing between the period budgets |

The wallets account for exactly `98 + 2 = 100` atoms. The node’s upper
limit protects against choosing the wrong input value. The unused
100 units of backing give nobody an extra receipt. If only 150 units
of backing are available, this particular ring fails the check and
Alice keeps the unspent receipt until expiry. A different ring may
fit if a decoy caused the high limit. If the limit on Alice's own
output exceeds the available room, every ring containing it will
fail until conditions change. See the [integer checks](../ledger/LIVE_SUPPLY.md)
and [conditional examples](../../research/renewal-inference/NODE.md#how-often-could-a-ring-exceed-the-remaining-room).

## Privacy and verification

The public sees the ring, fee, timing, transaction shape, work and
backing. If all 16 possible inputs have the same known value, the
net amount follows from that value and the fee. Independent signing
does not guarantee anonymity. The funding and hiding assumptions are
separate from the [public backing identity](../ledger/CONSERVATION.md).

The [signed tests](renewal.rs) exercise every possible signer in a ring,
two renewals on a RandomX ticket, expiry, a conversion and restoration
from a key backup after pruning. The [wallet test](../node/maturity/tests.rs)
spends a renewed receipt in an ordinary payment. The [research notes](../../research/renewal-inference/NODE.md)
describe the synthetic histories and limits. Run the focused checks
from the repository root with the local Rust cache.

```sh
./research/renewal-inference/node.sh
```
