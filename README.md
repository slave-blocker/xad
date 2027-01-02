# XAD — yacc (yet another crypto currency)

## A note from the creator

> The creator of this repo used a prompt box to purify its input from all
> profanities, and will never ever code another line himself.

**XAD is a Monero-inspired node and wallet written in Rust.** Every node
follows eight parallel blockchains called *strands*. You can run several
nodes, connect them, mine blocks and send payments in one local process.
The ordinary console simulates peer links in memory. The optional CPU
prover connects to a local helper over loopback.

- 📨 **Pay an offline recipient.** Each input puts the real source in a ring with 15 decoys. The recipient scans for the payment later.
- ⛏️ **Mine across eight strands.** The last three bits of a successful RandomX ticket select the strand. Each strand targets one master block every two minutes.
- ✂️ **Renew before expiry.** Each strand periodically discards old blocks. Renew an old receipt privately on your own before the cutoff.
- 🧮 **Check the supply.** Anyone can check issuance and balance ranges in whole atoms. Wallets decrypt their own amounts.

[Run XAD](#build-and-run) · [Rewards](#who-gets-paid) · [Payment sizes](#transaction-sizes) · [Node and wallet guide](GUIDE.md) · [Benchmarks](BENCHMARKS.md) · [Security limits](#security-disclaimer)

> [!WARNING]
> **Experimental and unaudited.** Use disposable wallets and a fresh local
> chain. The v18 node rejects older masters. Keep old snapshots,
> validation pins, payment bodies and wallets with pending swaps separate.
> Use the same version on every node in a test network.

**Can everyone renew their XAD?** On **v18** (the default), public
capacity can run out even if you can pay the fee. The extra proof
helps when a large decoy makes your renewal look too expensive.
It cannot raise the public limit on renewals.

On the [opt-in v19 network](src/ledger/RENEWAL_CAPACITY.md), every
otherwise valid solo renewal passes the public capacity check, even
if everyone renews. At the cutoff, all surviving receipts can lose
value above their first three atoms.

**Neither version guarantees confirmation before expiry.** Miners
need enough block space to include your renewal. Renew early and
check confirmation. Your receipt must also leave at least one atom
after the fee. A three-atom receipt renewed for a two-atom fee leaves
one atom, too little to renew again on its own.

## Build and run

Use 64-bit Linux, [Rust 1.88 or newer](https://rustup.rs/) and RandomX.
On x86-64 Ubuntu 24.04 or Linux Mint 22, install the system dependencies
with `sudo apt install git build-essential librandomx-dev`.

The console keeps its data under `.xad-expiry/master-pools-v18/`.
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

## What keeps the supply in check?

Each debit has a one-use serial. The payment proof checks that the
inputs cover the outputs and fee. On each strand, a renewal moves the
same hidden amount from the previous period’s pool to the current one.
Validators update both pool commitments from the signed payments and
track a [public range for each balance](src/ledger/LIVE_SUPPLY.md#two-balances-and-one-total).

**A large decoy alone cannot block a solo renewal that fits the current
quote.** Alice renews a 100-atom receipt to Bob with a two-atom fee
and no reduction. Bob receives 98 atoms and the miner collects two.
If a decoy raises the
ring’s upper bound to 200 atoms and only 150 atoms of room remain,
Alice’s wallet [proves the debit fits](#private-solo-renewals) in
one submission. Only 100 atoms move.

The eight strands together have a **147,573,952.5896 XAD** ceiling on live
backing. Expiry and reductions make room for ongoing issuance. There is
no lifetime issuance cap. A bad proposal is rejected. A node that finds
a contradiction in its accepted accounts halts and alerts its peers.
The [conservation argument](src/ledger/CONSERVATION.md) explains the
checks and their assumptions.

The [local research archive](#local-tests-and-research) includes the
illustrated serial report and the v18 proofs in
`research/zero-knowledge-pools/`. One proof checks the public counters
using integers alone. A second connects the credits to those counters
using the payment equations and the records of the validated branch.

## Who gets paid?

One coinbase can pay three people. **Sending still takes one action.**
The provers work from public records after the payments have confirmed.

| Role | Work | Reward |
|---|---|---|
| Miner | Finds a RandomX ticket and signs the master | 26.4 XAD through height 691,200 on that strand, then 0.6 XAD, plus fees |
| ZeroSync prover | Links the eight strand tips to the previous checkpoint | 1 atom per newly checkpointed master |
| Conservation prover | Replays the public pool arithmetic for a batch of masters | 1 atom per newly checked master |

For example, the first paid checkpoint covers **20 masters** and includes
conservation work for the same 20. With no fees, its settling block pays
**264,000 + 20 + 20 = 264,040 atoms**. One XAD is 10,000 atoms.
Conservation is paid in **that same coinbase**, only if its proof was
included. ZeroSync can settle alone. Reusing the checkpoint pays neither
prover a second time.

The two counts can differ. The conservation prover can catch up while
the records remain available. In a [measured run](BENCHMARKS.md#generating-receipts)
ZeroSync combined both proofs into **one 210,583-byte receipt**. The first
use on each strand carries the full packet. Reusing the active checkpoint
needs only its ID and two counts, 40 bytes in the ticket.

The prover addresses, fees and rewards are public. The conservation
prover sees the same balance ranges as anyone replaying the chain.
It needs no private amounts. A range can sometimes narrow to a single
value. Every node still checks payments, public bounds and rewards.
[How to prove and claim a reward](zerosync/PAID.md#try-it)

## Transaction sizes

The v18 node keeps the **v15 payment format**. Plain payments have
four fixed signed lengths, including every mandatory proof and signature. Change counts as
an output. Sending a different amount with the same shape keeps the same
size.

| Inputs → outputs | Signed bytes | Empty-queue bid |
|---|---:|---:|
| 1 → 1 | 10,414 | 1 atom |
| 1 → 2 | 14,658 | 1 atom |
| 2 → 1 | 14,477 | 1 atom |
| 2 → 2 | 18,720 | 2 atoms |

**Why does a payment still need its own proof?** The node has to check
a payment as soon as it arrives. In a one-input, one-output payment,
7,918 bytes prove funding. A later checkpoint replays public accounting
for confirmed masters. It cannot replace the sender’s proof.

A two-input, two-output payment saves 1,383 bytes compared with v14.
The [new proof tables](src/transaction/fail_stop/funding/parameters.rs) add 97,248 bytes
once per build. Their setup and privacy properties need independent
review. [See the byte breakdown](GUIDE.md#where-the-savings-come-from).

### Private solo renewals

The room checks and failure rates below describe **v18**. See the
[v19 rules and measurements](src/ledger/RENEWAL_CAPACITY.md) for the
separate development network.

Use `coins alice 2` to find the height and index of a renewable output.
Then use `renew alice 2 HEIGHT INDEX` for self-payment or append `bob`
to send the new receipt to Bob. The owner signs alone. The 15 decoy
owners and recipient can all be offline. The fee starts at two atoms.

| Renewal | Signed bytes | Extra bytes sent with it |
|---|---:|---:|
| Ring limit fits | 10,414 | 0 |
| Ring limit fits after a reduction | 15,306 | 0 |
| Smaller signed limit | 6,598–10,414 | 1,049 |
| Smaller signed limit after a reduction | 11,488–15,306 | 1,049 |

The wallet checks how much the ring can raise the public upper bound
on renewals, allowing for the mature backing in the old pool. If that
increase fits after reserving scheduled mining rewards, the ring alone
suffices. Otherwise the wallet signs the remaining room as a ceiling.
The serial proof checks that the new receipt plus the fee fits. The
wallet sends an additional range proof for the miner to include in
the master.

**What does the next sender see?** In Alice’s example, assume the old
pool has ample backing. Her wallet signs a ceiling of 150. The proof
certifies a debit of at most 150. The next sender sees zero guaranteed
room. A ceiling of 100 would have left 50 available. The next sender
cannot change the ceiling Alice signed.

Another renewal or a prover reward can change the quote before
confirmation. When several renewals share a master, validators
[count each candidate output once](src/pool/splits.rs)
and keep both outputs of a split payment within their shared limit.
[See the worked example](src/transaction/RENEWALS.md#a-renewal-of-100-atoms).

**How often does room run out?** In a [simulation of the first cutoff](BENCHMARKS.md#renewal-capacity)
with two split payments per eligible master, public limits blocked
no requests at 80% receipt participation and 1.33% to 1.35% at 90%.
The exact amounts fit in both cases. These are synthetic workloads.
There is no measured failure rate for real wallets.

### Which amounts can an observer see?

Follow one receipt across a cutoff. All numbers are atoms. Assume no
reduction, an initial ring of equal miner payouts and no larger decoy
limit at renewal. The wallet column combines the views of the people
involved. An observer does not see those private wallet records.

| Step | What the wallets know | What anyone can see or calculate |
|---|---|---|
| Miner payout | The miner receives 16,500 | The payout is 16,500 |
| Payment in month eight | Bob receives 10,000 and the miner keeps 6,499 in change | Fee 1, two outputs sharing 16,499, and 16 ring members |
| Bob renews in the next period | Bob spends 10,000 and receives 9,998 | Fee 2, one output, 16 ring members and a gross range of 3 to 16,498 |
| After the cutoff | Bob can recover 9,998 with his keys | The new receipt has an upper limit of 16,496 |

Each output in the split needs at least one atom. Either can therefore
hold at most 16,498. The [master](src/ledger/LIVE_SUPPLY.md) commits to
the 10,000 actually moved. The public upper bound is a limit, never an
extra credit. A full replay can sometimes narrow the range to a single
value. For example, all eligible inputs might be equal public rewards.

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
| [Inspect a checkpoint](GUIDE.md#zerosync-across-eight-strands) | See which masters each proof covers and what each prover can earn. |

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

The [accounting rules](src/ledger/LIVE_SUPPLY.md) apply to every master.
With the local tests restored, exercise the hidden transfers, the last
atom of available room and replay after pruning.

```sh
cargo test --release --locked --offline --lib -- --test-threads=1 \
  pool:: ledger::pools:: ledger::live:: transaction::renewal:: ledger::conservation::
```

For a two-node example with saved receipts and all three rewards, use
`./zerosync/run.sh demo` with the [local toolchain](zerosync/README.md#run-it).

To replay the [renewal proof](src/ledger/CONSERVATION.md#the-renewal-limit)
and the eight-strand accounting checks, use Lean 4.12.0, Python 3 and
the local Git history containing `06769b6`. The script reads selected
integer expressions from the current Rust files and earlier proofs
from that commit. It leaves the working branch in place.

```sh
bash research/zero-knowledge-pools/verify.sh
```

With Rust 1.88.0 and the offline build dependencies, add `--rust` to
check selected paths through the validator as well. This checks which
calls must succeed before a block can enter the ledger. It leaves the
compiler and the mapping from Rust arguments to the model open to review.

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

Fixed lengths still reveal the number of inputs and outputs. Ring members,
fees and work levels are public. If all possible inputs have the same
known value, an observer can infer the total after fees.

The [renewal theorem](src/ledger/CONSERVATION.md#the-renewal-limit)
derives an upper bound on the actual serial debit from exact monetary
equations. The [supply proof](src/ledger/CONSERVATION.md#what-lean-checks)
follows those debits through fees, rewards, pruning and expiry.
Neither proof needs the setup coefficients to stay secret. Both require
correct arithmetic and the original validated records. Nodes also check
[public balance bounds](src/ledger/LIVE_SUPPLY.md) and can
[halt on verified evidence](GUIDE.md#reporting-a-verified-failure) across
all eight strands. Detecting every instance of hidden inflation under
total cryptographic failure and proving every forged authorization
remain open research goals.

[Payment proofs](GUIDE.md#payment-proofs) · [Ring privacy](GUIDE.md#ring-privacy) · [Private solo renewals](src/transaction/RENEWALS.md) · [ZeroSync](zerosync/PAID.md)

## Monero donations

**The best nation is a do nation.**

![Monero (XMR) donation QR code](xmr.gif)
