# XAD — yacc (yet another crypto currency)

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

**Eight proof-of-work strands. One wallet. A local network you can run in a single process.**

XAD is an experimental cryptocurrency written in Rust. Each strand keeps its
own history. Mining tickets link the eight histories, and the wallet can
exchange funds between them. The console runs all peers locally and opens
no network sockets.

[Build and run](#build-and-run) · [First session](#first-session) · [Protocol](#protocol) · [Security disclaimer](#security-disclaimer) · [Monero donations](#monero-donations)

## ⛏️ Mining across eight strands

- 🎟️ **Mining tickets** reference all eight tips. The RandomX result selects the strand to extend.
- 🎩📋 **Master blocks** handle the paperwork. Each signed master lists its slave blocks in order, recording each block’s hash, ordinary payment count and key images.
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
- ✂️ **Rolling history** discards the oldest 16 months when a strand reaches 32 months of retained history.
- ♻️ **Wallet renewal** moves funds into newer outputs before the old ones expire.
- 💾 **Local pruning** lets each node choose how many recent payment bodies to keep.

> **Development use only.** The protocol and wallet are experimental and
> unaudited. Use disposable data. Every payment publishes its input subtotal
> from the previous period. Even a zero subtotal can reveal the real input.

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
git clone https://github.com/slave-blocker/xad.git
cd xad
cargo build --release --locked
./target/release/xad status
./target/release/xad shell
```

The first build downloads the Rust dependencies listed in [Cargo.lock](Cargo.lock).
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
Round 1   qualifying peers 0   reserved payments 0
XAD dev   node 1   peers [0]   mining off
```

The two nodes are connected. Both public mempools are empty, so there are
no payments to compare. `tick 5000` advances the simulation by five seconds.
All eight heights stay at zero until a node accepts a valid block.

Next, compare the reward on strand 2 before and after the first history cut.
You can inspect the schedule without mining 691,200 blocks.

```text
scale 2
scale 2 691201
supply 2
storage 2
quit
```

The first two commands show subsidies of **26.4 XAD** and **0.6 XAD**.
The last two reports describe the actual, still empty strand. Run
`./target/release/xad help` for the full command list.

## Protocol

### How one strand confirms another

Suppose block B83 references A100, and C95 then references B83. A history
that replaces A100 must also replace B83, C95 and their descendants.
The node compares compatible histories by cumulative work, counting each
master once. Equal work leaves the current tips in place.

See [mining tickets](src/ticket.rs), [fork choice](src/node/choice.rs)
and [Monero merge mining](src/ticket/monero.rs).

### Rewards and ordinary payments

Each strand starts at height 0 with zero issuance. The final slave block
of each master contains the coinbase. The miner receives the subsidy and
validated fees. One XAD equals 10¹² atoms.

| Master height on a strand | Subsidy | Coinbase outputs | Minimum ordinary payments |
| --- | ---: | ---: | ---: |
| 1–60 | 26.4 XAD | 16 × 1.65 XAD | 0 |
| 61–691,200 | 26.4 XAD | 1 | 16 |
| 691,201 onward | 0.6 XAD | 1 | 16 |

Rewards mature after 60 blocks. At height 61, the 16 outputs from height 1
are the only mature rewards. They must fund 16 separate payments. If the
public mempool is short, the miner needs enough eligible wallet outputs to
fill the remaining slots with genuine self-transfers.

See [protocol constants](src/protocol.rs) and [block assembly](src/block.rs).

### Payment selection and storage

Every five seconds, direct peers compare signed lists of public payments.
A payment reported by at least four of five selected peers can earn priority.
The miner reserves up to a quarter of the payment space for the oldest
qualifying payments and fills the remainder by fee per byte.

The node packs payments into slave blocks of up to 64 KiB including the
header. A larger payment must fit alone under the master weight limit.
Each node chooses how many recent slave bodies to store.

| Console command | Effect |
| --- | --- |
| `window all 720` | Keep about one day of payment bodies per strand at the target rate. Older bodies are pruned immediately. |
| `storage 2` | Inspect retained masters and local or pruned bodies on strand 2. |
| `window 2 full` | Keep future bodies on strand 2. Previously pruned bodies stay absent. |
| `audit 2` | Recheck the retained history. Missing bodies must be available from a connected peer. |

Local pruning leaves consensus expiry unchanged. See [packing](src/block/packing.rs)
and [ledger storage](src/ledger/storage.rs).

Older snapshots with pruned payment bodies lack the records needed to
replay the funding checks. Rebuild those snapshots from full blocks.

### When outputs expire

Each strand counts a month as 21,600 master blocks. At the first cut it
drops the oldest 345,600 heights. Each later cut removes another 345,600.
After the cut, unspent outputs from the discarded history are gone.

| Month | Cutoff height | First surviving height |
| ---: | ---: | ---: |
| 32 | 691,200 | 345,601 |
| 48 | 1,036,800 | 691,201 |
| 64 | 1,382,400 | 1,036,801 |

For a funded development wallet, `coins alice 2` shows expiry heights.
`renew alice 2 5` sends up to 16 qualifying inputs back to Alice, less a
five-atom fee. To survive the first cut, the renewal must confirm between
heights 345,601 and 691,200 inclusive. Allow time for inclusion and reorganizations.

The [public pools](src/ledger/pools.rs) reserve room for the next period's
subsidies. If too little value expires at a cutoff, all surviving outputs
share a proportional reduction, including renewed outputs.

### Wallets and swaps

The console reads `XAD_WALLET_PASSWORD` from its process environment.
Use a disposable password for local experiments. Keep it out of shell
history and source files. Wallet revisions and snapshots live under
`.xad-expiry/` in the build checkout. Keep that directory private.

Two funded wallets can use `offer`, `accept`, `fund` and `claim` to exchange
funds across strands. Each leg has its own refund height. Monitor both
strands through settlement. The console has no background watcher, and
delays or reorganizations can interfere with recovery. The shared swap
condition links the legs publicly.

See [wallet storage](src/wallet/vault.rs) and [swap conditions](src/wallet/swap.rs).

## Security disclaimer

XAD is experimental and unaudited. It uses [Curve41417](src/crypto/curve.rs),
an Edwards curve over the prime field of order 2⁴¹⁴ − 17. The 414-bit field
size describes the arithmetic. It does not establish a security level for XAD.

### Ring privacy

XAD uses commitments to hide individual payment amounts while publishing
[pool balances](src/ledger/pools.rs) and each transaction’s [input subtotal
from the previous period](src/transaction/expiry.rs). Anyone can verify
these public amounts.

Suppose Alice uses a single previous-period input worth 10 XAD and pays
a public fee of 0.1 XAD. With one output, anyone can infer its encrypted
amount of 9.9 XAD. With a payment and a change output, those figures alone
reveal only their combined value. This inference requires no polynomial check.

Once enough history exists, the [wallet](src/select.rs) selects each of the
16 ring members from a different month. The real input stays hidden only
if multiple candidates remain plausible given the public amounts and the
other transactions on the ledger.

When different transactions reference some of the same outputs, their
rings overlap. Transaction volume and overlap alone cannot guarantee
privacy. Even a previous-period subtotal of zero can leave only one
plausible input.

### What transaction validation assumes

An amount commitment hides a value while binding the sender to that value.
[Transaction validation](src/transaction.rs) checks that committed inputs
balance outputs and fees, verifies spend authorization and checks range
proofs. Preventing unauthorized issuance depends on these cryptographic
assumptions, the consensus rules and their correct implementation.

### Optional proof for an individual payment

A wallet can receive an ordinary payment with no proof and later spend it
with a [detached conservation proof](src/transaction/fail_stop/FUNDING.md).
No earlier attachments or special mining rewards are needed. All payments
use the same ledger, CLSAG rings, public pools and spent-image index.

The following console example assumes open wallets and mature funds on
strand 0. The fee and amount are in atoms.

```text
funding relay
funding
pay-funded Alice Bob 0 600 1
funded Bob 0
```

Use `pay` for an ordinary payment. The recipient can also generate a
private offline invoice with `invoice Bob` and give its hex to Alice in
place of the wallet name. Use `funding miner` for a miner advertising
verification, or `funding off` to skip extras. After confirmation,
`funded` lists receipts whose **creating payment** was locally checked.
Those coins are included in the ordinary balance. Earlier payments remain
outside the claim. Missing or invalid evidence does not establish inflation.

For a fixed ledger and transaction, the algebraic proof selects a distinct
source for each debit and checks exact integer conservation, even for an
unbounded prover. All ordinary spends carry a one-use serial. Only the
optional proof checks that the serial matches the selected source. An
unchecked payment can violate that link. A later check cannot establish
that earlier transfers were sound. See the [argument and limitations](src/transaction/fail_stop/FUNDING.md).

**Development format change.** Version 6 uses shorter ring references,
a 48-byte debit key on each ordinary output and reward, and a 48-byte
serial with a 64-byte possession proof on each ordinary input. The
bootstrap one-input, one-output payment is 3,456 bytes. The large
conservation proof stays off chain. All nodes need the new format, even
with verification off. Keep earlier histories, invoices, addresses and
saved swap sessions separate.

### If amount commitments lose all binding

The [public pools](src/ledger/pools.rs) could still balance while confidential
claims exceed the value available to pay them. This is **hidden inflation**.

The node checks the [funding trail](src/ledger/trail/mod.rs) across retained
masters. It rejects payments when the rings cannot supply distinct inputs
or the possible sources cannot cover the public withdrawals. For example,
if a single input can supply only 20 or 30 atoms, a previous-period debit
of exactly 25 atoms is impossible. The [polynomial checks](src/ledger/trail/support.rs)
find gaps like this using existing transaction fields.

The [wallet scanner](src/wallet/scan.rs) also checks its own receipts.
Suppose two buyers each see 19.8 XAD and the only possible source holds
26.4 XAD. Each buyer can account for their own receipt by assuming the
other buyer got 6.6 XAD. Together the receipts exceed the backing by
13.2 XAD, but neither buyer sees both amounts.

> **Detection is not guaranteed.** A clean scan cannot rule out hidden
> inflation. A discrepancy can remain undetected indefinitely if the
> private receipts never lead to a visible contradiction. A warning alone
> cannot establish the cause or identify who was responsible.

The [console](src/app/mod.rs) runs the wallet checks automatically for open
wallets. Private receipts and wallet warnings stay local. The node enforces
the public checks even when no wallet is open.

| Console command | What it checks |
| --- | --- |
| `trail 2` | Replays funding across retained payments on strand 2 and reports how often the calculation had to widen the range of possible totals. |
| `spend-pool 2` | Shows how much backing could be spent in each period after allowing for funds that have yet to mature. |
| `scan-for-scammers alice 2` | Reviews confirmed spending and payment backing for the open wallet `alice` on strand 2. |
| `sale-bound 0 2 0.6XAD` | Bounds gross sales of at least 0.6 XAD to two independent buyers on strand 0, assuming one buyer per sale and a scan at every height. The total includes legitimate payments. |

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
