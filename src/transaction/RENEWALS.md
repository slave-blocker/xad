# Private solo renewals in XAD v15

A renewal spends one mature receipt from the preceding period and sends
the converted value less a fee to one ordinary address on the same strand.
The owner needs the wallet keys and an up-to-date view of that strand.
Only the owner signs. The recipient and all 15 decoy owners can be offline.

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
through the cut. Unallocated old backing expires. The public counters
measure backing. They cannot reveal the sum of unspent wallet balances.

For example, two independent renewals spending 100 and 101 atoms with
fees 2 and 5 can each reserve 200. The public transfer of backing is
400, the recipient gets 194 and the miner collects 7 in fees. No output
is created for the unused 199. This conservatism can deny a later funded
renewal. See the [integer checks](../ledger/LIVE_SUPPLY.md).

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
