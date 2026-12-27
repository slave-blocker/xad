# XAD — yacc (yet another crypto currency)

XAD is a Monero-inspired experiment in digital cash. Each chain keeps
at most 32 months of blocks. You can move your money forward before
the old blocks disappear.

🧵 **Eight chains, one wallet.** Each chain is called a *strand*. Every
node follows all eight. Each payment stays on one strand.

💍 **Private payments, public accounting.** You can pay someone who is
offline. The amount is confidential. Anyone can check the public totals.

♻️ **Coins have a deadline.** Spend them normally in the window when you
receive them. In the next window, renew them. After that, they expire.

🧾 **One checkpoint covers all eight strands.** ZeroSync helps a new
node catch up after old blocks disappear.

[Expiry](#when-outputs-expire) · [Run XAD](#build-and-run) · [Pay](#paying-an-offline-recipient) · [Renew](#renewing-a-balance) · [Block numbers](#one-strand-across-five-cuts) · [Sizes](#transaction-sizes) · [Fees](#sender-work-and-fees) · [Mining](#protocol) · [ZeroSync](#zerosync-across-eight-strands) · [Security](#security-disclaimer)

> [!WARNING]
> **Experimental and unaudited.** Use disposable data. The Rust console
> runs an isolated network in one process, with no network sockets.

<a name="when-outputs-expire"></a>
## ⏳ When do my coins expire?

Your balance is a collection of individual amounts called **outputs**.
When you spend one, it becomes an **input** to a transaction.

Each strand divides its history into **16-month windows called horizons**.
All ordinary outputs created in the same horizon share a deadline. An
output from month 3 and one from month 15 expire together.

Follow **1 XAD that Alice receives in month 3** on strand 2.

| Horizon | Months | What Alice can do |
|---|---|---|
| 🟢 A | 1–16 | **Spend normally.** Once the payment matures, Alice can spend part of it and get change. |
| 🟡 B | 17–32 | **Renew only.** Alice can send the whole A output, minus a fee, to herself or someone else. A batch of 64 renewals must confirm by the end of B. |
| 🔴 C | 33–48 | **The original output has expired** if Alice left it unspent. The strand discarded A at the end of B. |

**Does paying yourself buy more time?** Compare two choices for that 1 XAD.

- **Month 15, still in A.** A payment to herself creates another A
  output. Alice's deadline stays at the end of month 32.
- **Month 20, now in B.** A confirmed renewal to herself with a fee
  of 0.0005 XAD gives Alice a fresh **0.9995 XAD** output in B. She can
  spend it normally in B once it matures. If she still has it in C,
  she can renew it again. Its deadline is the end of month 48.

### Can I combine old and new coins?

All inputs and their decoys must come from **one strand and one horizon**.
Suppose Alice has 0.6 XAD from A and 0.6 XAD from B. Her balance is
1.2 XAD, but she can't combine them to pay 1 XAD in B. She can first
renew the A output to herself. Once the new output matures, both are
from B and can fund one payment if they cover the amount and fee.

### What if a payment misses the cutoff?

At the end of month 32, the strand drops A and keeps B. This is the
first **cutoff**. The node removes transactions [signed for B](src/transaction.rs)
from its [mempool](src/node/admission.rs), the queue of payments waiting
for a block.

| Still waiting when B ends | What happens when C starts |
|---|---|
| A renewal batch spending outputs from A | All 64 unspent outputs expire. The batch cannot be retried. |
| An ordinary payment spending outputs from B | The recipient gets nothing. The sender keeps the unspent outputs and can sign a new renewal in C. |

> [!IMPORTANT]
> **Check the deadline with [`coins alice 2`](#check-the-wallet-first).**
> A renewal must land in a valid block by the deadline. Even a backup
> cannot restore an expired output.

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

Start a fresh chain for v10 payments and the default paid checkpoints.
Earlier network snapshots, validation pins and balances are incompatible.

The shell starts at node 0 with mining off. Type `help` for the full
command list or `quit` to leave. Standalone XAD needs no Monero daemon.

| At the `xad>` prompt | What you'll see |
|---|---|
| `status` | The latest block on each strand and the node's checkpoint status |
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
## 📨 Using the wallet

Bob gives Alice an address and goes to sleep. Alice can send a payment
using that address and her local ledger. Bob can scan for it later.

**1 XAD = 10,000 atoms.** The console accepts whole atoms or an XAD
amount with up to four decimal places. `5` and `0.0005XAD` mean the same thing.

Set `XAD_WALLET_PASSWORD` in the process environment before launching
the shell. Keep it out of source files and shell history. `wallet new alice`
creates an empty wallet. Use `wallet open alice` to reopen it.

### Check the wallet first

Run `balance alice 2` to see how much Alice can spend on strand 2.
Run `coins alice 2` to see each output's status for the next master block.

| Wallet says | What it means |
|---|---|
| `available` | The wallet can use this output for an ordinary payment. |
| `batch candidate` | This is from the previous horizon. It may qualify for a renewal batch. |
| `waiting for maturity or decoys` | The wallet can't use this output yet. Check confirmations, available decoys and whether the amount covers the fee. |
| `rounded to zero` | A [supply adjustment](#checking-live-supply-after-a-cut) left no whole atoms. |

**Last spend height** is the final block number that can include a
renewal of this output. Block numbers [wrap back to 1](#one-strand-across-five-cuts),
so a smaller number can still be ahead.

### Send a payment to an offline recipient

Alice needs enough available funds on strand 2 to cover the payment
and fee with one or two inputs. Bob runs `address bob` and shares the
printed address. Alice replaces `ADDRESS_HEX` with that address.

```text
pay-offline alice ADDRESS_HEX 2 1.0000XAD 5
```

Once a miner includes the payment in a valid block, Bob receives
**1.0000 XAD** and the miner earns **five atoms** in fees. Alice gets
any change. The payment and change belong to the current horizon. With both
wallets open, `pay alice bob 2 1.0000XAD 5` does the same thing.

### When can I spend it?

Payments, change and renewed outputs need **10 confirmations**. Miner
and prover rewards need **60**. The block that creates the output counts
as the first confirmation. Later blocks on any strand can count if they
depend on that block. Each counts once.

For an ordinary payment, the wallet groups each input with 15 decoys.
All 16 members of this *ring* must be mature. For a renewal, only
confirmations on the output's own strand count. Use `sides STRAND HEIGHT`
to check [maturity](src/node/MATURITY.md).

### Renewing a balance

A renewal moves **one old output** to **one address** on the same
strand. The recipient gets the full amount after any [supply adjustment](#checking-live-supply-after-a-cut)
and the fee. There is no change. The recipient can be offline.

For an output marked `batch candidate`, copy its `HEIGHT` and `INDEX`
from `coins alice 2`. Choose **one** destination.

| Destination | Command |
|---|---|
| Alice's own wallet | `renew-share alice 2 HEIGHT INDEX` |
| Bob, with a five-atom fee | `renew-share alice 2 HEIGHT INDEX ADDRESS_HEX fee 5` |

The command prints a signed submission. Send it to the person collecting
the batch. **The money moves only when a miner includes the complete
batch in a valid block.** A batch needs 64 matching submissions, so
start early.

<details>
<summary>♻️ How the 64 submissions fit together and how to retry a missed block</summary>

The batch uses four rings of 16, with one candidate per month in each
ring. The first 63 senders can disconnect after submitting. The last
sender signs the closing payment, called the **lid**, and stays online
to release the last masked share after verifying a winning ticket.

In this example the collector and miner share a node. Use one destination
per payment. The lid sender must keep the last share private and never
submit an ordinary share for that source.

| Who | Console command | Action |
|---|---|---|
| Alice | `coins alice 2` | Find a batch candidate, its height, index and deadline. |
| Alice | `renew-share alice 2 HEIGHT INDEX` | Sign a renewal to herself at the default fee. |
| Alice | `renew-share alice 2 HEIGHT INDEX ADDRESS_HEX fee 5` | Alternatively, sign a payment to Bob. An open wallet name works too. |
| Collector | `renew-add HEX` | Check a signed submission and display its directory ID and count. |
| Collector | `renew-prefix 2 DIRECTORY` | After 63 submissions, give this digest to the last sender. |
| Last sender | `renew-lid carol 2 HEIGHT INDEX PREFIX [TO] [fee FEE]` | Sign the lid for the current parent. Keep the member ID and send the lid hex. |
| Collector | `renew-close HEX` | Check the lid and close the batch before preparing work. |
| Miner | `merge prepare SEED_HEX`, `merge load DIFF_HEX BLOCK HASHING`, `merge try NAME NONCE` | Include closed groups in the ticket. A win for a local group pauses assembly. |
| Miner | `renew-request 2 DIRECTORY` | Give the winning ticket to the last sender. |
| Last sender | `renew-release carol MEMBER REQUEST` | Verify work locally and send back the masked reply. |
| Collector | `renew-reply 2 DIRECTORY HEX` | Check the last share against the signed lid. |
| Collector | `renew-submit 2 DIRECTORY` | Verify and relay the opened batch. |
| Miner | `merge finish NAME` | Assemble the held win with eligible public payments. |
| Collector | `renew-drop 2 DIRECTORY` | Discard a group locally. |

Let a private relay stem become public before `merge finish`. If the
next block misses the group, the lid and reply expire. To retry within
the same horizon, the collector can keep the first 63 submissions in
order while they remain eligible. Only the last sender signs again for
the new parent. Use the new lid with `renew-close` and prepare fresh work.
Once the horizon ends, the whole batch expires. Use `renew-forget carol MEMBER`
to discard an old pending lid.

The block reveals the gross total, fees and spent set. Anyone who knows
63 amounts can deduce the last one. Public rewards or a collector who
controls the lid can reveal the total early. A miner can learn the total
and still withhold the block. [Renewal rules and privacy limits](src/transaction/RENEWALS.md)

</details>

## ✂️ Blockchain lifecycle

**What comes after block 691,200?** Block 1. 😁 Zero is taken.
Genesis lives there.

The main blocks on each strand are called **masters**. A month on a
strand means 21,600 masters. A horizon lasts 345,600 masters.

- **End of month 16.** The strand keeps A as B begins. Nothing expires yet.
- **End of month 32.** The strand drops A and keeps B as C begins.
- **End of month 48.** The strand drops B and keeps C. This repeats every 16 months.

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

Each [node](src/ledger/mod.rs) first checks the block, including all
payments and rewards. **A renewal from A still counts in this last block.**
The node then discards A and saves a record of the boundary. The next
master, numbered **1**, links directly to the sealed master **691,200**.

The [mining subsidy](#rewards-and-payments) drops **once**. Every master
after the first cut earns 0.6 XAD, even when 691,200 comes around again.

### One strand across five cuts

Read the middle column from **oldest to newest**. Each pair of “before”
and “after” rows shows **the same master** triggering a cut. The right
column counts the masters still on the strand, excluding genesis.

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
The first cut frees numbers 1 through 345,600 for reuse. At month 48,
the blocks numbered 1 through 345,600 are now the newest. Each payment
signs the ID of the last master before its horizon, so nodes can tell
the horizons apart.

### Checking live supply after a cut

`supply 2 live` rebuilds the public balance from retained masters.
Each strand keeps one pool for the previous horizon and one for the
current horizon. A renewal moves money between them. Its fee comes out
of the same amount. Neither pool may go negative.

If the strand is near its supply limit at a cut, surviving outputs can
lose a proportional share of their value, including renewed outputs.

<details>
<summary>🧮 How the node calculates the balance and any reduction</summary>

```text
live backing = retained miner and prover subsidies
             + gross renewals imported from discarded history
             − reduction at the retained cut
```

Renewals between two retained horizons cancel out. At a cut, old funds
left behind expire. Each strand caps live backing at **18,446,744.0737 XAD**.
It reserves 207,360 XAD for the next horizon's miner subsidies and
1,935.36 XAD for one maximum-span proof.

If expiry frees too little room for these reserves, the node applies the
reduction and rounds each output down to whole atoms. The public balance
includes immature funds and can include rounding residue.
[Public pool arithmetic](src/ledger/LIVE_SUPPLY.md)

</details>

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

## 📦 From wallet to block

1. **Sign.** The [wallet](src/wallet/mod.rs) selects one or two mature
   inputs from the same strand and horizon. It builds a ring of one real
   source and 15 decoys per input, signs with CLSAG and includes the
   [mandatory proofs](#payment-proofs). Change goes back to Alice.
2. **Relay.** The [node](src/node/admission.rs) checks the payment,
   its fee and possible conflicts. Dandelion++ can forward it privately
   before public broadcast. Only public payments enter mining templates.
3. **Mine.** The miner packs signed payments into *slave blocks*. The
   master lists each slave's hash, payment count and ordered key images.
   The final slave carries the *coinbase*, the transaction that pays the
   miner and any prover.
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

**A plain address payment with two inputs and two outputs (2 → 2) has
a conservative upper bound of 20,753 bytes in v10.** The 16 KiB proof
allowance covers just one part of the signed payment. Invoices, swaps
and renewal batches have their own layouts.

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

The wallet starts at **work level 0**. If the block is getting full,
Alice can have her wallet do extra computation to qualify for more
space. Among payments that fit, the local miner tries the highest
fee per byte first. Alice pays once, when the payment lands in a block.

- **Fee.** The wallet default and consensus minimum are one atom per
  signed payment. An empty relay queue asks for one atom per started
  16 KiB. A busy queue can ask for more.
- **Work.** `work alice 2` selects level 2 for new payments. Reopening
  the wallet resets the setting to 0. Existing signatures keep their level.
- **Quote.** `relay 2 16384` asks about a 16,384-byte payment on strand 2.
  An empty queue requires a one-atom bid. `relay 2 16385` brings the
  minimum to two. Quotes are free. Use the full encoded size, including proofs.

### What gets mined?

**The last byte of a payment sets its minimum work level.** If the
block's baseline is 300,000 bytes, a payment ending at byte 300,000
fits at level 0. One byte farther needs level 1. This applies to every
ordinary payment shape, from 1 → 1 through 2 → 2.

<details>
<summary>⚙️ How the node counts bytes and checks sender work</summary>

Each strand uses the median size of its last 100 blocks, with a floor
of **300,000 bytes**. At startup it uses the available history. Count
all overhead first, including the ticket, headers, coinbase and any
checkpoint attachment. Then count payments in block order.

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
up to 2 MiB even at level 0 if overhead fits the baseline. Each member
still signs its own fee and work. Mixed blocks use the normal limits.

[Relay and eviction](src/node/RELAY.md) · [Work levels and encoding](src/transaction/WORK.md) · [Fee ranking](src/node/templates.rs)

</details>

<a name="protocol"></a>
## ⛏️ Mining across eight strands

Each strand targets **one master every two minutes**. Across all eight,
that's one every 15 seconds on average.

A miner starts with **eight tips and one ticket**. A tip is the latest
master the miner knows on a strand. The [ticket](src/ticket.rs) includes
all eight hashes, a fresh public key and any renewal or checkpoint
commitments. The miner varies a number called a nonce until the RandomX
hash meets the target. Its last three bits select a strand from 0 through 7.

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

<a name="zerosync-across-eight-strands"></a>
## 🧾 ZeroSync across eight strands

**One checkpoint records where all eight strands stood at the same time.**
The prover links it to the previous checkpoint with a SHA-256d header.
The prover packages a recursive proof in a *receipt*. With that one
receipt, another node can verify the link and the work accumulated
across earlier checkpoints. The node also checks the eight tips against
the history named in the mining ticket.

| Work | What it decides |
|---|---|
| RandomX | Which strand a ticket can extend and which validated branch wins [fork choice](src/node/choice.rs) |
| SHA-256d | How much cumulative work a checkpoint adds to the history used for [bootstrap](zerosync/PAID.md#fresh-node-bootstrap) |
| Sender stamp | How far into an expanded queue or block a payment can fit |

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

The strands take turns paying. Checkpoint 1 settles on strand 0,
checkpoint 2 on strand 1, and so on through strand 7. Then strand 0
takes its turn again. Only the assigned strand pays the address in the
proof. A reorganization can remove that payment along with its master.

Mining can continue without a proof. When a miner includes one, nodes
check the covered blocks, payment amount and destination.

<details>
<summary>🏁 What if two provers compete?</summary>

Suppose two valid proofs build on the same settled checkpoint. One
covers 100 new masters, the other 150. Nodes prefer the one covering
150 for new tickets. If both cover the same number, the lower checkpoint
ID breaks the tie.

A miner with a ticket for 100 can still settle it first. In that case,
the next proof builds on that settlement and can cover the remaining
50 masters. [Peer reputation](zerosync/PAID.md#mempool-and-relay) uses
verified checkpoint advances to break ties in public mempool similarity.
It stays outside consensus.

</details>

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

## 🔁 Wallets and swaps

Ordinary payments stay on one strand. For a trade between strands, two
funded wallets use `offer`, `accept`, `fund` and `claim`. Each leg needs
at least two atoms. The wallet requires a positive receipt after fees.

Both parties can read the encrypted lock amount. Everyone can see the
fee, lock ID, deadline and shared condition linking the two legs. A
claim also reveals the preimage. A claim or refund adds a 96-byte
BLS12-381 point so validators can check `locked amount = new credit + fee`.

**Watch both clocks.** Each leg has its own refund height. A claim or
`refund` must confirm in the same horizon that created the lock. The
wallet leaves a 20-master refund margin before that horizon ends.
An unsettled lock cannot join a renewal batch. Delays and reorganizations
can interfere with recovery. There is no background watcher.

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

Each horizon starts its own set of decoys. Once the first reward of
its 16th month reaches 60 local confirmations, rings from that horizon
must draw from 16 distinct months. That rule stays with them into the
next horizon.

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

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
