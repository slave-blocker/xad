# XAD · Eight strands, one wallet

**A Monero-inspired node and wallet in Rust.** A single node follows
eight chains in parallel. Each has its own miners’ rewards, payments,
expiry calendar and supply audit. One RandomX ticket selects the
strand a miner can extend.

[Run it](#build-and-run) · [Renew coins](#private-solo-renewals) · [See the rewards](#who-gets-paid) · [Wallet guide](GUIDE.md) · [Benchmarks](BENCHMARKS.md)

| 8 strands | 16 ring members | 120 seconds | 10,000 atoms |
|:---:|:---:|:---:|:---:|
| per node | per input | target per strand | per XAD |

> [!WARNING]
> **Experimental software. XAD runs v19 only.** Use disposable wallets
> on a fresh isolated chain. Keep earlier data, backups and pending swaps
> separate. Upgrade every node together. Old snapshots and proof packets
> have no migration path. The current ZeroSync guest also has a different
> image ID from the earlier v19 experiment.

## Build and run

Use 64-bit Linux, [Rust 1.88 or newer](https://rustup.rs/) and RandomX.
On x86-64 Ubuntu 24.04 or Linux Mint 22, install the system dependencies
with `sudo apt install git build-essential librandomx-dev`.

The console keeps its data under `.xad-expiry/master-pools-v19/`.
Build it from the repository root. If the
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
relay 2 14658
relay 2 18720
supply all
supply 2 live
quit
```

`status` shows strands 0 through 7. On an empty queue, the two relay
quotes on strand 2 should be **one atom** and **two atoms**. `supply all`
replays the eight ledgers and totals the lower and upper bounds. The last query
rebuilds strand 2’s [public balance](GUIDE.md#checking-live-supply-after-a-cut).

The console simulates peers in one process. The optional
[CPU prover](zerosync/README.md) uses a local helper over loopback.

## Using the wallet

| Task | What to check |
|---|---|
| [Send a payment](GUIDE.md#paying-an-offline-recipient) | Choose a strand with mature funds. Payments and change need 10 confirmations, rewards need 60. |
| [Swap between strands](GUIDE.md#wallets-and-swaps) | Watch both refund deadlines. Each strand advances independently. |
| [Renew an output](GUIDE.md#renewing-a-balance) | Renew privately before expiry. Check that the transaction confirms. |
| [Inspect a checkpoint](GUIDE.md#zerosync-across-eight-strands) | See which masters each proof covers and what each prover can earn. |

### When do my coins expire?

Each strand counts one month every 21,600 masters. Say Alice receives
a payment in **month 3** on strand 2.

| Months on strand 2 | What Alice can do |
|---|---|
| 3–16 | Spend the payment once it matures. Change shares its original deadline. |
| 17–32 | Renew it to herself or another address. A renewal confirmed in month 20 moves the new receipt’s deadline to month 48. |
| End of 32 | The original receipt expires. A renewal still in the queue has missed the cut. |

[Follow one strand across five cuts](GUIDE.md#one-strand-across-five-cuts)

### Private solo renewals

**Every otherwise valid, funded renewal fits the v19 public budget.**
A large decoy or someone else’s earlier renewal cannot exhaust that
budget. The owner signs alone. The recipient and all 15 decoy owners
can be offline.

```text
coins alice 2
renew alice 2 HEIGHT INDEX
```

Replace `HEIGHT INDEX` with the position shown by `coins`. Append `bob`
to the second command to send the renewed receipt to Bob.

**Example.** Alice renews 100 atoms and pays two in fees. Bob gets
98 atoms. A 200-atom decoy can raise the public upper bound, but only
100 atoms move. The normal wallet signs no separate ceiling. A custom
signer can still include a tighter public limit and prove it.

> [!IMPORTANT]
> **Check confirmation before expiry.** The minimum fee is two atoms
> and a renewal must leave at least one. A three-atom receipt can renew
> once into one atom. That atom can be combined with other funds during
> its spending period. It cannot cover another solo renewal on its own.
> A valid ring, block space and timely inclusion are still required.

In a [single-strand simulation](src/ledger/RENEWAL_CAPACITY.md#measurements),
all 62,193,656 funded requests passed the public budget check over four
cuts. When a separate run limited service to 20 renewals per master,
5,530,390 requests were still waiting at the second cut.

[Wallet examples](src/transaction/RENEWALS.md) · [Capacity proof and simulations](src/ledger/RENEWAL_CAPACITY.md)

### What happens at a cut?

At month 32 and every 16 months thereafter, the strand keeps genesis
and its newest 345,600 masters. Receipts in discarded blocks expire
permanently. Local pruning only changes which bodies the node stores.

**Surviving balances can fall.** Each cut makes room for future rewards.
If the public upper bound exceeds the opening limit, the wallet applies
the same [conversion rule](src/ledger/RENEWAL_CAPACITY.md#what-a-receipt-is-worth)
to each surviving receipt, including new payments and rewards. The first
three atoms are protected. The excess scales down and rounds down to
whole atoms. Fees apply separately.

A fresh node replays retained blocks and assumes the strongest available
settled checkpoint history is honest for the discarded portion. A receipt
cannot recheck discarded tickets or payments.
[Read the ZeroSync trust assumptions](GUIDE.md#what-happens-at-a-cut).

## What keeps the supply in check?

A renewal moves backing from the previous period to the current period.
Both balances contain the same hidden transfer with opposite signs.

```text
previous = opening − renewed
current  = issuance + renewed
combined = opening + issuance
```

A node checks integer bounds on both pools. The combined cap is
**18,446,744.0737 XAD per strand**. Run `supply 2` to check the pinned
history and `supply 2 live` to check what the retained masters alone
establish. The latter can give a wider range. The public conversion
excess is an upper bound on backing retired at the cut. A wallet
computes its own loss receipt by receipt.

[Public accounts](src/ledger/LIVE_SUPPLY.md) · [Conservation and assumptions](src/ledger/CONSERVATION.md)

## Who gets paid?

| Role | Work | Reward |
|---|---|---|
| Miner | Finds a RandomX ticket and signs the master | 26.4 XAD through height 691,200 on that strand, then 0.6 XAD, plus fees |
| ZeroSync prover | Links the eight strand tips to the previous checkpoint | 1 atom per newly checkpointed master |
| Conservation prover | Replays the public pool arithmetic for a batch of masters | 1 atom per newly checked master |

In a [local v19 run](BENCHMARKS.md#generating-receipts), a 208,807-byte
checkpoint covered **20 masters** and included conservation work for
the same 20. With no fees, its settling block paid
**264,000 + 20 + 20 = 264,040 atoms**. One XAD is 10,000 atoms.
Conservation is paid in **that same coinbase**, only if its proof was
included. ZeroSync can settle alone. Reusing the checkpoint pays neither
prover a second time.

The two prover counts can differ. The first use on each strand carries
the full receipt. Later uses of the same active checkpoint carry its ID
and two counts in 40 ticket bytes. Every node still validates payments.
[Generate a paid checkpoint](zerosync/PAID.md#try-it).

## Transaction sizes

XAD v19 uses **payment encoding v15**. The payment codec has its own
version number. The signed length includes all required proofs and
signatures. Count change as an output. Changing the amount alone
leaves the length unchanged.

| Inputs → outputs | Signed bytes | Empty-queue bid |
|---|---:|---:|
| 1 → 1 | 10,414 | 1 atom |
| 1 → 2 | 14,658 | 1 atom |
| 2 → 1 | 14,477 | 1 atom |
| 2 → 2 | 18,720 | 2 atoms |

| Renewal | Signed bytes | Extra bytes sent with it |
|---|---:|---:|
| Wallet renewal | 10,414 | 0 |
| Wallet renewal with conversion | 15,306 | 0 |
| Optional signed limit | 6,598–10,414 | 1,049 |
| Optional signed limit after a reduction | 11,488–15,306 | 1,049 |

### Sender work and fees

An empty relay queue asks for one atom per started 16 KiB, subject
to the minimum fee for the payment type. Busy queues can ask for more.
Miners rank eligible payments by fee per byte. Signed work determines
how far into an expanded block a payment can fit.

[Fee and work rules](GUIDE.md#sender-work-and-fees) · [Proof sizes](GUIDE.md#where-the-savings-come-from)

## Local tests and research

The node and wallet build from Git alone with the dependencies listed
above. Tests, recorded blocks, Lean proofs and research stay in a separate
local archive. Without those files, `cargo test` can succeed with zero tests.

To run the checks, copy the contents of the matching backup's `local/`
directory into the project root. If you have already built XAD, run
`touch build.rs` once so Cargo detects the restored files.
The backup supplies `tests/`, the replay demos in `examples/` and
`research/`. The proof generator ships with the node.
Unit tests mirror the source tree. For example, the wallet checks for
`src/wallet/mod.rs` live in `tests/unit/wallet/mod.rs`.

### Zero-knowledge master pools

With matching v19 recordings and the local archive restored, run the
ledger, conversion and renewal checks. Lean 4.12.0 checks the arithmetic
model under its stated assumptions.

```sh
cargo test --release --locked --offline --lib -- \
  pool:: ledger::pools:: ledger::live:: transaction::renewal:: ledger::conservation::
lean -j1 research/renewal-v19/Renewal.lean
```

The [ZeroSync guide](zerosync/README.md) covers the optional toolchain.
`./zerosync/run.sh prove-demo` generates new receipts with disposable
wallets and verifies settlement locally.

## Verify the payment sizes

With the [local files](#local-tests-and-research) installed, run the payment tests.
They check all four lengths, reject malformed encodings and exercise
different amounts and rings. The suite also verifies the payments
in a fresh process.

```sh
cargo test --release --locked --offline --lib transaction::tests::privacy
cargo test --release --locked --offline --lib -- --test-threads=1 \
  transaction::renewal solo_renewal private_renewal
```

For a complete payment from wallet creation through mining and sync between
two nodes, run the [wallet-to-block test](BENCHMARKS.md#wallet-to-block).

<a name="security-disclaimer"></a>
## Security and privacy limits

**Sixteen candidates need not be equally likely.** A ring shows its
members. Their ages, whether they came from rewards or payments, and
the renewal marker can help an observer rank them. Fees, work levels,
transaction shape and rewards are public. If all possible inputs have
the same known value, the amount after fees can be inferred.

The [funding proofs](GUIDE.md#payment-proofs) and their setup need
independent review. Public arithmetic constrains supply. Connecting
each private payment to that supply requires correct equations and
authentic records. Nodes can [halt on verified evidence](GUIDE.md#reporting-a-verified-failure).
Detecting every instance of hidden inflation under total cryptographic
failure and proving every forged authorization remain open goals.

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
