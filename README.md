# XAD — yacc (yet another crypto currency)

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

**Eight proof-of-work strands. One wallet. A local network you can run in a single process.**

XAD is a Monero-inspired experiment in digital cash, written in Rust.
Can a blockchain run forever if it keeps throwing away half its history?

[Run XAD](#build-and-run) · [Send XAD](#paying-an-offline-recipient) · [Sizes](#transaction-sizes) · [Fees](#sender-work-and-fees) · [Mining](#protocol) · [ZeroSync](#zerosync-across-eight-strands) · [Expiry](#when-do-my-coins-expire) · [Security](#security-disclaimer)

## ⛏️ Eight strands, one ticket

- 🧵 **Every node follows all eight chains.** Each chain, called a strand, keeps its own blocks, payment queue and expiry calendar.
- ⏱️ **Independent clocks.** The target is one master every two minutes per strand, or one every 15 seconds across the network.
- 🎟️ **Mining tickets** name the latest block on every strand. The last three bits of the winning RandomX hash pick [which strand to extend](#protocol).
- 🎩📋 **Master blocks handle the paperwork.** Each signed master lists its slave blocks, their hashes, payment counts and key images.
- 📦🥵 **Slave blocks do the heavy lifting.** They carry the payments and proofs. The last one delivers the miner's paycheck.
- 🕸️ **Confirmations travel across strands.** A block on strand 7 can help a payment on strand 2 [mature sooner](#when-can-i-spend-it).
- 🪙 **Optional Monero merge mining.** One RandomX calculation can meet both XAD and Monero targets. Each currency keeps its own rewards.

## 🥷 Payments and privacy

- 💍 **Rings of 16.** Each ordinary input puts one real source among 15 decoys. The wallet signs with CLSAG on Curve41417.
- 📨 **Pay someone in their sleep.** Bob shares his address and goes to bed. Alice can [send XAD](#paying-an-offline-recipient) without waking him up.
- 🌱 **Dandelion++ relay.** A payment can pass privately from node to node before the network broadcasts it.
- ⚡ **Want more room? Do some work.** One [sender stamp](#sender-work-and-fees) can open up extra space in both the relay queue and the block.
- 🔁 **Cross-strand atomic swaps.** Two wallets can [trade between strands](#wallets-and-swaps) with confidential amounts and a separate refund deadline on each strand.

## 🧾 ZeroSync and prover rewards

- 📸 **Eight tips, one proof.** A single [ZeroSync checkpoint](#zerosync-across-eight-strands) captures the latest master on every strand.
- 🔗 **Checkpoint work survives a cut.** Each recursive receipt carries forward the cumulative SHA-256d work. A new node checks the receipt and [replays the retained blocks](#what-happens-at-a-cut).
- 💰 **One new master, one atom.** A proof covering 100 new masters earns its prover 100 atoms when it settles. The miner keeps the full subsidy and fees.
- 🤝 **Peer reputation.** Nodes compare public payment queues. Verified checkpoint advances break ties. Payments in the private relay phase stay out of the score.

## 🔍 Supply, storage and expiry

**What comes after block 691,200?**

**Block 1.** 😁 Zero is taken. Genesis lives there.

- 🧮 **Private amounts, public accounting.** Anyone can [add up the public pools](#checking-live-supply-after-a-cut) in whole atoms, right down to the last 0.0001 XAD.
- 🔎 **Proofs travel with each payment.** Nodes check [authorization, amount ranges and balance](#payment-proofs) before accepting the block.
- ✂️ **Rolling history.** When a strand holds 32 months of blocks, it drops the oldest 16. The survivors [keep their block numbers](#one-strand-across-five-cuts).
- ⛴️ **Renew with willing owners.** Spend normally in the [16-month horizon](#when-do-my-coins-expire) when you receive the funds. In the next, [reserve a seat](#renewing-a-balance) to pay yourself or someone else before expiry.
- 💾 **Keep less on disk.** Each node chooses how many verified slave blocks to keep locally. Pruning leaves balances and deadlines unchanged.
- 🛑 **A verified failure halts all eight strands.** Each node checks the [evidence](#reporting-a-verified-failure) for itself before it stops.

> [!WARNING]
> **Experimental and unaudited.** The Rust console runs an isolated
> network in one process, with no network sockets. Use disposable data.
> Start a fresh chain for paid ferry registrations and paid checkpoints.
> Older renewal batches and local validation pins are incompatible.
> In particular, a ferry with any one-atom renewal bid now fails validation.
> Upgrade all development nodes together. Earlier validators reject
> renewal rings with repeated months.

<a name="build-and-run"></a>
## 🛠️ Build and run

Use [Rust 1.88 or newer](https://rustup.rs/) and RandomX. On 64-bit
Ubuntu 24.04 or Linux Mint 22 for x86-64, install the build dependencies.

```sh
sudo apt update
sudo apt install git build-essential librandomx-dev
```

Build from the checkout with the [locked dependencies](Cargo.lock) cached locally.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo build --release --locked --offline
./target/release/xad shell
```

The shell starts at node 0 with mining off. Type `help` for the full
command list or `quit` to leave. Standalone XAD needs no Monero daemon.

| At the `xad>` prompt | What you'll see |
|---|---|
| `status` | All eight strand tips and the node's checkpoint status |
| `scale 2 691200` | The final 26.4000 XAD subsidy on strand 2 |
| `scale 2 after-cut` | Block 1 again, this time paying 0.6000 XAD |
| `supply 2 live` | The actual public balance on strand 2 |

The `scale` commands preview the schedule. They leave the chain untouched.

<details>
<summary>🔌 Connect a second local node</summary>

```text
node new 1
connect 1 25
sample 1 4
tick 5000
template 4
node use 1
status
```

The link simulates a 25 ms round trip. `sample 1 4` compares public
payments on strand 4. `tick 5000` advances relay and template selection
by five seconds. `node use 1` switches to the other end of the link.

</details>

<a name="paying-an-offline-recipient"></a>
## 📨 Paying an offline recipient

Bob gives Alice an address and goes to sleep. Alice can send a payment
using just that address and her local ledger. Bob can scan for it later.

**1 XAD = 10,000 atoms.** The console accepts whole atoms or an XAD
amount with up to four decimal places. `5` and `0.0005XAD` mean the same thing.

Set `XAD_WALLET_PASSWORD` in the process environment before launching
the shell. Keep it out of source files and shell history. `wallet new alice`
creates an empty wallet. `wallet open alice` reopens it.

Alice needs mature funds from the current period on strand 2. She
replaces `ADDRESS_HEX` with the address Bob got from `address bob`.

```text
balance alice 2
coins alice 2
pay-offline alice ADDRESS_HEX 2 1.0000XAD 5
```

Alice submits the payment to her node. Once a miner includes it in a
valid block, Bob receives **1.0000 XAD** and the miner earns **five atoms**
in fees. With both wallets open, `pay alice bob 2 1.0000XAD 5` does the same thing.

### From wallet to block

1. **Sign.** The [wallet](src/wallet/mod.rs) selects one or two mature
   inputs from the same strand and period. It builds a ring of one real
   source and 15 decoys per input, signs with CLSAG and includes the
   [mandatory proofs](#payment-proofs). Change goes back to Alice.
2. **Relay.** The [node](src/node/admission.rs) checks the payment,
   its fee and possible conflicts. Dandelion++ can forward it privately
   before public broadcast. Only public payments enter mining templates.
3. **Mine.** The miner packs signed payments into slave blocks. The
   master lists each slave's hash, payment count and ordered key images.
   The final slave carries the coinbase that pays the miner and any prover.
4. **Verify.** Each receiving node checks the ticket, master signature,
   slave bodies, spends, proofs and public balances. Bob can see his
   payment before it matures for spending.

### Transaction sizes

| What | Limit |
|---|---|
| Ordinary payment | 1 or 2 inputs and 1 or 2 outputs, including change |
| [Embedded conservation proof](src/transaction/wire.rs) | 16,384 bytes per proof |
| [Payment slave](src/block/packing.rs) | 65,536 bytes including its 12-byte header. A larger transaction must fit alone in its slave and within the block limit. |
| Entire block | 32 MiB absolute cap, usually lower under the dynamic limit |

**A plain 2 → 2 address payment has a conservative upper bound of
20,753 bytes in v10.** The 16 KiB proof allowance covers just one part
of the signed payment. Invoices, swaps and renewal batches have their
own layouts.

<details>
<summary>📐 Where the 20,753 bytes come from</summary>

Start with 4,073 fixed bytes. Add 32 [ring references](src/transaction/references.rs),
the optional [scale reduction](src/amount.rs) and the conservation proof.
Each reference can take four bytes for the height difference and five
for the output index.

```text
4,073 + 32 × (4 + 5) + 8 + 16,384 = 20,753 bytes
```

Shorter references save space. The [compact proof](src/transaction/fail_stop/funding/compact.rs)
also varies with the amount bounds of the ring members.

</details>

<a name="sender-work-and-fees"></a>
## ⚡ Sender work and fees

**Work determines where a payment fits. The highest fee per byte wins
priority among eligible payments.** Alice signs her total fee and work
stamp together. She pays once, when the payment lands in a block.

- **Fee.** The wallet bids the consensus minimum by default. Ordinary
  payments cost one atom, as does each seat registration. Ferry settlement
  costs two atoms per passenger. An empty relay queue asks for one atom
  per started 16 KiB. A busy queue can ask for more.
- **Work.** `work alice 2` selects level 2 for new payments. Reopening
  the wallet resets the setting to 0. Existing signatures keep their level.
- **Quote.** `relay 2 16384` asks about a 16,384-byte payment on strand 2.
  An empty queue requires a one-atom bid. `relay 2 16385` brings the
  minimum to two. Quotes are free. Use the full encoded size, including proofs.

### What gets mined?

Each strand uses the median size of its last 100 blocks, with a floor
of **300,000 bytes**. At startup it uses the available history. Count
all overhead first, including the ticket, headers, coinbase and any
checkpoint attachment. Then count payments in block order.

**The last byte of each payment sets its minimum work level.** At a
300,000-byte baseline, a payment ending at byte 300,000 fits at level 0.
One byte farther needs level 1. This applies to every ordinary payment
shape, from 1 → 1 through 2 → 2.

| Level | Space available through | At the minimum baseline |
|---:|---:|---:|
| 0 | 100% | 300,000 bytes |
| 1 | 110% | 330,000 bytes |
| 2 | 120% | 360,000 bytes |
| 10 | 200% | 600,000 bytes |

Each level adds 10% of the baseline. Levels 1–10 require `12 + level`
leading zero bits in a SHAKE256 stamp. The stamp also works in the
relay queue. The queue and block fill independently.

A single [renewal batch](#renewing-a-balance) plus coinbase can occupy
up to 2 MiB even at level 0 if overhead fits the baseline. Mixed blocks
use the normal limits. The lowest level signed by any of the 64 senders
sets the expansion allowance for the whole batch.

[Relay and eviction](src/node/RELAY.md) · [Work levels and encoding](src/transaction/WORK.md) · [Fee ranking](src/node/templates.rs)

<a name="protocol"></a>
## ⛏️ Mining across eight strands

A miner starts with **eight tips and one ticket**. Each tip is the
latest master the miner knows on that strand. The [ticket](src/ticket.rs)
contains their hashes, a fresh public key, a nonce and any renewal or
checkpoint commitments. The last three bits of a successful RandomX
hash select a strand from 0 through 7.

The miner signs the new master with the ticket key. Its parent must
match the selected tip. The other seven strands can advance while the
miner works. Because tickets point across strands, a master on one
strand can confirm a payment on another.

[Optional merge mining](src/app/mining.rs) lets one RandomX calculation
count toward independent XAD and Monero targets. The console accepts
supplied Monero templates. The XAD wallet handles XAD only.

### Rewards and payments

Each strand has a permanent genesis at zero with no issuance. Its first
60 masters carry only rewards. That startup rule runs once.

| Schedule per strand | Miner subsidy per master | XAD per day per strand at target | XAD per day across eight at target |
|---|---:|---:|---:|
| First 691,200 masters | 26.4000 XAD | 19,008 | 152,064 |
| Every master thereafter | 0.6000 XAD | 432 | 3,456 |

Every master after genesis has one coinbase. It splits the miner subsidy
plus validated fees as evenly as whole atoms allow across **16 outputs**.
A positive prover reward adds a **17th output** for the address in the
proof. The miner and prover can use the same wallet or different wallets.

### When can I spend it?

Payments and change need **10 confirmations**. Miner and prover
rewards need **60**. Count the funding master and each later master
that depends on it, directly or indirectly. Each counts once. The
spending ticket must include those dependencies. The spending master
itself contributes zero.

For example, the funding master, four later local masters and five
dependent masters on other strands make ten. All 16 ring members must
qualify.

**Confirmations carry over into the next horizon.** A payment with two
local confirmations and eight dependent side confirmations is mature.
A renewal still needs a paid registration in a previous master of the
new horizon. The new output starts its own count at one when the batch
confirms. It needs nine more before you can spend it.
Use `sides STRAND HEIGHT` to preview [maturity](src/node/MATURITY.md).

<a name="zerosync-across-eight-strands"></a>
## 🧾 ZeroSync across eight strands

**One checkpoint captures all eight tips.** A prover records their IDs,
positions and period seals, then mines a SHA-256d header linked to the
previous checkpoint. A recursive proof verifies that link and carries
forward the cumulative work. Nodes check the covered tips against the
history named by the mining ticket.

| Work | What it decides |
|---|---|
| RandomX | Which strand a ticket can extend and which validated branch wins [fork choice](src/node/choice.rs) |
| SHA-256d | How much cumulative work a checkpoint adds to the history used for [bootstrap](zerosync/PAID.md#fresh-node-bootstrap) |
| Sender stamp | How far into an expanded queue or block a payment can fit |
| Ferry registration work | Whether an old output has the 12-bit proof required alongside its paid registration |
| Ferry closing proof | Whether a miner has completed the extra work for a specific group of 64 renewals on this parent |

### Where does the receipt live?

All eight strands can reference the same proof. When a strand adopts a
checkpoint, its [signed master](src/block.rs) carries a full copy of the
receipt. While that ID remains current, a ticket can reuse it with just
the 32-byte ID and 8-byte coverage count. The [boundary record](src/ledger/boundary.rs)
preserves the current and settled receipts across a cut.

### Who gets paid for a proof?

**One atom per newly covered master, paid once.** If three strands
advance by 3, 5 and 2 masters and the rest stand still, the prover earns
10 atoms. Genesis and repeat references earn zero. SHA-256d difficulty
adjusts every 16 checkpoints and has no effect on the payout.

Checkpoint number `n` settles on strand `(n − 1) mod 8`, starting at
`n = 1`. The first settlement there pays the address in the proof.
A reorganization can remove that payment with its master. Mining can
continue without a proof. When a miner includes one, nodes enforce its
coverage, amount and destination.

For two eligible proofs extending the same settlement, nodes prefer
greater coverage, then the lower checkpoint ID. A ticket already bound
to the smaller proof can still settle it first. [Peer reputation](zerosync/PAID.md#mempool-and-relay)
uses verified checkpoint advances to break ties in public mempool
similarity. It stays outside consensus.

### What happens at a cut?

A running node keeps its 320-bit cumulative SHA-256d work total through
the cut. An empty node can connect to peers and run `zerosync sync`.

1. Verify the settled receipts on offer and rank them by cumulative
   SHA-256d work. A pending proof cannot anchor discarded history.
2. Check the opening boundaries and replay the retained masters and
   slave blocks on all eight strands, including RandomX and payments.
3. Match the tips and seals to the receipt. Verify the settlement and
   remaining blocks before installing the ledger.

**Trust after a cut.** A fresh node assumes the strongest available
settled history is honest for the discarded portion. A receipt cannot
recheck discarded RandomX tickets or payments. If the checkpoint tips
are too old for the retained window, the node needs a newer settlement
or a locally pinned snapshot.

Use `save NAME` for a native snapshot and validation pins. To make
proofs, launch `./zerosync/run.sh shell` with the [CPU prover installed](zerosync/README.md#run-it)
and run `zerosync prove WALLET` with an open wallet. Proving is manual.
The first proof covers genesis. After settlement, the next proof can
cover the latest tips.

[Checkpoint rules, issuance limits and competing proofs](zerosync/PAID.md)

<a name="when-outputs-expire"></a>
## ✂️ Blockchain lifecycle

Follow **one strand**. A month is 21,600 master blocks. A **horizon**
is a 16-month period on that strand. When two horizons fill up, the
strand discards the older one and keeps the newer one. The first cut
comes at month 32, then another every 16 months.

### When do my coins expire?

Alice receives **1 XAD in month 3**. Her wallet calls that amount an
*output*. When Alice spends it, it becomes an *input* to her payment.

| Horizon | Months | What can Alice do with that 1 XAD? |
|---|---|---|
| 🟢 **A** | 1–16 | **Spend normally.** Once the output matures, she can spend part of it and get change. |
| 🟡 **B** | 17–32 | **Renew only.** She can send the whole output, minus a fee, to herself or someone else in a [batch of 64](#renewing-a-balance). |
| 🔴 **C** | 33–48 | **Too late for A.** Any unspent output from A expired at the end of month 32. |

**Does paying yourself buy more time?** Compare two choices for that same 1 XAD.

- **Pay herself in month 15.** Alice gets another A output. Its deadline is still month 32.
- **Renew to herself in month 20.** Alice gets a fresh B output when the batch confirms.
  Once it matures, she can spend it normally in B or renew it in C.
  Its deadline is month 48.

All inputs and decoys in one payment come from **one strand and one
horizon**. Alice can't combine an A output with a B output. She can
renew the A output to herself in B, then use both together once mature.

### How does a cutoff happen?

**Accepting master 691,200 triggers the first cut.** Every node applies
the cut automatically on that strand. It takes no extra block, mining
ticket or reward.

| Event | Master number | Masters retained after acceptance | Miner subsidy |
|---|---:|---:|---:|
| Two masters before the first cut | 691,198 | 691,198 | 26.4 XAD |
| One master before the first cut | 691,199 | 691,199 | 26.4 XAD |
| ✂️ First cut | 691,200 | 345,600 | 26.4 XAD |
| First master after the cut | 1 | 345,601 | 0.6 XAD |
| Second master after the cut | 2 | 345,602 | 0.6 XAD |

When master 691,200 arrives, each [node](src/ledger/mod.rs) does three things.

1. **Checks the block.** The node verifies the RandomX ticket, signature,
   slave blocks, payments and rewards, including any prover payout.
   This is the last master that can include [renewals](#renewing-a-balance)
   from the oldest 16 months.
2. **Applies the cut.** After accounting for those payments and rewards,
   the node discards masters 1 through 345,600 and their slave blocks.
   Unspent outputs left in that history expire permanently.
3. **Seals the boundary.** The node keeps the records needed to verify
   the surviving history. The next master, numbered **1**, names the
   sealed master **691,200** as its parent.

Every later cut follows the same steps after another 345,600 masters.
The [mining subsidy](#rewards-and-payments) drops **once**. Master 691,200
at the first cut earns the final 26.4 XAD subsidy. Every master after
that earns 0.6 XAD, even when the number 691,200 comes around again.

### One strand across five cuts

The “before cut” and “after cut” rows show two moments during acceptance
of **the same master**. The cut removes the oldest half of the history.

Read the middle column from **oldest to newest**. The right column
counts how many masters the strand holds at that moment. Genesis stays
at block 0 and is excluded from the count.

| Strand age | Master numbers still on the strand | Total masters |
|---|---|---:|
| 16 months | 1 → 345,600 | 345,600 |
| 32 months, before cut | 1 → 691,200 | 691,200 |
| ✂️ 32 months, after cut | 345,601 → 691,200 | 345,600 |
| One master later | 345,601 → 691,200 → **1** | 345,601 |
| 33 months | 345,601 → 691,200 → 1 → 21,600 | 367,200 |
| 40 months | 345,601 → 691,200 → 1 → 172,800 | 518,400 |
| 48 months, before cut | 345,601 → 691,200 → 1 → 345,600 | 691,200 |
| ✂️ 48 months, after cut | 1 → 345,600 | 345,600 |
| 49 months | 1 → 367,200 | 367,200 |
| 64 months, before cut | 1 → 691,200 | 691,200 |
| ✂️ 64 months, after cut | 345,601 → 691,200 | 345,600 |
| 65 months | 345,601 → 691,200 → 1 → 21,600 | 367,200 |
| 80 months, before cut | 345,601 → 691,200 → 1 → 345,600 | 691,200 |
| ✂️ 80 months, after cut | 1 → 345,600 | 345,600 |
| 81 months | 1 → 367,200 | 367,200 |
| 96 months, before cut | 1 → 691,200 | 691,200 |
| ✂️ 96 months, after cut | 345,601 → 691,200 | 345,600 |

**Why does block 1 come back?** Surviving masters keep their numbers.
The first cut frees numbers 1 through 345,600 for reuse. The very next
master gets number **1**, bringing the total to **345,601**.

At month 48, blocks 345,601 through 691,200 are now the oldest, so
they go. Blocks 1 through 345,600 stay. This pattern repeats forever.
Each payment signs the ID of the last master before its period, so
nodes can tell the periods apart even when block numbers repeat.

### What if a payment misses the cutoff?

At the end of month 32, the strand discards A and keeps B. The node
removes transactions [signed for B](src/transaction.rs) from its
[mempool](src/node/admission.rs), the queue of payments waiting for a block.

| What missed the last block of B? | What happens when C starts? |
|---|---|
| ♻️ **Renewal batch** spending outputs from A | All 64 unspent outputs expire. The batch cannot be retried. |
| 🎟️ **Seat registration** for an output from A | The registration expires. If the registration already confirmed, the fee stays paid. |
| 📨 **Ordinary payment** spending outputs from B | The recipient gets nothing. The sender keeps the unspent B outputs and can register them for renewal in C. |

### Renewing a balance

Each renewal sends the entire converted value of **one old output**,
less the fee, to **one address** on the same strand. There is no change.
The recipient can be offline.

For Alice's month 20 renewal, a five-atom fee leaves **0.9995 XAD** from
her original 1.0000 XAD. She can renew to herself or pay Bob directly.

> [!IMPORTANT]
> **The batch must confirm by the cut.** Run `coins alice 2` to check
> deadlines. A pending submission alone cannot save an output. Once
> its history expires, even an archive cannot restore the money.

#### ⛴️ Join a temporary ferry

Run `coins alice 2` to find an old receipt and its deadline. Then run
`renew alice 2 HEIGHT INDEX` to renew it to Alice. To pay Bob instead
and bid five atoms on settlement, use `renew alice 2 HEIGHT INDEX bob fee 5`.
An offline address also works. Keep Alice’s wallet open until a ferry closes.
The console simulates coordination on the isolated network.

| Stage | What the wallet does |
|---|---|
| 🎟️ Register | Reuse a confirmed seat, or prove control of the old output, solve 12 bits of work and pay for a seat from current funds. |
| 🧾 Match | Every four masters, group compatible seats in sets of 64, oldest registration first. Use the following master’s hash to break ties, build balanced alternatives and shuffle the rings. All 64 outputs can come from the same month. |
| ⛴️ Board | Signal all compatible choices with one readiness proof. Check the coordinator’s signed work and neighbor receipts. By default, sign one payment when all 64 seats are ready at one collector. Only complete batches enter relay. |
| ⛏️ Close and mine | The collector solves a 23-bit puzzle for the current parent and relays the complete batch. A miner binds its commitment into a RandomX ticket before searching for a winning nonce. |

**Keep your place.** With 65 compatible seats, the oldest 64 get the
first roster. Each seat has 64 choices in that round. With 128 seats,
each has **127 choices** and shares 63 with any particular companion.
Only two disjoint ferries could settle from those 128 seats. See the
[design and dropout tests](src/transaction/FERRY-DESIGN.md) for other
populations. An unused registration keeps its original confirmation height.

**Start early.** The last registration must confirm three masters before
the cutoff to qualify for the last match. Even then, too few compatible
passengers or a missed block can prevent settlement. Check `ferry status`
and `ferry score alice`. Run `ferry leave alice 2 HEIGHT INDEX` to stop
future signing. Earlier signatures cannot be withdrawn. The queue, scores
and signing limits disappear on exit.

**Find a ferry that needs your seat.** After registration, run
`ferry ready alice 2 HEIGHT INDEX` to see which rosters the wallet can
build, how many seats have signalled at one collector, and how many
masters remain. If the other 63 seats are ready together, the wallet
identifies your output as the missing seat. Use `renew` to board it.
If you already ran `renew`, the wallet is doing this automatically.

Run `ferry coverage alice 2 HEIGHT INDEX` for a passive count of distinct
directory hashes across connected miners, including the local node. It shows
how many advertised directories have an advertiser holding Alice's notice.
Repeated advertisements add no coverage. The notice proves control of
a seat and reveals interest in the selected rosters. It cannot spend funds.
The wallet distinguishes a split group from one ready at the same collector.
Even 64/64 still requires payment signatures, closure and confirmation.
Run the same command after signing to follow the batch on the current branch.

**Narrow the choices.** Run `ferry choices 2 HEIGHT INDEX` to see which
lists fit the current passengers. Copy a directory hash into
`ferry ready alice 2 HEIGHT INDEX DIRECTORY` to inspect just that roster.
Add `with H I` to `renew` to require
another specific confirmed output. For a queued, registered seat, use
`ferry prefer alice 2 HEIGHT INDEX H I` to set the requirement or omit
`H I` to clear it. These signals stay off-chain. They can reveal relationships
to the coordinator and may leave no compatible match.

**Check cooperation.** At 63 or 64 ready seats, `ferry ready` and
`ferry choices` show how many direct neighbors acknowledged the proposal.
The collector and each acknowledging neighbor independently check the same
chain-derived roster, solve a 12-bit puzzle and sign their work. At equal
readiness and equal standing for past violations, the wallet prefers more [verified receipts](src/transaction/RENEWALS.md#miner-cooperation).
Each neighbor key counts once. One operator can run several keys. A receipt
adds no passengers, and a solo collector can still serve a complete group.

**Check the collector.** Run `ferry pool 2` to compare public ferry IDs
with connected nodes. One complete ferry can start on an empty network.
A coordinator must currently carry a public ferry also visible to Alice’s
node and have a history of public settlements to get additional signatures.
Only `ferry advance alice 0 2 HEIGHT INDEX` opts into early payment
signatures with one passenger missing at the pinned node. This can release
up to three payments per output in a session under the
[local limits](src/transaction/RENEWALS.md#local-coordinator-history).
Each payment binds one directory. Overlapping totals can expose more
information about individual amounts.

**Two fees apply.** The wallet uses these minimums unless you bid more.

| When the fee is paid | Minimum | Who receives it |
|---|---:|---|
| Registration confirms | 1 atom per seat from current funds | The miner who includes the registration, even if the ferry never settles |
| The complete ferry confirms | 2 atoms per passenger from the old receipt | The miner who includes the ferry, earning at least 128 atoms for 64 passengers |

Failed matches cost no extra fee. If Alice has only old receipts,
`renew alice 2 HEIGHT INDEX payer carol registration-fee 3` uses Carol’s
current funds to pay three atoms for registration. Alice’s receipt must
cover the settlement fee and leave at least one atom after conversion.
Registration publishes the old output reference. A miner can collect
its own registration fees.

To register several seats together, use `ferry register alice 2 H1 I1 H2 I2`.
After confirmation, use `renew` for each output or pin a coordinator
with `ferry join alice 0 2 HEIGHT INDEX`. If a block misses an automatic
ferry, the collector can reuse eligible submissions. The next `merge prepare`
repeats closing work for the new parent. Allow private relay to finish
and prepare again if the batch was still private.

<details>
<summary>♻️ Manual proposals and independent submissions</summary>

| Who | Console command | Action |
|---|---|---|
| Miner | `ferry seats 2` | List unused seats by registration height with their source month and group. |
| Miner | `ferry propose 2 HEIGHT INDEX [CHOICE]` | Send this roster to neighbors and print the signed invitation with receipts. |
| Owner | `ferry review alice 0 2 HEIGHT INDEX HEX` | Check node 0’s assignment, work and neighbor receipts on the current tip. |
| Owner | `renew-share alice 2 HEIGHT INDEX [TO] [fee FEE]` | Verify the current assignment and return one signed submission. An optional `roster HEX` before the recipient accepts the raw list from `ferry roster`. |
| Collector | `renew-add HEX` | Verify each submission and display the directory ID and count. |
| Collector | `renew-close 2 DIRECTORY` | Solve the closing proof after 64 submissions. |
| Collector | `renew-submit 2 DIRECTORY` | Verify and relay the complete batch. |
| Miner | `merge prepare SEED_HEX`, `merge load DIFF_HEX BLOCK HASHING`, `merge try NAME NONCE` | Prepare after public relay. A win assembles the eligible payments immediately. |

After a missed manual batch, repeat `renew-close` and `renew-submit`
on the new parent. `renew-drop 2 DIRECTORY` discards local batch state.
It cannot revoke a signature already sent.

</details>

**Privacy and availability.** A collector with all shares learns the gross
total before mining. Anyone knowing 63 amounts can deduce the last one.
Registration prices seats. It cannot prove independent ownership or force
a collector to publish. A missing signer or undersupplied month can stall
a ferry. See [renewal rules and privacy limits](src/transaction/RENEWALS.md).

### Checking live supply after a cut

`supply 2 live` rebuilds the public balance from retained masters.
Each strand keeps a pool for the previous period and one for the current
period. A renewal moves the same gross amount between them. The fee
comes out of that amount. Neither pool may go negative.

```text
live backing = retained miner and prover subsidies
             + gross renewals imported from discarded history
             − reduction at the retained cut
```

Renewals between two visible periods cancel out. At a cut, old funds
left behind expire. Each strand caps live backing at **18,446,744.0737 XAD**.
It reserves 207,360 XAD for the next period's miner subsidies and
1,935.36 XAD for one maximum-span proof.

If expiry frees too little room, a proportional reduction applies to
surviving outputs, including renewed ones. Each output rounds down to
whole atoms. The public balance includes immature funds and can include
rounding residue. [Public pool arithmetic](src/ledger/LIVE_SUPPLY.md)

<details>
<summary>💾 Local storage and pruning</summary>

Local pruning removes verified slave bodies while preserving masters
and the records for spending and wallet scans. Balances and expiry
deadlines stay the same. New blocks always require full bodies.

| Command | Effect |
|---|---|
| `window all 720` | **Immediately prunes** bodies older than 720 masters per strand, about a day at target. |
| `storage 2` | Counts retained masters, local slaves and pruned slaves. |
| `window 2 full` | Keeps future bodies on strand 2. Previously pruned bodies remain absent. |
| `refill 2 HEIGHT` | Fetches available bodies inside a widened window. |
| `audit 2` | Rechecks retained proofs. A connected peer must supply any missing bodies. |

[Local validation pins](src/ledger/storage.rs) bind pruned records to
the rules in effect when the node validated them.

</details>

<a name="wallets-and-swaps"></a>
## 🔁 Wallets and swaps

Ordinary payments stay on one strand. For a trade between strands, two
funded wallets use `offer`, `accept`, `fund` and `claim`. Each leg needs
at least two atoms. The wallet requires a positive receipt after fees.

Both parties can read the encrypted lock amount. Everyone can see the
fee, lock ID, deadline and shared condition linking the two legs. A
claim also reveals the preimage. A claim or refund adds a 96-byte
BLS12-381 point so validators can check `locked amount = new credit + fee`.

**Watch both clocks.** Each leg has its own refund height. A claim or
`refund` must confirm within the lock's funding period. The wallet leaves
a 20-master refund margin before rollover. An unsettled lock cannot
join a renewal batch. Delays and reorganizations can interfere with
recovery. There is no background watcher.

<details>
<summary>🔐 Wallet files and recovery</summary>

Keep `.xad-expiry/` private. The [wallet](src/wallet/vault.rs) stages
encrypted data in `.pending` before replacing `.current` and keeps one
`.previous` backup. An interrupted save can leave a staging file that
blocks another save. Preserve all three files. A backup can lack recent
[swap state](src/wallet/swap.rs).

</details>

<a name="security-disclaimer"></a>
## 🛡️ Security disclaimer

XAD is a research project. Its cryptography, parameters and combined
privacy properties have not been independently audited.

### Payment proofs

**Every ordinary payment, renewal, swap claim and refund carries a
mandatory balance check.** The [mempool](src/node/admission.rs) and
[block validator](src/block.rs) verify the embedded proofs. The
[receiving wallet](src/output.rs) checks the amount it opens against
the output's independent binding and bounds.

| Check | What the node verifies |
|---|---|
| [CLSAG on Curve41417](src/crypto/clsag.rs) | Ring authorization and key images for detecting repeated spends |
| [Commitments and Bulletproofs+](src/crypto/range.rs) | Commitment balance including the public fee, and amount ranges |
| [Ordinary payments and swap funding](src/transaction/fail_stop/funding/compact.rs) | Selected credits match one-use serials and balance against outputs plus fee |
| [Renewals](src/transaction/renewal.rs) | All 64 members reconcile with the old pool debit after any conversion and rounding |
| [Claims and refunds](src/transaction/fail_stop/funding/compact.rs) | The named lock is consumed once and its binding matches the new credit plus fee |
| [Public accounting](src/ledger/pools.rs) | Only scheduled miner subsidies and eligible prover payments add issuance |

The independent [BLS12-381 equations](src/transaction/fail_stop/algebra.rs)
still apply if someone learns `h` in Curve41417's `H = hG`. With valid
parameters, correct arithmetic and bounded amounts, a one-atom mismatch
fails the equality. **A guarantee against hidden inflation under total
cryptographic failure remains unproved.** The [older detached proof argument](src/transaction/fail_stop/FUNDING.md#exact-scope-and-privacy)
does not establish every property of the v10 compact proof.

<details>
<summary>🔎 Optional detached proofs</summary>

For supported payments, `funding relay` enables a separate proof exchange.
With two open wallets and mature funds, `pay-funded alice bob 0 600 1`
submits a payment. `funded bob 0` lists locally checked, unspent receipts
after confirmation. A private single-use invoice from `invoice bob` can
replace Bob's wallet name.

`funding miner` advertises verification. `funding off` clears the optional
cache and disables relay. Participating peers can see the opt-in. The
extra proof stays outside block storage, transaction fees and consensus.

</details>

### Ring privacy

Each period starts its own set of ordinary decoys. Once the first reward
of month 16 reaches 60 local confirmations, ordinary payments, including
registration funding, must draw from 16 distinct months. Renewals use
four disjoint rings of 16 registered outputs from the previous period.
Each passenger signs once. A ring drawn from one month reveals the
source month of every payment in it.

Public rewards, fees, tight amount bounds and overlapping rings can
narrow the possible sources. In a full renewal batch all 64 candidates
have spent. The mapping from old outputs to new ones can still be
uncertain. [Decoy selection](src/select.rs)

### Reporting a verified failure

The [funding trail](src/ledger/trail/mod.rs) checks whether distinct
sources exist and can cover public withdrawals. Use `trail 2` for strand 2
or `scan-for-scammers alice 2` for Alice's local view. A clean scan alone
cannot rule out hidden inflation.

The [safety verifier](src/safety.rs) accepts evidence that a confirmed
input used the key image of an output excluded from its possible sources,
or proof of knowledge of the discrete logarithm of the fixed amount
generator H. The latter establishes a failed assumption. It says nothing
about how much money changed hands.

`prove-exclusion alice 2` searches retained history for the first kind
of evidence. **Publishing it links the output to its key image.** The
wallet keeps it local until the user submits it with `report-proof HEX`.

Each peer checks the evidence independently. A peer missing the relevant
history may be unable to confirm it. A node that verifies the proof halts
payment relay, block assembly and tip changes on **all eight strands**,
then forwards the evidence. Inspection remains available through `status`.

---

[🧪 Benchmarks and test commands](BENCHMARKS.md) · [📚 ZeroSync guide](zerosync/README.md) · [🧮 Supply rules](src/ledger/LIVE_SUPPLY.md)

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
