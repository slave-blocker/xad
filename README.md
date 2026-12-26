# XAD — yacc (yet another crypto currency)

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

**Eight proof-of-work strands. One wallet. A local network you can run in a single process.**

XAD is an experimental cryptocurrency written in Rust. Each strand keeps its
own history. Mining tickets link the eight histories, and the wallet can
exchange funds between them. The console runs all peers locally and opens
no network sockets.

[Build and run](#build-and-run) · [First session](#first-session) · [Protocol](#protocol) · [ZeroSync](#zerosync-across-eight-strands) · [Payment proofs](#payment-proofs) · [Benchmarks](#optional-proof-benchmarks) · [Security disclaimer](#security-disclaimer) · [Monero donations](#monero-donations)

## ⛏️ Mining across eight strands

- 🎟️ **Mining tickets** reference all eight tips and commit to proposed renewal groups. The RandomX result selects the strand to extend.
- 🎩📋 **Master blocks** handle the paperwork. Each signed master lists its slave blocks in order, recording each block’s hash, payment count and key images.
- 📦🥵 **Slave blocks** do the heavy lifting. They carry the transactions, and the last one delivers the miner’s paycheck (the coinbase).
- 🕸️ **Side confirmations** let a block on one strand depend on a block on another.
- ⏱️ **Independent clocks** target one master every two minutes per strand.
- 🪙 **Optional Monero merge mining** lets one RandomX calculation count toward two independent targets. XAD has its own currency and cannot send or receive XMR.

## 🥷 Payments and privacy

- 💍 **Rings of 16** put each real input alongside 15 decoys. [How well the ring hides the real input](#ring-privacy) depends on transaction activity, overlap between rings and the amounts visible on the ledger.
- 📨 **Send once and disconnect.** The wallet signs locally. After relay, a miner can include the payment without another message from the sender.
- 🌱 **Dandelion++ relay** simulates a private forwarding phase followed by public diffusion.
- 🔁 **Cross-strand atomic swaps** let two wallets exchange funds with separate refund deadlines on each strand.

## 🔍 Supply, storage and expiry

- 🧮 **Public accounting** tracks issuance, fees, live balances and expired value using integer arithmetic.
- 🔎 **[Payment proofs](#payment-proofs)** travel with each payment. Nodes check them before accepting a block.
- ✂️ **Rolling history** discards the oldest 16 months when a strand reaches 32 months of retained history.
- ♻️ **Wallet renewal** moves funds into newer outputs before the old ones expire.
- 💾 **Local pruning** lets each node choose how many recent payment bodies to keep.

> **Development use only.** The protocol and wallet are experimental and
> unaudited. Use disposable data. Version 10 requires a fresh local chain
> and newly signed payments. Earlier snapshots and pruned validation pins
> are incompatible. Earlier balances are not converted.
> Only complete batches can cross the
> horizon. They reveal the total and the set of old outputs spent.
> The lid sender must keep the last share private until a ticket wins.
> Reward totals can already be public. A winning miner can learn the
> total and still withhold the block.

## Build and run

These steps target **64-bit Ubuntu 24.04 or Linux Mint 22 on x86-64**.
Install Git, a system linker and the RandomX development library first.

```sh
sudo apt update
sudo apt install git build-essential librandomx-dev
```

Install [Rust with rustup](https://rustup.rs/) if needed. Open a new
terminal and check that `rustc` is **1.88 or newer** and Cargo is available.

```sh
rustc --version
cargo --version
# From the local checkout
CARGO_BUILD_JOBS=2 cargo build --release --locked --offline
./target/release/xad status
./target/release/xad shell
```

The offline build uses locally cached dependencies from [Cargo.lock](Cargo.lock).
Standalone XAD needs no Monero daemon. If the linker reports
`cannot find -lrandomx`, check that `librandomx-dev` is installed.

## First session

At the `xad>` prompt, create a second node, connect it to node 0 with a
simulated 25 ms round trip, and inspect strand 4.

```text
node new 1
connect 1 25
sample 1 4
tick 5000
template 4
node use 1
status
```

Look for these lines among the output.

```text
0 observations, 0 basis points
Round 1   qualifying peers 0   payments under review 0
XAD dev   node 1   peers [0]   mining off
```

The two nodes are connected. Both public mempools are empty, so there are
no payments to compare. `tick 5000` advances the simulation by five seconds.
All eight heights stay at zero until a node accepts a valid block.
The local relay clock advances monotonically. Five-second template rounds
continue past round 16,777,216 without resetting the age of public payments
or clearing deferred decisions. The node tracks peer observations with a
64-bit counter outside consensus.

Next, compare the reward on strand 2 before and after the first history cut.
You can inspect the schedule without mining 691,200 blocks.

```text
scale 2 691200
scale 2 after-cut
supply 2
storage 2
quit
```

The first two commands show block 691,200 paying **26.4000 XAD** and
block 1 paying **0.6000 XAD** immediately after the first cut.
`scale` previews a retained number or its next occurrence.
`after-cut` previews the first master after the next scheduled cut.
The last two reports describe the actual, still empty strand. Run
`./target/release/xad help` for the full command list.

## ZeroSync across eight strands

**[Paid checkpoints](zerosync/PAID.md)** are available on a separate local
network. RandomX mining continues with or without a checkpoint. A verified
ZeroSync proof earns its beneficiary one atom per newly covered master
across the eight strands. Covering the entire first 691,200 masters of
each strand in one proof would pay 552.96 XAD. Miners keep the full
scheduled subsidy and fees. Run `./zerosync/run.sh paid-demo` to see both
payments and the relay credit used to break public mempool ranking ties.
The following overview describes the default network.

**One checkpoint covers all eight tips at once.** A node that has already
validated its masters can show a peer which eight positions it saw and
how much SHA-256d checkpoint work led there. One strand can advance while
the other seven stay put.

1. **Mine and validate.** A RandomX ticket references all eight tips. Its
   result selects one strand. The node checks the signed master, its slave
   blocks, payments and dependencies before accepting the new tip.
2. **Capture and prove.** The prover copies each strand's height, tip ID
   and latest period seal. It links their combined fingerprint to the
   previous checkpoint, finds a SHA-256d nonce and produces a recursive
   receipt. The receipt includes the accumulated checkpoint work.
3. **Choose a peer and check its data.** `zerosync sync` tries the peer
   offering the preferred verified receipt. Normal XAD sync still decides
   which blocks to accept. The receiver checks the final view against
   its own history before keeping and forwarding the receipt.

### What changes when history expires?

At month 32 a strand keeps months 17 through 32. Its displayed **retained
RandomX work** can fall. A running node can extend its verified checkpoint
across the cut, carrying **all earlier SHA-256d checkpoint work** forward.
The two scores have different jobs. Only RandomX counts toward native
fork choice.

Version 1 used a fixed target and compared positions. Version 2 compares
cumulative work, adjusts difficulty every 16 checkpoints and tracks each
strand's period seal through height rollover. A higher score can belong
to an older compatible view. It says nothing about how many payments
were checked or how much native work has expired.

**A new node still needs an independently known boundary after a cut.**
The proof checks the checkpoint chain. It cannot reconstruct discarded
masters or verify their RandomX tickets. Use `save NAME` for a restorable
snapshot, including its separate validation pins.

### How fast is a checkpoint?

On this PC, with 15 development masters across all eight strands, capture
took **30 µs** and importing the recursive receipt took **32 ms**.
Searching for its nonce and proving it took **about 205 seconds**.
The packet was **280,162 bytes**, including a 788-byte public journal.
The proof covers the view captured at the start. Later blocks wait for
the next checkpoint. Proving starts only on request.

```sh
./zerosync/run.sh demo       # Verify the two saved receipts and sync two nodes
./zerosync/run.sh timings    # Compare view capture, snapshot, restore and import
```

See the [ZeroSync guide](zerosync/README.md) for setup, exact timings,
cutoff tests and independent header checks with `sha256sum`.

## Protocol

### How one strand confirms another

Suppose block B83 references A100, and C95 then references B83. A history
that replaces A100 must also replace B83, C95 and their descendants.
The node compares the work on the competing branches after their common
parents. It counts each master once, including additions that trigger a
cut, and keeps the current tips on a tie. The work shown by `status` covers
retained masters and can decrease when older history expires.

See [mining tickets](src/ticket.rs), [fork choice](src/node/choice.rs)
and [Monero merge mining](src/ticket/monero.rs).

### Rewards and payments

Each strand starts at height 0 with zero issuance. The final slave block
of each master contains the coinbase. The miner receives the subsidy and
validated fees. **One XAD equals 10,000 atoms**. Payments, renewals, swaps,
fees and rewards all use four decimal places. The console reads bare integers
as atoms. For example, `5` and `0.0005XAD` are equivalent. A fifth decimal
place is rejected, even when it is zero.

Each non-genesis master must create **at least 16 outputs**. Count every
payment output, including change and each of the 64 outputs in a complete
renewal batch. For `P` such outputs, the single public coinbase has exactly
`max(1, 16 − P)` outputs. No miner self-payments are required.

| Payment outputs | Coinbase outputs | Total outputs |
| ---: | ---: | ---: |
| 0 | 16 | 16 |
| 5 | 11 | 16 |
| 15 | 1 | 16 |
| 16 | 1 | 17 |
| 64 | 1 | 65 |

Divide the subsidy plus validated fees by the coinbase output count using
integer atoms. Give one extra atom to each of the first slots until the
remainder is exhausted. For example, 6,000 atoms split eleven ways give
five outputs of 546 atoms and six of 545. Every node checks each slot.

**691,200 is followed by 1.** Only genesis has number 0. The first
691,200 masters pay 26.4000 XAD each. Every later master pays 0.6000 XAD
before fees. With no payments, the miner receives 16 × 1.6500 XAD during
the initial schedule or 16 × 0.0375 XAD thereafter. The public block
number alone cannot identify an archived block.

A strand can continue through a
[period change](src/transaction/RENEWALS.md#rollover-and-availability)
with an empty mempool. The miner needs only a payout address. Expiring
funds still need a confirmed renewal before their deadline.

### When payments and miner rewards become spendable

Current-period payments need **10 confirmations** and miner rewards need
**60 confirmations**. The funding master counts as one. Later masters
on any strand that depend on it directly or indirectly supply the rest.
Each counts once regardless of difficulty or how many paths link it
to the funding master. The spending ticket must commit to these confirmations.
The spending master itself contributes zero.

For outputs in the first master of a period after rollover, the earliest
spend depends on which confirmations the spending ticket includes.

| Output | Local confirmations alone | Earliest spend with side confirmations |
|---|---|---|
| Renewal receipt | Master 11 | Master 2 with 9 side confirmations |
| Miner reward | Master 61 | Master 2 with 59 side confirmations |

All 16 members of a ring must qualify. Only the initial 60 masters after
genesis are reward-only, so the first spend there still waits until
master 61. Older inputs submitted for batch renewal retain their local
minimums of 10 masters for payments and 60 for rewards.

Use `sides STRAND HEIGHT` to see the total including local confirmations,
both targets and the minimum local ages for a ticket built on the
current tips. The wallet preview can change after a fork. A miner using
an earlier ticket can include only payments that qualify under that ticket.

**Consensus change.** Upgrade nodes together. The final signed summary
reuses the coinbase payment count byte for reward age. No block bytes
are added. Older nodes reject blocks that use the new reward field.
Blocks that used difficulty to release payments with fewer than ten
confirmations are invalid under the new rule.

See [confirmations and maturity](src/node/MATURITY.md),
[protocol constants](src/protocol.rs) and [block assembly](src/block.rs).

### Paying an offline recipient

Bob can give Alice the hex printed by `address bob` and disconnect.
Alice can use `pay alice ADDRESS_HEX 2 1.0000XAD` or the
`pay-offline` alias. Both commands also accept an open wallet name.
The sender needs a local ledger to construct the payment. The commands
submit to the selected node, and confirmation still requires mining.
Bob can scan later without taking part in signing or relay.

### Sender work and fees

Each sender chooses a public fee bid. The consensus minimum and wallet default are
**one atom (0.0001 XAD)**. For example, `pay alice bob 2 1.0000XAD 5`
pays Bob one XAD and bids five atoms. The last argument can also be
`0.0005XAD`. The same optional final fee applies to `pay-offline`,
`pay-funded`, `fund`, `claim` and `refund`. For [renewals](#renewing-a-balance),
use the explicit suffix `fee FEE`.

**Normal capacity requires no payment proof of work.** Each strand uses
the greater of 300,000 bytes and its median full block size over the last
100 masters as the baseline. Each additional 10% of capacity requires
another level of sender work. Level 10 reaches twice the baseline, subject
to a 32 MiB cap. The single-batch exception is described below.

`work NAME` shows the wallet setting. `work NAME LEVEL` sets it for new
payments, including offline payments and renewals. Level 0 is the default
on open and skips the nonce search. At levels 1 through 10, the sender
finds a SHAKE256 digest with at least `12 + LEVEL` leading zero bits
before signing with CLSAG. Expected trials range from 8,192 to 4,194,304.
For example, `work alice 2` qualifies new payments for up to 120% of the
baseline at 16,384 expected trials. Miners cannot raise a signed level.
RandomX master tickets are independent. See [sender work](src/transaction/WORK.md)
for the consensus rules and limitations.

### Local relay policy

Use `relay 2 15000` to estimate the minimum total bid for a 15,000-byte
payment on strand 2 at level 0. Use `relay 2 410000 2` for a 410,000-byte
batch at level 2. Supply the entire serialized size and the lowest member
level for a batch. All 64 members must still pay at least one atom each.
The command only reports an estimate. It does not sign, submit, raise a bid
or change wallet settings.

The node checks the existing miner fee against a minimum of one atom
per started 16 KiB. Relay adds no separate charge. Each strand's public
pool allows twice the block baseline without work, clamped to 2–28 MiB.
Every additional work level opens another 10% of this allowance, up to
twice the allowance. Under pressure a better fee per byte can displace
cheaper payments. A higher bid cannot replace a conflicting spend.
Private stems have a separate 8 MiB limit and stay out of public estimates.

This [relay policy](src/node/RELAY.md) is local. Other nodes may quote
different bids, and admission does not guarantee inclusion in a block.
The consensus rules and signed payment format are unchanged.

### Payment selection and storage

The local miner prefers the **highest fee per serialized transaction byte**
among eligible public payments that fit. Extra work beyond the threshold
gives no ranking advantage. A higher fee cannot bypass the work requirement.
For a renewal batch, the rate uses all 64 fees and the full encoded group size.

Every five seconds, direct peers compare signed lists of public payments.
Equal fee rates use peer agreement, then public age and transaction ID
as tie breakers. A payment reported by at least four of five selected
peers can qualify for omission review. The review covers up to a quarter
of the payment budget and applies only to selected payments. It cannot
displace a higher fee rate. Selection is local policy and gives no
guarantee of inclusion.

The node packs payments into slave blocks of up to 64 KiB including the
header. A larger payment must fit alone in its slave. A master containing
only one renewal batch and its coinbase has at least 2 MiB of space so a
cutoff conversion can include the required extra range proofs. Mixed blocks
retain the standard dynamic weight limit.
Each node chooses how many recent slave bodies to store.

| Console command | Effect |
| --- | --- |
| `window all 720` | Keep about one day of payment bodies per strand at the target rate. Older bodies are pruned immediately. |
| `storage 2` | Inspect retained masters and local or pruned bodies on strand 2. |
| `window 2 full` | Keep future bodies on strand 2. Previously pruned bodies stay absent. |
| `audit 2` | Recheck the retained history. Missing bodies must be available from a connected peer. |

Local pruning leaves consensus expiry unchanged. See [packing](src/block/packing.rs)
and [ledger storage](src/ledger/storage.rs).

A local snapshot retains the records needed to check later spends.
Rechecking the original signatures and proofs requires the full bodies.

### When outputs expire

Each strand counts a month as 21,600 master blocks. At the first cut it
drops the oldest 345,600 heights. Each later cut removes another 345,600.
After the cut, unspent outputs from the discarded history are gone.

| Elapsed months from launch | Cut block number | First surviving number |
| ---: | ---: | ---: |
| 32 | 691,200 | 345,601 |
| 48 | 345,600 | 1 |
| 64 | 691,200 | 345,601 |

The last two rows alternate indefinitely. The native ledger stores no count
of elapsed months or cuts. See [bounded positions and accounting](src/ledger/LIVE_SUPPLY.md)
for the phase encoding, period identities and rollover tests.

The [public pools](src/ledger/pools.rs) reserve room for the next period's
subsidies. If too little value expires at a cutoff, all surviving outputs
share a proportional reduction, including renewed outputs. The strand ceiling
is 184,467,440,737 atoms, rounded down from the earlier XAD limit.

### Checking live supply after a cut

Run `supply 2 live` to reconstruct the backing on strand 2 from the retained
masters. The calculation works after local slave pruning. It adds the
subsidies in that window and gross renewals from discarded history, then
subtracts the reduction at the cut. A renewal between two retained periods
only moves backing from one pool to the other. The command checks both
pools and reports the minimum prior backing required by the imports.

At each cut the node checks both periods before discarding the older one.
The [accounting proof and tests](src/ledger/LIVE_SUPPLY.md) explain why the
calculation needs no lifetime totals. A new node still needs an independently
validated parent to authenticate the origin of imported funds. Use
`supply 2` for retained subsidies, live balances and losses at the latest
cut. Use `audit 2` to recheck retained transaction proofs.

At the first cut the oldest surviving master is 345,601. Its parent
is the sealed ID of master 345,600. A node that validated that seal can
compare it with the ID shown by `audit 2` or `supply 2 live`. A fresh
node that receives the ID and the retained history from the same peer
can check their consistency. It cannot independently verify the old
opening balance from that evidence alone.

### Renewing a balance

Use `coins alice 2` to see the deadlines. To survive the first cut, a renewal
must confirm between heights 345,601 and 691,200 inclusive. Allow time for
inclusion and reorganizations. An unconfirmed submission cannot extend expiry.

**Renewals are batch-only.** Each signed 1 → 1 renewal sends the entire
converted value of one old output, less the selected fee, to one
address on the same strand. Omit the destination to renew to yourself.
There is no amount argument or change output. A complete batch moves 64
old outputs into 64 new ones and publishes the combined value before fees.

| Console command | What happens |
| --- | --- |
| `coins alice 2` | Find a potential batch input and its height and index. |
| `address bob` | Print Bob's public address as hex. Bob can then go offline. |
| `renew-share alice 2 HEIGHT INDEX` | Renew the selected output to Alice. |
| `renew-share alice 2 HEIGHT INDEX bob` | Send the net value to the open wallet named Bob (`bob`). |
| `renew-share alice 2 HEIGHT INDEX ADDRESS_HEX` | Send the net value to the supplied public address. |
| `renew-share alice 2 HEIGHT INDEX fee 5` | Renew to Alice with a five-atom bid. |
| `renew-share alice 2 HEIGHT INDEX bob fee 5` | Send to Bob with a five-atom bid. |
| `renew-add HEX` | Verify one submission and display the directory ID and count. |
| `renew-prefix 2 DIRECTORY` | After 63 submissions, give this digest to the last sender. |
| `renew-lid carol 2 HEIGHT INDEX PREFIX [TO] [fee FEE]` | Sign the lid for the current parent. Keep the member ID and send the lid hex. |
| `renew-close HEX` | Check the lid and close the batch before preparing work. |
| `merge prepare SEED_HEX`, `merge load DIFF_HEX BLOCK HASHING`, `merge try NAME NONCE` | Include closed groups in the ticket. A win for a local group pauses assembly. |
| `renew-request 2 DIRECTORY` | Give the winning ticket to the last sender. |
| `renew-release carol MEMBER REQUEST` | Verify work locally and send back the masked reply. |
| `renew-reply 2 DIRECTORY HEX` | Check the last share against the signed lid. |
| `renew-submit 2 DIRECTORY` | Verify and relay the opened batch. |
| `merge finish NAME` | Assemble the held win with eligible public payments. |
| `renew-drop 2 DIRECTORY` | Discard a group locally. |

The first 63 senders can disconnect after submitting. Pick one
destination per payment. The last sender must use `renew-lid` and
keep the wallet open until it answers the winning ticket. Never send
an ordinary share for that same source. The console keeps up to 32
groups in memory. In this example the collector and miner share a node.
Allow a private relay stem to become public before `merge finish`.
A miner can finish without a stalled group.

**If the next block misses the batch**, the lid and its reply expire.
The collector keeps the same 63 eligible submissions in order. Only
the last sender needs to sign again with the same prefix and the new
parent. Close the group again with `renew-close` and prepare fresh work.
Use `renew-forget carol MEMBER` to discard an old pending lid.

For a prefix submission, give the collector only the signed hex. Check the
destination and fee before signing. An output worth 1.0000 XAD after
conversion delivers 0.9999 XAD at the default fee or 0.9995 XAD with
a five-atom bid. Individual fees are public. Distinctive bids can link
submissions. The usual maturity and ring rules apply after confirmation.

Collection is in memory. Rewards, first outputs of two-output payments and
other unlocked receipts use separate groups. Each group needs four complete
rings of 16. An old balance marked as a candidate can still fail to renew
if a required output has already been spent or a submission is missing.
A one-atom balance cannot cover the fee and leave a positive receipt.

**Who learns what, and when?** The lid signs the ordered prefix, the
latest strand parent and the next required difficulty. Its sender
releases the last masked share only after verifying a winning ticket
that commits to that batch. The recipient can stay offline.

This depends on an independent lid sender who keeps the share private.
A collector that obtains all 64 ordinary shares separately or controls
the last sender can compute the total early. Public rewards can also
give it away. Once disclosed, a total stays known even if a block is
withheld or replaced.

The block publishes the gross total, fees and spent set. It omits
individual shares. Knowing 63 gross amounts and the total reveals
the last amount. See the [renewal notes](src/transaction/RENEWALS.md)
for the protocol, compatibility and privacy limits.

### Wallets and swaps

The console reads `XAD_WALLET_PASSWORD` from its process environment.
Use a disposable password for local experiments. Keep it out of shell
history and source files. Wallet files and snapshots live under
`.xad-expiry/` in the build checkout. Keep that directory private.

The wallet saves encrypted data to an exclusive `.pending` file before
replacing `.current`, with one `.previous` backup. An interrupted update
can leave a staging file that blocks another save. Preserve these files
for recovery. An older wallet can lack recent swap state. Legacy numbered
files are left in place. Key-only vaults remain readable. A vault containing
v7 swap sessions or a saved pre-v10 funding transaction needs the earlier
software to open it. A vault holds up to 4,096 swap sessions subject
to its 16 MiB size limit. Reaching the session limit blocks new offers
and acceptances. The wallet keeps existing sessions for recovery.

Two funded wallets can use `offer`, `accept`, `fund` and `claim` to exchange
funds across strands. A funding retry with no fee argument uses the original
signed bid. A conflicting fee is rejected. Each leg needs at least two atoms.
The claim or refund fee must leave a positive receipt.
Each leg has its own refund height. Claims and refunds
must confirm within the same 16-month period as the lock. The wallet checks
both calendars and reserves a 20-block margin before each rollover. An
unsettled lock becomes unusable at rollover. Monitor both strands through
settlement. The console has no background watcher, and
delays or reorganizations can interfere with recovery. The shared swap
condition links the legs publicly.

See [wallet storage](src/wallet/vault.rs) and [swap conditions](src/wallet/swap.rs).

## Security disclaimer

XAD is experimental and unaudited. It uses [Curve41417](src/crypto/curve.rs),
an Edwards curve over the prime field of order 2⁴¹⁴ − 17. The 414-bit field
size describes the arithmetic. It does not establish a security level for XAD.

### Ring privacy

Every input has one real source and 15 decoys on the same strand.
The [ring rules](src/protocol.rs) enforce one 16-month period across the
entire transaction, including all decoys. Payments spend current outputs.
Renewals spend older outputs. Every new output belongs to the current period.
A swap claim or refund uses the period of the named lock.

The [wallet](src/select.rs) starts decoy selection afresh within each period.
Once the first reward in month 16 has 60 local confirmations, each ring
must draw from 16 distinct months. An older ring keeps this rule during
the next period.

Rings alone do not guarantee anonymity. Public rewards, fees, narrow value
bounds and other spending can identify a source. Each full renewal batch
spends all 16 candidates in each of four rings. The assignment of inputs
to owners can remain uncertain even when the spent set is known. Knowing
all but one amount reveals the last one by subtraction.

### Payment proofs

Version 10 admits **1 → 1, 1 → 2, 2 → 1 and 2 → 2** for current payments,
including change. A completed batch occupies a single group in the block
and contains 64 independently verified 1 → 1 renewals.

[Validation](src/transaction.rs) checks CLSAG authorizations, key images,
Curve41417 commitments, Bulletproofs+ ranges and the embedded amount proof.
For current payments from unlocked sources, the [compact proof](src/transaction/fail_stop/funding/compact.rs)
links the selected ledger credits to one-use serials and checks the sum
against the new credits and public fee. The ledger derives bounds from all
ring candidates. Where a single output cannot inherit a safe interval, the
proof includes a range check for the new credits. Each batch member carries
its own proof. The batch binds the combined amount to the debit from the
old pool. Claims and refunds consume a named lock.

The [public pools](src/ledger/pools.rs) check integer debits, carry, expiry
and issuance separately. These checks do not prove that every confidential
receipt remains backed if all cryptographic assumptions fail. The pairing
parameters, combined privacy guarantees and failure detection are unaudited.

#### Additional local checks

`pay` always includes the embedded proof. The older [detached proof](src/transaction/fail_stop/FUNDING.md)
is available as an extra check on supported payments. In this example both
wallets are open and Alice has mature current funds on strand 0.

```text
funding relay
funding
pay-funded Alice Bob 0 600 1
funded Bob 0
```

A private offline invoice from `invoice Bob` can replace the wallet name.
`funding miner` advertises verification. `funding off` disables the detached
proof cache and relay. Neither setting changes block validation. Peers that
carry the extra proof can see the opt-in. After confirmation, `funded` lists
receipts whose extra proof was checked locally.

### Optional proof benchmarks

Version 8 benchmarks predate the current sender work rules. Treat them
as historical measurements.

**Historical version 6 results.** The following numbers also predate
four-place amounts and mandatory embedded proofs.

The creator’s machine runs an **Intel Xeon E3-1270 v3 @ 3.50 GHz**
(4 cores, 8 hardware threads). The [benchmark](src/transaction/fail_stop/funding/benchmark.rs)
used one thread on x86-64 Linux, Rust 1.88.0 and a release build of
XAD version 6 at `256ce04`. Each time is the median of five runs after
one warm-up per case. Sizes are serialized bytes. Payment sizes show
the observed range when the randomly selected decoys changed it.

| Input source | Inputs → outputs | Create proof | Verify proof | Proof bytes | Payment bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Bootstrap rewards | 1 → 1 | 0.298 s | 0.344 s | 8,512 | 3,456 |
| Bootstrap rewards | 1 → 2 | 0.996 s | 1.064 s | 21,472 | 3,885 |
| Bootstrap rewards | 2 → 2 | 2.940 s | 3.357 s | 55,840 | 5,902 |
| Private receipts | 1 → 1 | 1.447 s | 1.626 s | 27,856 | 3,458–3,459 |
| Private receipts | 1 → 2 | 3.702 s | 4.083 s | 66,736 | 3,886–3,891 |
| Private receipts | 2 → 2 | 5.118 s | 5.762 s | 94,528 | 5,908–5,911 |

**Why the difference?** In a ring made entirely of public rewards,
the verifier already knows the possible amounts. A ring containing a
private receipt needs an independent range proof. For two inputs this
adds 38,688 bytes to the detached proof. The payment itself still
carries only the standard version 6 fields.

Creation includes encoding the proof and hashing it for the signed
payment. Verification includes reading the proof bytes and checking
all its equations. The benchmark separately builds, signs, decodes and
validates each payment. These timings exclude that work, ledger setup,
mining and network latency.

The test retains every slave body. It measures individual candidate
payments at heights 61 and 71 on strand 0, before any history cut.
In that test single-output transfers paid zero fees and two-output
payments paid one atom.
The historical version 6 test used the 16 mature rewards for 16 separate
payments at height 61. It measured the two-input case separately. It
confirmed the payments without attachments and used their mature outputs
for the private cases. Later expiry conversions
can require larger proofs.

### Reporting a verified failure

The [safety verifier](src/safety.rs) accepts two kinds of evidence.

- A wallet can prove that a confirmed input used its ordinary output's
  key image even though the output was excluded from the possible sources.
  The verifier looks up the earlier output and confirmed input in its own
  retained history, including after local pruning. A valid spend using
  copied credentials can look identical to an authorized spend. This
  evidence cannot establish intent or identify a thief.
- A Schnorr proof of knowledge for the fixed amount generator H signals
  loss of trust in that generator. The verifier takes the public point
  from the protocol. This does not establish that inflation occurred.
  Knowledge kept private produces no alert.

Run `prove-exclusion NAME STRAND` to search locally for the first provable
contradiction. **Sharing the resulting proof links the output to its key
image.** The wallet never broadcasts this information automatically.
Use `report-proof HEX` to submit evidence. Each connected simulated peer
checks the proof against its own state before halting and forwarding it.
Peers missing the relevant history may be unable to confirm it.

A halted node stops accepting payments, relaying transactions, assembling
blocks and changing chain tips on all eight strands. Inspection and audits
remain available. `status` displays the evidence. Snapshots saved after
the halt retain it and verify it again on restore. An ordinary rejected
transaction or a wallet warning cannot trigger a halt.

### If amount commitments lose all binding

The [public pools](src/ledger/pools.rs) could still balance while confidential
claims exceed the value available to pay them. This is **hidden inflation**.

The node checks the [funding trail](src/ledger/trail/mod.rs) across retained
masters. It rejects payments when the rings cannot supply distinct inputs
or the possible sources cannot cover the public withdrawals. For example,
if a single input can supply only 20 or 30 atoms, a previous-period debit
of exactly 25 atoms is impossible. The [polynomial checks](src/ledger/trail/support.rs)
find gaps like this using existing transaction fields.

The [matching check](src/ledger/trail/network.rs) also accounts for the
minimum contribution an input must make toward fees and migration. If two
payments each require the same single eligible output, the node rejects
the pair even when the total across all candidates could cover both.
This check adds no bytes to payments and requires no new disclosures.

The [wallet scanner](src/wallet/scan.rs) also checks its own receipts.
Suppose two buyers each see 19.8 XAD and the only possible source holds
26.4 XAD. Each buyer can account for their own receipt by assuming the
other buyer got 6.6 XAD. Together the receipts exceed the backing by
13.2 XAD, but neither buyer sees both amounts.

For one payment with a known net budget of B atoms and k independent
recipients, each recipient can rule out a personal total above B. If
zero-valued outputs are allowed and the only information is this budget
and each person's own receipts, each could see B and assign zero to the
rest. Thus the largest excess consistent with these separate observations
is (k − 1) × B. The [integer tests](src/ledger/trail/tests.rs) demonstrate
the two-recipient case with 100 atoms. This bound concerns one split
payment. It does not bound repeated sales or show that a cryptographic
proof for those claims can be constructed.

> **Detection is not guaranteed.** A clean scan cannot rule out hidden
> inflation. A discrepancy can remain undetected indefinitely if the
> private receipts never lead to a visible contradiction. A warning alone
> cannot establish the cause or identify who was responsible.

The [console](src/app/mod.rs) runs the wallet checks automatically for open
wallets. Private receipts and wallet warnings stay local. The node enforces
the public checks even when no wallet is open. Wallet scans and the
optional `bodies` calculation use retained payment groups, fees and
possible sources after local pruning. They still respect consensus
expiry. A full cryptographic audit requires the original slave bodies.

| Console command | What it checks |
| --- | --- |
| `trail 2` | Replays funding across retained payments on strand 2 and reports how often the calculation had to widen the range of possible totals. |
| `spend-pool 2` | Shows how much backing could be spent in each period after allowing for funds that have yet to mature. |
| `scan-for-scammers alice 2` | Reviews confirmed spending and payment backing for the open wallet `alice` on strand 2. |
| `sale-bound 0 2 0.6XAD` | Bounds gross sales of at least 0.6 XAD to two independent buyers on strand 0, assuming one buyer per sale and a scan at every height. The total includes legitimate payments. |

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
