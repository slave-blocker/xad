# XAD — yacc (yet another crypto currency)

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

**XAD is a Monero-inspired node and wallet written in Rust.** Every node
follows eight parallel blockchains called *strands*. You can run several
nodes, connect them, mine blocks and send payments in one local process.
The console opens no network sockets.

- 📨 **Pay an offline recipient.** Each input puts the real source in a ring with 15 decoys. The recipient scans for the payment later.
- ⛏️ **Mine across eight strands.** The last three bits of a successful RandomX ticket select the strand. Each strand targets one master block every two minutes.
- ✂️ **Renew before expiry.** Each strand periodically discards old blocks. Move an old balance forward on your own or join a group of 64.
- 🧮 **Check the supply.** Nodes account for public pools in whole atoms while ordinary payment amounts stay encrypted.

[Run XAD](#build-and-run) · [Payment sizes](#transaction-sizes) · [Node and wallet guide](GUIDE.md) · [Benchmarks](BENCHMARKS.md) · [Security limits](#security-disclaimer)

> [!WARNING]
> **Experimental and unaudited.** Use disposable wallets and a fresh local
> chain. The default v14 node rejects older payments. Keep old snapshots,
> validation pins, payment bodies and wallets with pending swaps separate.
> Use the same version on every node in a test network.

## Build and run

Use 64-bit Linux, [Rust 1.88 or newer](https://rustup.rs/) and RandomX.
On x86-64 Ubuntu 24.04 or Linux Mint 22, install the system dependencies
with `sudo apt install git build-essential librandomx-dev`.

From the repository root, build the default v14 console. If the
[locked dependencies](Cargo.lock) are already cached, you can add
`--offline` to the build command.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo build --release --locked
./target/release/xad shell
```

At the `xad>` prompt, try a first session without a wallet. Mining starts
off. These commands inspect the chain and preview fees without spending funds.

```text
status
relay 2 16039
relay 2 20103
supply all
supply 2 live
quit
```

`status` shows strands 0 through 7. On an empty queue, the two relay
quotes on strand 2 should be **one atom** and **two atoms**. `supply all`
replays the eight ledgers and totals their public backing. The last query
rebuilds strand 2’s [public balance](GUIDE.md#checking-live-supply-after-a-cut).

## What keeps the supply in check?

Each ordinary debit has a one-use serial. The payment proof ties it to a
ring member and checks that the inputs cover the outputs and fee exactly.
Each strand then tracks just two public balances, one for each live period.
A renewal debits the older pool and credits the newer one.

The eight strands together have a **147,573,952.5896 XAD** ceiling on live
backing. Expiry and reductions make room for ongoing issuance. There is
no lifetime issuance cap. A bad proposal is rejected. A node that finds
a contradiction in its accepted accounts halts and alerts its peers.
The [conservation argument](src/ledger/CONSERVATION.md) explains the
checks and their assumptions.

The [illustrated report](research/serial-conservation/XAD-Serial-Conservation.pdf)
and [reproducible Lean proofs](research/serial-conservation/README.md)
show why outstanding credits stay within public backing when the monetary
equations hold. They also show what public totals alone can establish.

## Transaction sizes

**A 1 XAD payment and a 1,000 XAD payment can both take exactly 20,103 bytes.**
In the [month-eight test](BENCHMARKS.md#same-size-payments-in-month-eight),
both spend two inputs and create two outputs. One returns a single atom
in change and the other returns a full XAD.

Each plain payment has a fixed signed length for its input and output
counts. Count change as an output. The figures include every mandatory
proof and signature.

| Inputs → outputs | v12 bytes | **v14 bytes (default)** | v15 bytes (experimental) | Empty-queue bid |
|---|---:|---:|---:|---:|
| 1 → 1 | 11,395 | **11,224** | 10,414 | 1 atom |
| 1 → 2 | 16,240 | **16,039** | 14,658 | 1 atom |
| 2 → 1 | 15,572 | **15,287** | 14,477 | 1 atom |
| 2 → 2 | 20,417 | **20,103** | 18,720 | 2 atoms |

**v14 saves 314 bytes** on a two-input, two-output payment compared
with v12. It packs the ring references, proof points and signatures
more tightly and needs no padding. The [wallet test](BENCHMARKS.md#same-inputs-and-change)
checks which receipts were spent and how much change came back.
[See the byte breakdown](GUIDE.md#where-the-savings-come-from).

### Experimental v15

The opt-in build saves another **1,383 bytes** on the same payment.
It uses [different proof parameters and public tables](research/tx-sizes/README.md)
that add 97,248 bytes once per build. The setup and privacy properties
still need independent review.

```sh
cargo run --release --locked --features experimental-v15 -- status
```

`--all-features` also selects v15. Its transactions and snapshots are
incompatible with v14. The console keeps v15 data in `.xad-expiry/v15/`.
Rebuild without the feature to return to the default binary.

### Sender work and fees

One XAD equals 10,000 atoms. An empty relay queue asks for one atom per
started 16 KiB, so **even the smaller v15 two-input, two-output payment
still costs two atoms to relay**. A busy queue can ask for more.
The miner ranks eligible payments by fee per byte. Signed sender work
determines how far into an expanded block a payment can fit.
[Check the fee and work rules](GUIDE.md#sender-work-and-fees).

## Using the wallet

| Task | What to check |
|---|---|
| [Send a payment](GUIDE.md#paying-an-offline-recipient) | Choose a strand with mature funds. Payments and change need 10 confirmations, rewards need 60. |
| [Swap between strands](GUIDE.md#wallets-and-swaps) | Watch both refund deadlines. Each strand advances independently. |
| [Renew an output](GUIDE.md#renewing-a-balance) | A solo renewal reveals the amount. A ferry needs signatures for all 64 seats. |
| [Inspect a checkpoint](GUIDE.md#zerosync-across-eight-strands) | ZeroSync records all eight tips. A qualifying proof earns one atom per newly covered master. |

### When do my coins expire?

Each strand counts one month per 21,600 master blocks. An output received
in **month 3** can be spent normally through month 16. In months 17–32
it can only be renewed. A renewal confirmed in month 20 moves its deadline
to the end of month 48. A queued renewal alone leaves the original
output to expire at the end of month 32.

Check `coins alice 2` for Alice’s deadlines on strand 2.
[See the cutoff calendar](GUIDE.md#one-strand-across-five-cuts).

### What happens at a cut?

At month 32 and every 16 months thereafter, the strand keeps the newest
345,600 masters plus genesis. Outputs in discarded blocks expire permanently.
Local pruning only changes which block bodies a node stores.

A fresh node replays retained blocks and assumes the strongest available
settled checkpoint history is honest for the discarded portion. A receipt
cannot recheck discarded tickets or payments.
[Read the ZeroSync trust assumptions](GUIDE.md#what-happens-at-a-cut).

## Verify the payment sizes

Run the [payment tests](src/transaction/tests/privacy.rs) for each format.
They check all four lengths, reject malformed encodings and exercise
different amounts and rings. The v15 suite also verifies the payments
in a fresh process.

```sh
cargo test --release --locked --offline --lib transaction::tests::privacy
cargo test --release --locked --offline --lib --features experimental-v15 transaction::tests::privacy
```

For a complete payment from wallet creation through mining and sync between
two nodes, run the [wallet-to-block test](BENCHMARKS.md#wallet-to-block).

<a name="security-disclaimer"></a>
## Security and privacy limits

Fixed lengths still reveal the number of inputs and outputs. Ring members,
fees and work levels are public. If all possible inputs have the same
known value, an observer can infer the total after fees.

Nodes check [public pool balances](src/ledger/LIVE_SUPPLY.md) and can
[halt on verified evidence](GUIDE.md#reporting-a-verified-failure) across
all eight strands. Detecting every instance of hidden inflation under
total cryptographic failure and proving every forged authorization
remain open research goals.

[Payment proofs](GUIDE.md#payment-proofs) · [Ring privacy](GUIDE.md#ring-privacy) · [Ferry protocol](src/transaction/RENEWALS.md) · [ZeroSync](zerosync/PAID.md)

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
