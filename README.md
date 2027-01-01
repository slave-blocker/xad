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
- ✂️ **Renew before expiry.** Each strand periodically discards old blocks. Renew an old receipt privately on your own before the cutoff.
- 🧮 **Check the supply.** Nodes track public backing in whole atoms. Wallets decrypt individual payments and renewals.

[Run XAD](#build-and-run) · [Payment sizes](#transaction-sizes) · [Node and wallet guide](GUIDE.md) · [Benchmarks](BENCHMARKS.md) · [Security limits](#security-disclaimer)

> [!WARNING]
> **Experimental and unaudited.** Use disposable wallets and a fresh local
> chain. The v15 node rejects older payments. Keep old snapshots,
> validation pins, payment bodies and wallets with pending swaps separate.
> Use the same version on every node in a test network.

## Build and run

Use 64-bit Linux, [Rust 1.88 or newer](https://rustup.rs/) and RandomX.
On x86-64 Ubuntu 24.04 or Linux Mint 22, install the system dependencies
with `sudo apt install git build-essential librandomx-dev`.

The console keeps its data under `.xad-expiry/private-renewals-v15/`.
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
replays the eight ledgers and totals their public backing. The last query
rebuilds strand 2’s [public balance](GUIDE.md#checking-live-supply-after-a-cut).

## What keeps the supply in check?

Each ordinary debit has a one-use serial. The payment proof ties it to a
ring member and checks that the inputs cover the outputs and fee exactly.
Each strand tracks public backing for two periods. For a renewal it
takes the largest of the 16 public input limits and transfers that much
backing between periods. This limit can exceed every actual input value.
That can leave too little backing for a later renewal, even when the owner
has enough money.

The eight strands together have a **147,573,952.5896 XAD** ceiling on live
backing. Expiry and reductions make room for ongoing issuance. There is
no lifetime issuance cap. A bad proposal is rejected. A node that finds
a contradiction in its accepted accounts halts and alerts its peers.
The [conservation argument](src/ledger/CONSERVATION.md) explains the
checks and their assumptions.

The [local research archive](#local-tests-and-research) includes the
illustrated report and Lean proofs in `research/serial-conservation/`.
They explain the assumptions required to keep outstanding credits within
public backing.

## Transaction sizes

The node and wallet use **v15**. Plain payments have four fixed signed
lengths, including every mandatory proof and signature. Change counts as
an output. Sending a different amount with the same shape keeps the same
size.

| Inputs → outputs | Signed bytes | Empty-queue bid |
|---|---:|---:|
| 1 → 1 | 10,414 | 1 atom |
| 1 → 2 | 14,658 | 1 atom |
| 2 → 1 | 14,477 | 1 atom |
| 2 → 2 | 18,720 | 2 atoms |

A two-input, two-output payment saves 1,383 bytes compared with v14.
The [new proof tables](src/transaction/fail_stop/funding/parameters.rs) add 97,248 bytes
once per build. Their setup and privacy properties need independent
review. [See the byte breakdown](GUIDE.md#where-the-savings-come-from).

### Private solo renewals

Use `coins alice 2` to find the height and index of a renewable output.
Then use `renew alice 2 HEIGHT INDEX` for self-payment or append `bob`
to send the new receipt to Bob. The owner signs alone. The 15 decoy
owners and recipient can all be offline. The fee starts at two atoms.

The signed renewal is **10,414 bytes**, or **15,306 bytes** when the old
amount needs conversion after a reduction. Its public fields include the
ring, fee and renewal marker. Known source amounts can still reveal the
payment by inference. [Read the rules and limits](src/transaction/RENEWALS.md).

### Which amounts can an observer see?

Follow one receipt across a cutoff. All numbers are atoms. Assume no
reduction, an initial ring of equal miner payouts and no larger decoy
limit at renewal. The wallet column combines the views of the people
involved. An observer does not see those private wallet records.

| Step | What the wallets know | What anyone can see or calculate |
|---|---|---|
| Miner payout | The miner receives 16,500 | The payout is 16,500 |
| Payment in month eight | Bob receives 10,000 and the miner keeps 6,499 in change | Fee 1, two outputs sharing 16,499, and 16 ring members |
| Bob renews in the next period | Bob spends 10,000 and receives 9,998 | Fee 2, one output, 16 ring members and a backing transfer of 16,499 |
| After the cutoff | Bob can recover 9,998 with his keys | The new receipt has an upper limit of 16,497 |

The public limit can cover the entire earlier payment, even though its
two outputs must both be positive. The [master](src/ledger/LIVE_SUPPLY.md)
subtracts 16,499 from the old period and adds 16,499 to the new one.
That moves the maximum backing that could be needed past the cutoff.
Only the subsidy and any checkpoint award create new money. The payment
proof separately checks that Bob’s 9,998 and the miner’s fee of 2 use
exactly 10,000. Nobody receives the 6,499 difference as an extra output.
The exact split and renewal amount are omitted. Other information may
still give them away. To try other amounts, open the local example in
`research/renewal-inference/amounts.html`.

### Sender work and fees

One XAD equals 10,000 atoms. An empty relay queue asks for one atom per
started 16 KiB, so **a two-input, two-output payment costs two
atoms to relay**. A busy queue can ask for more.
The miner ranks eligible payments by fee per byte. Signed sender work
determines how far into an expanded block a payment can fit.
[Check the fee and work rules](GUIDE.md#sender-work-and-fees).

## Using the wallet

| Task | What to check |
|---|---|
| [Send a payment](GUIDE.md#paying-an-offline-recipient) | Choose a strand with mature funds. Payments and change need 10 confirmations, rewards need 60. |
| [Swap between strands](GUIDE.md#wallets-and-swaps) | Watch both refund deadlines. Each strand advances independently. |
| [Renew an output](GUIDE.md#renewing-a-balance) | Renew privately before expiry. Check that the transaction confirms. |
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

## Local tests and research

The node and wallet build from Git alone with the dependencies listed
above. Tests, recorded blocks, Lean proofs and research stay in a separate
local archive. Without those files, `cargo test` can succeed with zero tests.

To run the checks, copy the contents of the matching backup's `local/`
directory into the project root. If you have already built XAD, run
`touch build.rs` once so Cargo detects the restored files.
The backup supplies `tests/`, the two ZeroSync demos in `examples/` and `research/`.
Unit tests mirror the source tree. For example, the wallet checks for
`src/wallet/mod.rs` live in `tests/unit/wallet/mod.rs`.

### Zero-knowledge master pools

The [one-Send implementation](src/transaction/master/README.md) lives in
the same Rust crate as the wallet. It tests how a miner can update two
hidden balances without asking the sender for a second signature. The
node still uses v15 public reservations.

With the local tests restored, run the master accounting checks only.

```sh
cargo test --release --locked --offline --features experimental-master-pools \
  --lib transaction::master:: -- --test-threads=1
```

## Verify the payment sizes

With the [local files](#local-tests-and-research) installed, run the payment tests.
They check all four lengths, reject malformed encodings and exercise
different amounts and rings. The v15 suite also verifies the payments
in a fresh process.

```sh
cargo test --release --locked --offline --lib transaction::tests::privacy
cargo test --release --locked --offline --lib -- --test-threads=1 \
  solo_renewal private_renewal private_reservations
```

For a complete payment from wallet creation through mining and sync between
two nodes, run the [wallet-to-block test](BENCHMARKS.md#wallet-to-block).

<a name="security-disclaimer"></a>
## Security and privacy limits

Fixed lengths still reveal the number of inputs and outputs. Ring members,
fees and work levels are public. If all possible inputs have the same
known value, an observer can infer the total after fees.

Nodes check [public backing balances](src/ledger/LIVE_SUPPLY.md) and can
[halt on verified evidence](GUIDE.md#reporting-a-verified-failure) across
all eight strands. Detecting every instance of hidden inflation under
total cryptographic failure and proving every forged authorization
remain open research goals.

[Payment proofs](GUIDE.md#payment-proofs) · [Ring privacy](GUIDE.md#ring-privacy) · [Private solo renewals](src/transaction/RENEWALS.md) · [ZeroSync](zerosync/PAID.md)

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
