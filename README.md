# XAD — yacc (yet another crypto currency)

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

🙏 **Thank you, Sir Rudberg!** Your [ticket-based mining method](https://arxiv.org/abs/2405.09531)
inspired XAD’s eight strands. The last three bits of a winning RandomX
hash decide which strand the miner extends.

**⛏️ Mine a block. 💸 Pay an offline friend. 🔍 Check the supply yourself.**

XAD is a Monero-inspired node and wallet written in Rust. Fire up two
nodes in one terminal and watch a payment travel from wallet to block!
Each node follows all eight strands. Each strand keeps its own clock,
payments, rewards and expiry dates.

| 🎟️ One ticket | 🥷 16 ring members | 🔄 Solo renewals | 🧮 Public accounting |
|---|---|---|---|
| RandomX picks one of eight strands. | Each input puts the real receipt among 15 decoys. | Only the owner needs to sign. | Anyone can check the supply bounds in whole atoms. |

**120 seconds** per master per strand at target · **10,000 atoms** per XAD

[⚡ Run XAD](#build-and-run) · [👛 Wallet guide](GUIDE.md) · [♻️ Renew coins](#private-solo-renewals) · [🔍 Debit serials](#how-debit-serials-protect-private-payments) · [🏆 Rewards](#who-gets-paid) · [🧪 Benchmarks](BENCHMARKS.md)

> [!WARNING]
> **Experimental software. XAD runs v19 only.** Use disposable wallets
> on a fresh isolated chain. Keep earlier data, backups and pending swaps
> separate. Upgrade every node together. This build rejects earlier
> renewal statements, including those from previous v19 builds.
> [Check the wire format](src/transaction/WORK.md#version-16-wire-format)
> before restoring a test network.

## Build and run

Use 64-bit Linux, [Rust 1.88 or newer](https://rustup.rs/) and RandomX.
On x86-64 Ubuntu 24.04 or Linux Mint 22, install the system dependencies
with `sudo apt install git build-essential librandomx-dev`.

The console keeps its data under `.xad-expiry/master-pools-v19-tx16/`.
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
relay 2 14653
relay 2 18715
supply all
supply 2 live
quit
```

`status` shows strands 0 through 7. On an empty queue, the two relay
quotes on strand 2 should be **one atom** and **two atoms**. `supply all`
replays the eight ledgers and totals the lower and upper bounds. The last query
rebuilds strand 2’s [public balance](GUIDE.md#checking-live-supply-after-a-cut).

**🔌 Ready for a second node?** Start the console again. These commands
create a peer with a simulated 25 ms round trip, advance the clock
five seconds and switch to the new node.

```text
node new 1
connect 1 25
tick 5000
node use 1
status
quit
```

Both nodes run in the same process. Try [sending an offline payment](GUIDE.md#paying-an-offline-recipient)
next. The optional [CPU prover](zerosync/README.md) uses a local helper
over loopback.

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

**You can privately renew any eligible receipt that covers the fee
and leaves at least one atom.** At the minimum fee of two atoms,
the receipt itself must be worth at least three atoms after any
cutoff conversion.

Choose a mature, unspent receipt from the preceding period. The wallet
forms a ring with 15 eligible decoys. Only you need to sign. The
recipient and all 15 decoy owners can be offline.

```text
coins alice 2
renew alice 2 HEIGHT INDEX
```

Replace `HEIGHT INDEX` with the position shown by `coins`. Append `bob`
to the second command to send the renewed receipt to Bob.

If Alice renews a receipt worth 100 atoms and pays a two-atom fee,
Bob receives 98 atoms.

> [!IMPORTANT]
> **Renew early and check confirmation.** A miner must include the
> renewal in a block by the cutoff. Paying the fee cannot guarantee
> a place in a block before the deadline.

[Wallet examples](src/transaction/RENEWALS.md) · [Renewal requirements](src/ledger/RENEWAL_CAPACITY.md#what-is-guaranteed)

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

## How debit serials protect private payments

**How can a node catch an extra atom if it can't see the amounts?**

Alice spends a 100-atom receipt. She pays Bob 60 atoms, gets 39 back
and pays a one-atom fee. The amounts below are for illustration. On
the network, the fee is public and the payment amounts are hidden.

| What Alice tries | What the node checks | Result |
|---|---|---|
| Pay Bob and take the correct change | 60 + 39 + 1 = 100 | ✅ Balanced |
| Take one extra atom of change | 60 + 40 + 1 = 101 | ❌ Exceeds the input |
| Repeat the balanced payment from the same receipt with different decoys | The same debit serial appears again | ❌ Already spent |

The last payment balances perfectly on its own. Accepting it twice
would let one receipt fund 200 atoms of payments, change and fees.

Each ordinary input and each solo renewal publishes a **debit serial**.
The [mandatory funding proof](src/transaction/fail_stop/funding/compact.rs)
ties that serial to one of the 16 ring members and counts that member's
value towards the payment. Changing the other 15 members leaves the
serial unchanged. Using a receipt as a decoy does not spend it.

The [validator](src/transaction.rs) rejects a repeated serial in the
same transaction, elsewhere in the block or in the strand's spent
records. The amount equations require the effective inputs to equal
the outputs plus the fee. Together these checks prevent a payment from
creating value by overstating a credit or counting a source twice.

<details>
<summary>🧮 Why can't Alice choose another serial?</summary>

For a debit key `K`, the proof requires the same nonzero scalar `a`
to satisfy both equations in the debit group with generator `G`.

```text
K = a × G
a × S = G
```

The first equation fixes `a` modulo the group order. The second then
fixes exactly one serial `S`. Nodes can check the proof without learning
`a` or being told which ring position funded the payment.

This argument assumes authentic source records and correct verification
of the funding equations. The serial alone cannot establish the amount.
CLSAG separately checks spending authorization. A swap claim and refund
share a single consumable lock ID.

[Serial encoding](src/transaction/fail_stop/funding/serial.rs) · [Conservation argument and assumptions](src/ledger/CONSERVATION.md#1-count-the-source-once)

</details>

## What keeps the supply in check?

A renewal moves backing from the previous period to the current period.
Both balances contain the same hidden transfer with opposite signs.

```text
previous = opening − renewed
current  = issuance + renewed
combined = opening + issuance
```

Validators derive the public bounds from the rings and the strand’s
history. In Alice’s example, a 200-atom decoy can raise the upper
bound even though the renewal moves only 100 atoms. The combined
balance stays the same.

The [v19 accounting rule](src/ledger/RENEWAL_CAPACITY.md#why-the-room-check-passes)
allows every otherwise valid, funded renewal. In a [single-strand
simulation](src/ledger/RENEWAL_CAPACITY.md#measurements), all 62,193,656
funded requests passed this check over four cuts. A separate run
limited miners to 20 renewals per master and left 5,530,390 requests
queued at the second cut.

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

XAD v19 uses payment encoding v16. The sizes below include all required
proofs and signatures. Count change as an output. Changing the amount
alone leaves the length unchanged.

| Inputs → outputs | Signed bytes | Empty-queue bid |
|---|---:|---:|
| 1 → 1 | 10,411 | 1 atom |
| 1 → 2 | 14,653 | 1 atom |
| 2 → 1 | 14,472 | 1 atom |
| 2 → 2 | 18,715 | 2 atoms |

| Private renewal | Signed bytes | Minimum fee |
|---|---:|---:|
| Unchanged units | 10,411 | 2 atoms |
| Conversion after a reduction | 15,300 | 2 atoms |

**Why two sizes?** The wallet creates a single private renewal. If the
previous cutoff reduced balances, it automatically includes a proof
of the conversion. The extra 4,889 bytes let the node verify the
rounding without seeing the private amount.

Whether a master carries one renewal or several, its [pool fields](src/ledger/LIVE_SUPPLY.md#what-the-master-signs)
take 78 bytes in total.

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

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
