# Local relay fees and sender work

Run `relay STRAND BYTES [LEVEL]` in the development console. The result
uses the selected node's current public queue. Supply the entire encoded
transaction length, including the packed proofs and authorizations.
The default level is zero.
An estimate does not reserve space, contact peers or change a signed bid.

| Example on an empty strand | Relay minimum | Minimum signed total |
|---|---:|---:|
| `relay 2 15000` | 1 atom | 1 atom for an ordinary payment or 2 for a public renewal |
| `relay 2 16039` | 1 atom | 1 atom for a plain 1 → 2 payment |
| `relay 2 16385` | 2 atoms | 2 atoms for a payment |
| `relay 2 20103` | 2 atoms | 2 atoms for a [plain 2 → 2 payment](../../BENCHMARKS.md#wallet-to-block) |
| `relay 2 712248 2` | 44 atoms | 128 atoms for a [64-member renewal batch](../transaction/RENEWALS.md#closing-a-batch) without a scale reduction |

One atom is 0.0001 XAD. The relay floor is one atom for every started
16 KiB. A completed renewal batch competes as one transaction using its
full encoded length, the sum of its signed bids and the **lowest** member
work level. Each member still pays at least two atoms. The estimate checks
size and price only. The node checks the actual payment type, weight,
signed work, proofs and spend conflicts before admission.

Relay compares the full signed fee, including the one atom burned per
registered seat. The [block builder](templates.rs) ranks by the part
payable to the miner. A minimum-bid registration can enter an empty
block even though its miner fee is zero.

## Space on each strand

Let B be the [block baseline](../transaction/WORK.md) in bytes. Each
queue starts with twice B, clamped to its own range. The separate limits
reserve an eighth of the total capacity for Dandelion++ stems.

| Queue | Base range | Maximum encoded bytes | Maximum entries |
|---|---:|---:|---:|
| Public | 2–28 MiB | 56 MiB | 28,672 |
| Private stems | 2–4 MiB | 8 MiB | 4,096 |

For each level k from 0 through 10, maintain the following limit within
each queue, regardless of arrival order.

```text
sum(bytes for payments at levels 0 through k) ≤ floor(base × (10 + k) / 10)
```

For example, a quiet public queue can hold 139 payments of 15,000 bytes
at level 0. A 140th such payment needs to displace a resident or supply
at least level 1 work. A higher fee never expands the queue. The largest
work level doubles the base allowance. The entry cap always applies.

## Competing bids

When a public payment would exceed a limit, consider the lowest
overflowing level first. Only residents counted at that level can free
space there. Select the lowest fee per byte first, breaking ties by
transaction ID. Continue through the higher limits, checking the entry
cap at level 10. Compare rates by integer cross multiplication.

For each selected resident, the smallest winning total bid in atoms is

```text
floor(resident_fee × incoming_bytes / resident_bytes) + 1
```

Take the maximum of these bids and the size floor. Equal rates keep the
resident. For two 15,000-byte payments competing for the last slot, a
resident paying one atom requires an incoming bid of at least two atoms.
If the new payment needs multiple slots, it must beat every displaced rate.
The node rejects an impossible bid above the monetary limit.

No eviction happens until validation succeeds. A higher fee cannot
replace a conflicting spend. Eviction releases the associated key images,
serials, swap locks and output keys and removes queued announcements.
After a tip change, the node rechecks pending entries in descending rate
order against the new ledger and limits.

## Private relay and limitations

A stem must meet the public price and fit the separate private queue.
Its arrival cannot evict public transactions or change a public quote.
A full private queue refuses new stems. On a loop, observed broadcast
or embargo expiry, the node checks public admission again. A losing stem
is dropped locally without announcement. Stems stay out of public
inventories, mining templates and peer reputation comparisons.

Relay adds no separate charge. A signed fee goes to the miner when the
payment is included. Each node may see a different queue. Accepting a
block uses the existing consensus rules, independent of the local bid
estimate. Relay capacity measures encoded transactions. Object overhead,
optional detached proofs and transport traffic have separate costs.
The policy bounds queued transactions and leaves room for competing bids.
It cannot guarantee inclusion or prevent repeated invalid submissions,
verification load or sustained competition from funded senders.

Run the [admission tests](admission/tests.rs) and console tests locally.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --all-targets --all-features -- relay_
```

The pressure test uses real signed payments, a simulated ticket hash and
a byte reservation to fill the rest of the queue. It checks both successful
and failed stem promotion, conflicting and altered bids, and acceptance
of a valid block carrying a payment below the node's relay price.
