# XAD — yacc (yet another crypto currency)

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

**Eight proof-of-work strands. One wallet. A local network you can run in a single process.**

XAD is an experimental cryptocurrency written in Rust. Each strand keeps its
own history. Mining tickets link the eight histories, and the wallet can
exchange funds between them. The console runs all peers locally and opens
no network sockets.

[Build and run](#build-and-run) · [First session](#first-session) · [Protocol](#protocol) · [Optional proof](#optional-proof-for-an-individual-payment) · [Benchmarks](#optional-proof-benchmarks) · [Security disclaimer](#security-disclaimer) · [Monero donations](#monero-donations)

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
- 🔎 **Optional conservation proofs** let a recipient check that a confidential payment balanced exactly. [A valid deposit proof can still accompany counterfeit funds](#what-an-exchange-could-miss).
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

**Version 6 lets a sender prove that the current payment conserves value.**
The sender can attach a proof when spending an ordinary receipt even if
the previous sender provided none. Both kinds of payment share the same
ledger on each strand, the same public integer pools and the same spent
index. Amounts remain confidential and CLSAG still authorizes each input
in a ring of 16.

The verifier checks that each input selects a distinct ring source and
that its one-use serial matches that source. It then checks a precise
equality in atoms, including any scheduled reduction at a history cutoff.

```text
sum of converted input amounts = sum of output amounts + fee
```

The [algebraic argument](src/transaction/fail_stop/FUNDING.md) applies to
the independently bound amounts even if the prover has unlimited computing
power and knows the scalar of the ordinary amount generator H. It assumes
fixed, validated ledger records, checked parameters and correct group,
pairing and integer arithmetic. The proof does not identify the CLSAG
signer or establish ownership. The construction is experimental and
unaudited.

#### What an exchange could miss

Suppose an earlier transfer created unbacked XAD worth **$1 million**
and escaped detection. The holder could deposit that XAD at an exchange
and supply a **valid proof**. The deposit can move exactly the amount
recorded in the earlier outputs, accounting for fees, without creating
another atom. An exchange that credits the deposit solely on that proof
could let the holder cash out counterfeit funds.

Even a node with **every slave block** can be missing the earlier proof.
The blocks contain the payments. Senders choose whether to supply the
extra evidence separately. Without it, validators check that the serial
has not been used before, but cannot independently establish that it
matches the source. A missing or invalid proof alone establishes neither
inflation nor theft.

To extend the argument back to issuance, every validator would have to
check each reward against the issuance and fee rules and enforce conservation
on every transfer from genesis, including renewals and swap settlements.
The current protocol leaves verification optional. The proof builder
supports ordinary payments with up to 16 inputs and one or two outputs.

#### Trying it locally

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
Those coins are included in the ordinary balance. Peers that carry the
proof can see that the sender opted in. The proof stays outside blocks
and adds no bytes to the on-chain payment.

**Development format change.** Version 6 uses shorter ring references,
a 48-byte debit key on each ordinary output and reward, and a 48-byte
serial with a 64-byte possession proof on each ordinary input. The
bootstrap one-input, one-output payment is 3,456 bytes. The large
conservation proof stays off chain. All nodes need the new format, even
with verification off. Keep earlier histories, invoices, addresses and
saved swap sessions separate.

### Optional proof benchmarks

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
Single-output transfers pay zero fees. Two-output payments pay one atom.
At height 61 the two-input case measures an individual payment only.
The block must use all 16 mature rewards for 16 separate payments.
The test confirms those ordinary payments without attachments and uses
their mature outputs for the private cases. Later expiry conversions
can require larger proofs.

Reproduce the measurements from the repository root with the following
command. The test uses simulated ticket work and runs only on request.

```sh
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --release --locked --lib benchmark_optional_funding -- --ignored --nocapture
```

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
