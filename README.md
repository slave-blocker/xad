# XAD — yacc (yet another crypto currency)

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

**What comes after block 691,200?**

**Block 1.** 😁 Zero is taken. Genesis lives there.

XAD is a Monero-inspired experiment in digital cash. Can a coin run
forever if it keeps throwing away half its blockchain?

Each strand keeps up to 32 months of history. When it fills up, the
oldest 16 months go. **The money has to move before the history goes.**
To cross that horizon, you can pay somebody else, even if they're
offline. You can also pay yourself. Either way, your payment needs 63
others to complete the batch.

Every node runs **eight proof-of-work (PoW) strands**. One wallet can use all
eight. Each strand keeps its own blocks, outputs, queue of pending
payments (the mempool) and expiry calendar. Mining tickets tie the
histories together. The Rust console runs a whole development network
in one process, with no network sockets.

[Run it](#build-and-run) · [Send a payment](#paying-an-offline-recipient) · [Transaction sizes](#transaction-sizes) · [Fees and PoW](#sender-work-and-fees) · [Mining](#protocol) · [ZeroSync](#zerosync-across-eight-strands) · [Cross the horizon](#renewing-a-balance) · [Check the supply](#checking-live-supply-after-a-cut) · [Proofs](#payment-proofs) · [Security](#security-disclaimer) · [Donate](#monero-donations)

> [!WARNING]
> **Experimental and unaudited.** Use disposable data. Version 10 needs a
> fresh development chain and newly signed payments. Paid checkpoints
> are now the default. The former version 2 network has different genesis
> IDs and master encoding. Its snapshots, validation pins and balances
> do not migrate. Unrenewed funds expire.
> The lid sender must keep the last share private until a ticket wins.
> Reward totals can already be public. A winning miner can learn the
> total and still withhold the block.

## 🥷 What does a payment look like?

- 💍 **Rings of 16.** Each input has one real source, 15 decoys and its own CLSAG signature. All the rings in a payment come from one strand and one 16-month period.
- 📨 **Send once and disconnect.** Bob can give Alice an address and go to sleep. Neither the miner nor Alice needs to wake him up.
- 🌱 **Dandelion++** can forward a payment privately at first, then spread it publicly. The console simulates both phases.
- 🧮 **Private amounts, public accounting.** The payments carry proofs. The master blocks carry the numbers anyone can add up.
- ⚡ **Want more room? Do some work.** The sender can sign a PoW stamp. The same stamp works in the relay queue and in the block. The miner still has to find a RandomX ticket.
- 🔁 **Different strands?** The wallet supports atomic swaps. A payment and all its change stay on one strand.

| Where the money comes from | Inputs → outputs | Where it can go |
|---|---|---|
| Current period | 1 → 1, 1 → 2, 2 → 1 or 2 → 2 | A recipient on the same strand, with optional change |
| Previous period | 64 signed 1 → 1 renewals in one batch | Each sender chooses one address, including their own |

**One XAD is 10,000 atoms.** Payments, renewals, rewards, swaps and fees
all use four decimal places. In the console, `5` and `0.0005XAD` mean the
same thing. Even a fifth decimal place of zero gets rejected.

## Build and run

On 64-bit Ubuntu 24.04 or Linux Mint 22 for x86-64, install the build
tools and RandomX library. Use [Rust](https://rustup.rs/) 1.88 or newer.

```sh
sudo apt update
sudo apt install git build-essential librandomx-dev
```

Build from the checkout with the [locked dependencies](Cargo.lock) cached locally.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo build --release --locked --offline
./target/release/xad status
./target/release/xad shell
```

The standard build verifies [paid checkpoints](zerosync/PAID.md) and
enforces their payouts. Mining works without a proof. To generate proofs
locally, use `./zerosync/run.sh shell` and `zerosync prove WALLET`.
For the previous network use `--no-default-features --features zerosync`
or [the version 2 commands](zerosync/README.md#version-2-reference).

Standalone XAD needs no Monero daemon. If the linker cannot find
`-lrandomx`, check that `librandomx-dev` is installed.

### First session

Try this at the `xad>` prompt. No wallet, funds or mining required.

```text
node new 1
connect 1 25
sample 1 4
tick 5000
template 4
node use 1
status
relay 2 16384
relay 2 16385
scale 2 691200
scale 2 after-cut
supply 2 live
quit
```

The link between nodes 0 and 1 simulates a 25 ms round trip. Both public
pools start empty, so the first sample reports zero observations.
`tick 5000` advances relay by five seconds. The template reaches round 1
and all eight strands are still at genesis. Mining stays off.

Look for two changes in the output before quitting.

- **One extra byte can cost an atom.** From 16,384 to 16,385 bytes the relay estimate goes from 0.0001 to 0.0002 XAD.
- **The number repeats. The big reward doesn't.** The two `scale` previews show 26.4000 XAD at block 691,200 and 0.6000 XAD at the following block 1. The actual live balance is still zero.

Use `./target/release/xad help` for the full command list.

### Paying an offline recipient

Set `XAD_WALLET_PASSWORD` in the process environment before starting the
shell. Use a disposable password and keep it out of source files and
shell history. `wallet new alice` creates an empty wallet. Use
`wallet open alice` to reopen it. The examples below assume funds have
already been mined or received and are mature.

Bob runs `address bob` and gives Alice the printed hex. Alice replaces
`ADDRESS_HEX` with it and uses her local ledger to sign.

```text
balance alice 2
coins alice 2
pay-offline alice ADDRESS_HEX 2 1.0000XAD 5
```

Alice sends Bob **1.0000 XAD** on strand 2 and bids **0.0005 XAD**.
If both wallets are open, `pay alice bob 2 1.0000XAD 5` does the same
thing. The two commands are aliases. Submission goes to the selected
node. Bob can scan later, once a miner includes the payment.

### From wallet to block

1. **Alice signs.** The [wallet](src/wallet/mod.rs) selects up to two
   mature credits on the same strand. It includes the fee, sends any
   change back to Alice and builds one ring of 16 per input. The
   [signed payment](src/transaction/wire.rs) carries its period anchor,
   sender work, authorizations and mandatory [proofs](#payment-proofs).
2. **Peers check and relay.** Each [mempool](src/node/admission.rs)
   checks the bid, verifies the payment against its ledger and checks
   for conflicts with pending spends. Only public payments can enter a
   mining template.
3. **The miner packs the payment.** The [template](src/node/templates.rs)
   ranks eligible bids by fee per byte. A payment slave holds the complete
   transaction. The signed master commits to the slave hash and ordered
   key images. The final slave pays the miner the subsidy plus fees
   and includes any separate prover payment.
4. **Bob's node verifies the block.** It checks the ticket, master
   signature, slave bodies, payment proofs, spends and public balances
   before [updating the ledger](src/ledger/mod.rs). Bob can see his
   receipt before it reaches [spending maturity](src/node/MATURITY.md).

## Transaction sizes

**A 2 → 2 payment measured 15,033 bytes, including all mandatory proofs.**
Alice spent two 16,500-atom rewards, sent Bob 16,501 atoms, paid the
miner one atom and received 16,498 atoms in change.

The [wallet-to-block test](src/node/payment_tests.rs) mined 60 RandomX
masters on strand 1. Each row spent mature rewards from the same
starting ledger in a separate block at height 61. The receiving node
checked the block, removed the confirmed payment from its mempool and
verified the wallet balances. The table counts the bytes of the signed
v10 payment in its slave, excluding the slave header and other block data.

| Inputs → outputs | Conservation proof (bytes) | Other bytes | Total bytes | Create | Validate |
|---|---:|---:|---:|---:|---:|
| 1 → 1 | 3,888 | 2,507 | **6,395** | 1.37 s | 381 ms |
| 1 → 2 | 8,016 | 2,952 | **10,968** | 3.48 s | 666 ms |
| 2 → 1 | 6,768 | 3,692 | **10,460** | 0.85 s | 608 ms |
| 2 → 2 | 10,896 | 4,137 | **15,033** | 1.42 s | 921 ms |

Other bytes include ring references, CLSAG signatures, Bulletproofs+,
outputs and the 32-byte period anchor. Times are **one release run per
shape**. Creation includes wallet input selection, proofs and signing.
Validation checks the decoded payment against the ledger. Neither timer
includes relay, ticket mining or block replay. The 2 → 2 sender used work
level 1 because the block also carried a [ZeroSync receipt](#where-does-the-receipt-live)
and a separate one-atom prover payout. The other senders used level 0.

### How large can a transaction get?

| Limit | What it applies to |
|---|---|
| Up to 2 inputs and 2 outputs | An ordinary current-period payment, including change. |
| 16,384 bytes | Each [embedded conservation proof](src/transaction/wire.rs). Other transaction fields take additional space. |
| 65,536 bytes | A [payment slave](src/block/packing.rs) including its 12-byte header. A larger payment must occupy a slave alone and still fit the block. |
| 32 MiB | Absolute cap on the whole block. The [dynamic weight and sender work limits](#what-gets-mined) usually allow much less. |

For a **plain 2 → 2 address payment**, 20,753 bytes is a conservative
upper bound from the v10 encoding. The 4,137 bytes above include 32
[ring references](src/transaction/references.rs) of two bytes each.
Allow up to four bytes for each height difference and five for each
output index, eight extra bytes for a [scale reduction](src/amount.rs) and the
full proof allowance. That gives `4,137 + 32 × 7 + 8 + 16,384 = 20,753`.
The proof length depends on the [amount bounds of the ring members](src/transaction/fail_stop/funding/compact.rs).
This bound leaves room for encodings the wallet may never need.
Invoice payments, swaps and [64-member renewals](#renewing-a-balance)
have different layouts.

Run the four cases on the default paid network with the cached dependencies.

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --release --locked --offline \
  --lib wallet_to_block -- --ignored --nocapture
```

## Sender work and fees

**Sender PoW opens extra space. The fee per byte decides who goes first
among eligible payments.** There is only one fee, paid to the miner on
inclusion. Relay checks that same bid. The wallet never raises it for you.

The relay queue and the block fill up separately. A payment can enter
an empty queue at level 0 and still have to wait for room in a block.
The [relay rules](src/node/RELAY.md) are local. Every validator checks
the [block's work requirements](src/transaction/WORK.md).

The wallet default and consensus minimum are **one atom per signed
payment**. Add a final fee to `pay`, `pay-offline`, `pay-funded`,
`fund`, `claim` or `refund`. For `renew-share`, use `fee 5` to bid five
atoms. Fees and work levels are public. An unusual bid can stand out.

### What gets relayed?

`relay STRAND BYTES [LEVEL]` asks the selected node for its current
minimum total bid and how many public entries it would evict. Give it
the **entire encoded transaction size**, including embedded proofs.
The default level is 0. A quote leaves the queue and wallet unchanged.

On an empty strand the node asks for one atom per started 16 KiB.

| Example size | Console command | Relay floor | Minimum bid including consensus |
|---|---|---:|---:|
| Measured 2 → 2 payment | `relay 2 15033` | 1 atom | 0.0001 XAD |
| 16,385-byte payment | `relay 2 16385` | 2 atoms | 0.0002 XAD |
| 409,804-byte batch | `relay 2 409804 2` | 26 atoms | 0.0064 XAD for 64 members |

The last two lengths are examples. For a batch, use the whole group's length,
the sum of its fees and the **lowest** of its 64 work levels.

**What happens to payment number 140?** 😅 Suppose a quiet strand has
139 public payments of 15,033 bytes each. All bid one atom at level 0.
That leaves 7,565 bytes in the 2 MiB base queue. Here comes another
15,033-byte payment with different inputs.

| Sender's bid | Work level | Result |
|---:|---:|---|
| 1 atom | 0 | Equal rate. The existing payments stay. |
| 2 atoms | 0 | A cheaper payment makes way. |
| 1 atom | 1 | Fits in the first extra 10%. Everyone stays. |

If several entries must go, the newcomer must beat **every** displaced
fee per byte. A conflicting spend cannot buy its way in. The node checks
the new payment before removing anything.

<details>
<summary>🌱 Public queues, private stems and the limits on each strand</summary>

The base of each queue is twice the strand's block baseline, clamped to
the range below. Each level adds 10% of that queue's base. For each
level, all payments at that level or lower must fit within its allowance.

| Queue | Base without work | Maximum size | Maximum entries |
|---|---:|---:|---:|
| Public | 2–28 MiB | 56 MiB | 28,672 |
| Private Dandelion++ stems | 2–4 MiB | 8 MiB | 4,096 |

A stem must meet the public price and fit in its own queue. It cannot
evict public payments or change a public quote while private. When the
stem becomes public, the node checks the price again. A losing stem
is dropped without announcement. Stems stay out of public inventories,
peer reputation comparisons and mining templates.

Each node sees its own queue. A node can reject a bid locally and still
accept that payment in a valid block. These limits bound queued bytes.
They cannot prevent repeated invalid submissions or guarantee inclusion.

[Relay policy](src/node/RELAY.md) · [Admission code](src/node/admission.rs) · [Tests](src/node/admission/tests.rs)

</details>

### What gets mined?

`work alice` shows Alice's setting. `work alice 2` selects level 2 for
new payments, including renewals and swaps. Reopening the wallet resets
the setting to 0. Alice signs the fee and stamp together. A miner cannot
raise either one.

Each strand takes the median of its last 100 full block sizes, using
the available history at startup, with a floor of **300,000 bytes**.
That's the block baseline. The sender needs enough work for the band
containing the payment's **last byte**. Count the master, ticket, slave
headers, coinbase and all other overhead before the payment bytes.

| Signed level | Block space through | At a 300,000-byte baseline | Expected SHAKE256 trials |
|---:|---:|---:|---:|
| 0 | 100% | 300,000 bytes | No search |
| 1 | 110% | 330,000 bytes | 8,192 |
| 2 | 120% | 360,000 bytes | 16,384 |
| 3 | 130% | 390,000 bytes | 32,768 |
| 5 | 150% | 450,000 bytes | 131,072 |
| 10 | 200% | 600,000 bytes | 4,194,304 |

Levels 1 through 10 require at least `12 + level` leading zero bits in
the stamp digest. Each step after level 1 doubles the expected work.
A larger median raises the byte limits. The standard block limit is
twice the baseline, capped at 32 MiB. Expansion leaves the subsidy intact.

Take three equally sized payments competing for a spot ending at byte
345,000 in this example. **Level 2 is required.**

| Fee | Level | What the local miner does |
|---:|---:|---|
| 100 atoms | 0 | Skips it. The fee cannot cover missing work. |
| 7 atoms | 2 | Picks it. Highest eligible fee per byte. |
| 3 atoms | 4 | Tries it later. Extra work confers no priority. |

For unequal sizes, 8 atoms for 8,000 bytes beats 10 atoms for 15,000
bytes when both qualify. Validators enforce work and fee bounds. Each
miner chooses among the bids it has seen.

Every five seconds, direct peers compare signed lists of public payments.
Equal rates use peer agreement, then public age and transaction ID. Four
votes from a panel of up to five peers can trigger a brief review of an
omitted payment. Review covers at most a quarter of the payment budget.

**One exception for crossing the horizon.** A block carrying just one
complete renewal batch and its coinbase can reach 2 MiB even at level 0.
Overhead must still fit the baseline. Every member's signed stamp is
checked. Mixed blocks follow the standard rules.

[All work levels and the wire format](src/transaction/WORK.md) · [Block packing](src/block/packing.rs) · [Fee ranking](src/node/templates.rs)

## Protocol

### ⛏️ Mining across eight strands

- 🎟️ **Mining tickets** commit to all eight tips, a fresh public key, a nonce, any proposed renewal groups and an optional checkpoint ID with its coverage count. The last three bits of the RandomX result select one of the eight strands, numbered 0 through 7. A winning miner signs the completed block with the ticket key.
- 🎩📋 **Master blocks** handle the paperwork. Each signed master lists its slave blocks in order, with their hashes, payment counts and key images.
- 📦🥵 **Slave blocks** do the heavy lifting. They carry the payments and proofs. The final slave carries the coinbase for the miner and any prover payout. A slave normally fits in 64 KiB including its header. A bigger transaction needs a slave to itself and must still fit the master.
- ⏱️ **Independent clocks** target one master every two minutes per strand. That's one every 15 seconds across all eight on average. The ticket must name the selected block's parent. The other seven strands can advance in the meantime.
- 🪙 **Optional Monero merge mining** lets one RandomX calculation count toward two independent targets. XAD has its own currency. Its wallet cannot send or receive XMR.

The console starts with mining off. The [ticket API](src/ticket.rs)
accepts an explicit nonce for each attempt. The [merge mining commands](src/app/mining.rs)
accept Monero template data supplied to the console.

### Rewards and payments

Each strand starts with a permanent, zero-issuance genesis. Its first 60
masters carry only rewards. This startup rule happens once.

| Schedule | Miner subsidy per master | XAD per day per strand at target | XAD per day across eight |
|---|---:|---:|---:|
| First 691,200 masters | 26.4000 XAD | 19,008 | 152,064 |
| Every master thereafter | 0.6000 XAD | 432 | 3,456 |

**Every master after genesis has one coinbase with 16 miner outputs.**
The table counts miner subsidies alone. Ordinary payments and change
leave the split unchanged. When a [checkpoint earns a reward](#who-gets-paid-for-a-proof),
the same coinbase adds a 17th output for the address in the proof.
The miner and prover can use the same wallet or different wallets.

The miner divides the subsidy **plus the validated fees** as evenly as
whole atoms allow. Five payments paying one atom each bring a 6,000-atom
tail reward to 6,005 atoms. The first five slots get 376 atoms each
and the other eleven get 375. Every node checks every slot.

Empty mempool? The miner gets 16 × 1.6500 XAD during the initial schedule
or 16 × 0.0375 XAD thereafter. A strand can keep going after a cut even
if nobody renews. All the miner needs for the payout is an address.

### 🕸️ How one strand confirms another

Suppose block B83 references A100, then C95 references B83. Both B83
and C95 confirm A100. A fork replacing A100 must also replace the blocks
that depend on it.
[Fork choice](src/node/choice.rs) compares work on the competing branches
and keeps the current tips on a tie.

For **maturity**, each distinct confirming master counts once, whatever
its difficulty. The funding master counts as one. Four later local
masters and five dependent masters on other strands bring it to ten.
The spending ticket must include those links in its history. The spending
master itself adds zero.

For outputs created in the **first master after rollover**, count from
the start of the new period.

| Output | Confirmations | Earliest spend with local blocks alone | Earliest spend with side confirmations |
|---|---:|---|---|
| Renewal receipt | 10 | Master 11 | Master 2 with 9 side confirmations |
| Miner reward | 60 | Master 61 | Master 2 with 59 side confirmations |

The same 10-confirmation rule applies to other current payments and
change. All 16 ring members must qualify. Old inputs used in a renewal
batch still need 10 **local** confirmations for payments or 60 for rewards.
`sides STRAND HEIGHT` previews eligibility at the current tips. A fork
can change the answer. See [confirmation counting](src/node/MATURITY.md).

## ZeroSync across eight strands

**One receipt covers all eight tips.** Run `./zerosync/run.sh demo` to
watch two local nodes verify a genesis checkpoint and its successor.
The first settles for zero. The second covers one new master and pays
one atom to the prover. Both nodes check the same payout.

1. **RandomX selects a strand.** The ticket references all eight tips.
   Each node checks the ticket, signed master, slave blocks and payments.
2. **SHA-256d links checkpoints.** The prover captures the eight tip IDs,
   heights and period seals, combines their fingerprint with the payout
   address and mines a header linked to the previous checkpoint.
3. **The recursive proof covers the headers.** The receiver checks the
   receipt, then matches the final tips and their dependencies against
   its own validated history. A node needs the corresponding blocks to
   check a receipt that advances beyond genesis.

### Where does the receipt live?

**One proof covers all eight strands.** The first reference to a new
checkpoint ID on each strand attaches the full receipt to the
[signed master](src/block.rs). The saved successor receipt is 280,460
bytes. If all eight strands first reference it, they can store eight
copies. Only the assigned strand pays.

On reuse, the [ticket](src/ticket.rs) carries the 32-byte ID and the
8-byte coverage count. The master writes a four-byte zero attachment
length. The [ledger](src/ledger/mod.rs) resolves the ID from the previous
receipt on that strand. The [boundary](src/ledger/boundary.rs) preserves
the current and settled receipts across a cut. These bytes count toward
block weight and are separate from the size of Alice's payment.

### What happens at a cut?

The default network uses version 3 receipts (`XADpkt03`). Each receipt
records eight period seals. Difficulty adjusts every 16 checkpoints.
A running node can carry its 320-bit SHA-256d work total through a cut,
even as retained RandomX work falls.

On an empty node, [`zerosync sync`](src/network/zerosync/bootstrap.rs)
compares the settled receipts available from direct peers by verified
cumulative SHA-256d work. The node replays all eight retained strands,
matches the receipt's tips and period seals, and checks the paying master
and subsequent blocks before installing the result. A pending proof
cannot authorize a cut. Only validated RandomX work counts toward
[native fork choice](src/node/choice.rs).

**Checkpoint and backup serve different purposes.** A receipt cannot
restore balances, reconstruct discarded masters or verify their RandomX
tickets. Use `save NAME` to store the native snapshot and validation pins.
After a cut, [ZeroSync bootstrap](zerosync/PAID.md#fresh-node-bootstrap)
assumes the strongest available settled checkpoint represents honest
history. A node isolated from honest peers cannot establish that from the
receipt alone. Ordinary `sync ID` still requires a known boundary.

### How long does it take?

**Median sync time was 2.25 seconds for eight masters, one per strand.**
Five fresh nodes each used one local peer and a warm RandomX engine. The receipt
covered the first master on strand 0. Strand 1 paid the prover one atom,
then the remaining six strands each added one master.

The [version 3 benchmark](examples/zerosync.rs) also timed the one-master
history before the successor settled. Its snapshot used 285,787 bytes plus 512 bytes
for the validation pins.

| One-master operation | Time | Sample |
|---|---:|---|
| Capture all eight tips for proving | 354 µs | Median of 101 runs |
| Encode the native snapshot in RAM | 8.63 ms | Median of 101 runs |
| Restore and validate the snapshot | 283 ms | Single run |
| Import and verify the successor receipt | 33.3 ms | Single run |

Run `./zerosync/run.sh timings` to repeat these measurements.
The timers exclude mining and [proof generation](zerosync/PAID.md#timing-and-limits).
This short history measures startup before the first cut. A post-cut
node still has to replay every retained master and its slaves.

### Who gets paid for a proof?

Under the default [consensus rules](zerosync/PAID.md), a proof
earns its beneficiary **one atom per newly covered master** across all
eight strands. A single proof covering the first 691,200 masters on
each strand would pay **552.96 XAD**. Genesis and repeated references
earn nothing. SHA-256d difficulty affects checkpoint work only.

For competing proofs extending the same settled checkpoint, nodes prefer
the one covering more new masters. An already mined ticket can still
settle the smaller proof first. Only the assigned strand pays, once.
RandomX mining continues without a proof. Miners keep their full
subsidy and fees in 16 outputs. A positive prover payment adds a 17th.

A miner may omit a proof. When a master settles one, nodes reject
an incorrect amount or destination. Relay credit breaks ties in public
mempool similarity and never changes the payment.

[ZeroSync setup, console commands and independent header checks](zerosync/README.md)

## When outputs expire

✂️ A month on one strand is **21,600 masters**. A period lasts 16 such
months, or **345,600 masters**. Each new period starts a fresh set of
outputs. The previous period's outputs can cross the horizon only in
renewal batches.

When the strand has 32 months of retained history, it discards the older
16. The surviving half already counts toward the next cut.

| Months since launch | Block at the cut | Oldest surviving block | Next block |
|---:|---:|---:|---:|
| 32 | 691,200 | 345,601 | 1 |
| 48 | 345,600 | 1 | 345,601 |
| 64 | 691,200 | 345,601 | 1 |

The last two rows repeat. The native ledger needs no running count of cuts.
Each payment signs the ID of the last master before its period. That
distinguishes two blocks numbered 1. Only the first starts the high
subsidy schedule. The local relay clock keeps advancing through cuts.

### Renewing a balance

♻️ Say Alice mined an output in month 3 and left it untouched for the
rest of the first period. From block 345,601 through 691,200 she can
renew it to herself or pay Bob. **The batch must confirm by the cut.**
If the output is still there when its history goes, so does the money.
An archive cannot bring it back.

Each renewal sends the entire converted value of **one** old output,
less its fee, to **one** address on the same strand. There is no change
output. If the converted value is 1.0000 XAD and Alice bids five atoms,
Bob receives 0.9995 XAD.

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

A complete group needs **64 submissions**, arranged in four rings of
16, one candidate per month in each ring. The wallet groups rewards,
first outputs of two-output splits and other unlocked receipts separately.
A missing submission, a spent source or an invalid share can prevent
completion. One atom alone cannot cover the fee and leave a receipt.
A candidate in `coins` is no promise of renewal.

**Who learns what, and when?** The lid signs the ordered prefix, the
latest strand parent and the next required difficulty. Its sender
releases the last masked share only after verifying a winning ticket
that commits to that batch. The recipient can stay offline. The wallet
checks the exact ticket even if its node prefers a different ZeroSync
receipt. The node checks the proof and its payment when validating the
block.

This depends on an independent lid sender who keeps the share private.
A collector that obtains all 64 ordinary shares separately or controls
the last sender can compute the total early. Public rewards can also
give it away. Once disclosed, a total stays known even if a block is
withheld or replaced.

The block publishes the gross total, fees and spent set. It omits
individual shares. Knowing 63 gross amounts and the total reveals
the last amount. See the [renewal notes](src/transaction/RENEWALS.md)
for the protocol, compatibility and privacy limits.

### Checking live supply after a cut

🔍 **How much XAD do the public pools hold?** `supply 2 live`
rebuilds that figure from the retained masters, even after local slave
pruning. The two public pools hold the previous and current periods'
balances. A renewal debits the old pool and credits the new one by the
same gross amount. The fee goes to the miner out of that amount. Counting
it again as issuance would create money.

```text
live backing = retained subsidies
             + gross renewals imported from discarded history
             − reduction at the retained cut
```

Renewals between two periods still in view cancel out. At a cut, the
unspent old balance expires. Each strand caps live backing at
**18,446,744.0737 XAD** and reserves **207,360.0000 XAD** for the next
345,600 tail subsidies. The default network includes prover payments in
retained subsidies and reserves an additional **1,935.3600 XAD** for a
maximum-span proof. If expiry frees too little room, a proportional
reduction applies to surviving outputs, including renewed ones. Each
output rounds down to whole atoms. Live backing includes immature funds
and can include rounding residue.

**Can a brand-new node check everything from that number?** It can
reconstruct the public balance and check how much prior backing the
imports required. The opening balance depends on the sealed parent,
master 345,600 at the first cut. A known parent ID can authenticate it
directly. A fresh node can also use [ZeroSync bootstrap](zerosync/PAID.md#fresh-node-bootstrap)
under the assumption that the strongest available settlement is honest.

[Integer pool rules](src/ledger/pools.rs) · [Derivation, bounded numbering and replay tests](src/ledger/LIVE_SUPPLY.md)

### 💾 Keeping fewer slave blocks

A consensus cut expires money. Local pruning discards already verified
bodies while keeping the masters and records needed for later spending
and wallet scans. It leaves balances and deadlines alone.

| Command | What it does |
|---|---|
| `window all 720` | Keep about a day of bodies per strand at the target rate. **Prunes older bodies immediately.** |
| `storage 2` | Count retained masters, local slaves and pruned slaves. |
| `window 2 full` | Keep future bodies on strand 2. Previously pruned bodies remain absent. |
| `refill 2 HEIGHT` | Restore available bodies inside a widened window. |
| `audit 2` | Recheck retained proofs. Missing bodies must be available from a connected peer. |

New blocks require full bodies. [Local validation pins](src/ledger/storage.rs)
bind pruned records to the sender work and swap balance rules in effect
when the node checked them. An independent audit needs the original
proofs and enough history to check the relevant dependencies.

### Wallets and swaps

Two funded wallets can use `offer`, `accept`, `fund` and `claim` to trade
between strands. Each leg needs at least two atoms. A funding retry with
no fee argument reuses the saved signed bid. The [wallet](src/wallet/swap.rs)
requires the settlement fee to leave a positive receipt. The [consensus
range proof](src/transaction/fail_stop/funding/compact.rs) includes zero.

**The chain records encrypted amounts.** Both counterparties can open
the lock. A claim or refund adds one 96-byte BLS12-381 point
to its range proof so nodes can check `locked amount = new credit + fee`.
The fee, lock ID, deadline and shared condition are public. A claim
also reveals the preimage. Privacy of the combined proofs remains
experimental.

**Watch both clocks.** Each leg has its own refund height. A claim or
`refund` must confirm in the lock's funding period. The wallet requires
a 20-master refund margin before rollover. An unsettled lock cannot
join a renewal batch. Delays and reorganizations can interfere with
recovery. The shared condition links the two legs publicly.
There is no background watcher.

<details>
<summary>🔐 Wallet files, snapshots and recovery</summary>

Keep `.xad-expiry/` in the build checkout private. The wallet stages
encrypted data in `.pending` before replacing `.current` and keeps one
`.previous` backup. An interrupted save can leave a staging file that
blocks another save. Preserve all three files. A backup can lack recent
swap state.

A vault holds up to 4,096 swap sessions within a 16 MiB limit. Existing
sessions remain available for recovery when the session limit blocks
new offers.

[Wallet storage](src/wallet/vault.rs) · [Swap conditions](src/wallet/swap.rs)

</details>

## Security disclaimer

XAD is a research project. Its cryptography, parameters and combined
privacy properties have not been independently audited.

### Ring privacy

💍 **Are all 16 ring members equally likely?** The ledger can give clues.
The wallet selects decoys locally, starting afresh in each period.
Once the first reward of month 16 reaches 60 local confirmations,
a ring must draw from 16 distinct months. Old rings keep that rule at
rollover. Even a two-input payment cannot mix rings from opposite sides
of the horizon.

Public rewards, fees, tight amount bounds and overlapping rings can
narrow the choices. In a full renewal batch, all 16 candidates in each
of four rings have spent. Which old output funded which new one can
still be uncertain. The strength of that privacy remains unproved.

[Ring checks](src/protocol.rs) · [Wallet decoy selection](src/select.rs)

### Payment proofs

> **TL;DR — Ordinary payments, renewals, swap claims and refunds all
> have an independent BLS12-381 balance check.** Knowing the scalar `h`
> in Curve41417's `H = hG` leaves those equations unchanged. A lock of
> 10,000 atoms settled with a fee of 5 must produce **exactly 9,995 atoms**.
> A blanket guarantee against hidden inflation under total cryptographic
> failure remains unproved.

The [mempool](src/node/admission.rs) and [full block validator](src/block.rs)
both [verify the embedded proofs](src/transaction.rs). The receiving
[wallet](src/output.rs) checks that the amount it opens matches the
output's independent binding and bounds.

| Check | What it covers |
|---|---|
| [CLSAG on Curve41417](src/crypto/clsag.rs) | Authorization within the ring. Key images let nodes reject repeated spends. |
| [Commitments and Bulletproofs+](src/crypto/range.rs) | The committed amounts balance with the public fee and the values lie within range. |
| [Ordinary payments](src/transaction/fail_stop/funding/compact.rs) | The compact proof links selected ledger credits to one-use serials and checks that their sum equals outputs plus fee. This includes funding a swap lock. |
| [Renewals](src/transaction/renewal.rs) | Validators check all 64 members, round down each amount subject to a reduction, and match new credits plus fees to the old pool debit. |
| [Swap settlement](src/transaction/fail_stop/funding/compact.rs) | A claim or refund consumes a named lock once. Two pairing equations match the new credit plus fee to the retained lock binding. The output also needs a range proof. |
| [Public accounting](src/ledger/pools.rs) | Integer checks reject overdrafts. Only the scheduled miner subsidy and eligible prover reward add issuance. Fees come from existing funds. |

**What is exact?** In the [independent binding](src/transaction/fail_stop/funding.rs),
the masks cancel when comparing amounts. The [pairing verifier](src/transaction/fail_stop/algebra.rs)
checks each equation separately. With valid parameters, correct group
arithmetic and amounts bounded against wraparound, even a one-atom
difference fails the balance equality. The [v6 argument](src/transaction/fail_stop/FUNDING.md#exact-scope-and-privacy)
covers the older detached proof. Establishing that every accepted v10
compact proof implies those balance and range conditions is a separate step.

**At a cutoff**, a running node [reconciles the pools](src/ledger/live.rs)
before discarding history. A fresh [ZeroSync node](#what-happens-at-a-cut)
replays the retained blocks from a sealed boundary. The checkpoint
does not recheck payment proofs in discarded slaves.

<details>
<summary>🔎 Optional detached checks</summary>

`pay` always includes the mandatory proof. For supported payments, an
extra [detached proof](src/transaction/fail_stop/FUNDING.md) is available.
Try the following with both wallets open and Alice funded on strand 0.

```text
funding relay
pay-funded alice bob 0 600 1
funded bob 0
```

Run `funded bob 0` again after confirmation to see locally checked,
unspent receipts. A private single-use invoice from `invoice bob` can
replace Bob's wallet name. `funding miner` advertises verification.
`funding off` clears the optional cache and disables its relay. Peers
carrying the extra proof can see the opt-in. The setting leaves block
validation unchanged.

For relay size estimates, measure the serialized payment and its
optional detached proof separately.

</details>

### 🕵️ What can slip through?

The [funding trail](src/ledger/trail/mod.rs) checks whether distinct
sources exist and whether they can cover public withdrawals. If two
payments each need the same single eligible output, the node rejects
the pair. These checks use existing records and add no payment bytes.

Now imagine the amount bindings have failed. A payment has 100 atoms
available after fees. Two people each see a receipt for 75. Each can
imagine the other got 25. Together they have claims for 150, but neither
can see the other receipt. This illustrates the limits of separate
observations. It does not show how to construct a valid proof for those
claims. A clean wallet scan cannot rule out hidden inflation.

<details>
<summary>How far can separate observations take you?</summary>

In a simplified model, each of `k` recipients knows only the shared
net budget `B` and their own receipts. If zero receipts are possible,
each could see `B` and assume everyone else got zero. The largest
excess consistent with those separate views is `(k − 1) × B`.
The [integer tests](src/ledger/trail/tests.rs) check two views of a
100-atom budget. This bound covers one hypothetical split. It gives
no bound on repeated sales or on what the v10 proof system accepts.

</details>

The [wallet scanner](src/wallet/scan.rs) runs automatically for open
wallets when the ledger changes. Private receipts and warnings stay local.

| Command | What it checks |
|---|---|
| `supply 2` | Retained subsidies, live balances and losses at the latest cut. |
| `trail 2` | Shared funding and distinct sources across retained payments. |
| `spend-pool 2` | Spendable ceilings after allowing for maturity locks. |
| `scan-for-scammers alice 2` | Alice's confirmed spending and receipt backing. |
| `sale-bound 0 2 0.6XAD` | Bounds gross sales on strand 0 to two independent buyers at a minimum of 0.6 XAD per sale. This includes legitimate payments and assumes one buyer per sale and a scan at every height. |

### Reporting a verified failure

The [safety verifier](src/safety.rs) accepts two kinds of evidence.

- A confirmed input used an output's key image even though the output was excluded from its possible sources. `prove-exclusion alice 2` searches retained history for such a contradiction.
- A proof that someone knows the discrete logarithm of the fixed amount generator H. This signals a failure of a cryptographic assumption. It cannot establish that inflation occurred.

**Sharing an exclusion proof publicly links the output to its key
image.** The wallet never broadcasts it automatically. Spending with a
copied key can look legitimate. A scan warning alone cannot identify a
thief or halt a node.

`report-proof HEX` submits evidence. Each connected simulated peer checks
it independently. A peer missing the relevant history may be unable to
confirm it. A node that verifies the proof halts payment relay, block
assembly and tip changes on **all eight strands**, then forwards the
evidence. Inspection and audits remain available. `status` shows the
proof. A snapshot saved after a halt retains it for verification on restore.

### Reproduce the checks

With dependencies cached, run the suite locally. This includes the
[four ordinary payments](#transaction-sizes) and skips the detached
proof benchmark and parameter generator.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --all-targets --all-features -- \
  --include-ignored --skip benchmark --skip generate_radix_parameters --test-threads=2
```

The [relay tests](src/node/admission/tests.rs) use real signed payments
and reserve bytes to simulate a full queue. The [block tests](src/block/packing/tests.rs)
check the last byte of each payment. The [settlement checks](src/transaction/tests.rs)
change the lock binding by one atom in either direction while keeping the
signed claim or refund intact. The [two-wallet tests](src/wallet/swap/settlement_tests.rs)
simulate ticket hashes and cover both claims and a timeout refund. One
starts at synthetic cutoff seals with immediate pruning. The other starts
at genesis and restores both full and pruned snapshots.
The [renewal tests](src/transaction/renewal/tests.rs)
use a synthetic period boundary and a simulated ticket hash to exercise
signed batches, pruning and rollover. These checks do not simulate eight
live strands mining through years of history.

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
