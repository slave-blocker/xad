# XAD node and wallet guide

[Back to XAD](README.md) · [Benchmarks and tests](BENCHMARKS.md)

The examples use the v18 node. Start with [a fresh local chain](#build-and-run).
The first session needs no wallet. The payment and renewal examples assume
you already have mature test funds on the selected strand.

[Sizes](#transaction-sizes) · [Run XAD](#build-and-run) · [Pay](#paying-an-offline-recipient) · [Fees](#sender-work-and-fees) · [Mine](#protocol) · [Expiry](#when-do-my-coins-expire) · [Renew](#renewing-a-balance) · [Swap](#wallets-and-swaps) · [ZeroSync](#zerosync-across-eight-strands) · [Supply](#supply-and-storage) · [Security](#security-disclaimer)

<a name="transaction-sizes"></a>
## 📏 Four fixed transaction sizes in the v15 payment format

A plain payment has one exact length for each combination of inputs
and outputs, including change. The signed size includes every mandatory
proof and signature.

| Inputs → outputs | Signed v15 bytes | Saved vs v14 | Empty-queue bid |
|---|---:|---:|---:|
| 1 → 1 | **10,414** | 810 bytes | 1 atom |
| 1 → 2 | **14,658** | 1,381 bytes | 1 atom |
| 2 → 1 | **14,477** | 810 bytes | 1 atom |
| 2 → 2 | **18,720** | 1,383 bytes | 2 atoms |

In the [month-eight examples](BENCHMARKS.md#same-size-payments-in-month-eight)
a known 1.65 XAD input and one-atom fee determine the amount paid to
a single output. With change, 16,498 splits satisfy the same public
arithmetic. From the same private input, payments of 1 XAD and
1,000,000 XAD with change have the same 14,658-byte size and identical
master accounting. The fee and ring remain public.

### Where the savings come from

v15 uses a shared proof header and separate [public tables](src/transaction/fail_stop/funding/parameters.rs)
for one and two outputs. The tables add 97,248 bytes once per build.
Every ordinary output proves the same range from one atom to the strand
capacity. A wallet can still narrow that range using public history.

A [renewal](#renewing-a-balance) normally uses 10,414 signed bytes.
A tighter public limit can shorten the proof. An invoice, swap or
conversion changes the layout.

<details>
<summary>🔬 Check the byte counts and reproduce the measurements</summary>

| Inputs → outputs | Packed conservation proof | Signed statement | Authorizations |
|---|---:|---:|---:|
| 1 → 1 | 7,918 bytes | 9,424 bytes | 990 bytes |
| 1 → 2 | 11,733 bytes | 13,668 bytes | 990 bytes |
| 2 → 1 | 10,780 bytes | 12,497 bytes | 1,980 bytes |
| 2 → 2 | 14,594 bytes | 16,740 bytes | 1,980 bytes |

The signed statement already includes the conservation proof. Each
input adds a 926-byte CLSAG and a 64-byte proof of serial possession.

```text
2 → 2 statement = 14,594 proof bytes + 2,146 other signed bytes
Full payment    = 16,740 + 2 × (926 + 64) = 18,720 bytes
```

After [setup](#build-and-run), restore the [local tests](README.md#local-tests-and-research)
and run them from the project root.
The second test mines 60 RandomX masters and checks all four payments
through relay, block acceptance and synchronization between two nodes.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --jobs 1 --lib transaction::tests::privacy
cargo test --release --locked --offline --jobs 1 --lib wallet_to_block -- --ignored --nocapture
```

[Wire format](src/transaction/WORK.md#version-15-wire-format) · [Encoder and decoder](src/transaction/wire.rs)

</details>

<a name="build-and-run"></a>
## 🛠️ Build and run

> [!WARNING]
> **Experimental and unaudited.** Use disposable wallets and a fresh local
> chain. Upgrade every node together. Each node requires the v18 master
> format, dedicated proof slaves for new checkpoints and the
> [current verifier](zerosync/PAID.md). Keep old snapshots, validation
> pins and wallets with pending swaps separate.

> The console simulates peers in one process with no network sockets.

Use 64-bit Linux, [Rust 1.88 or newer](https://rustup.rs/) and RandomX.
On x86-64 Ubuntu 24.04 or Linux Mint 22, install the build dependencies
with `sudo apt update` and `sudo apt install git build-essential librandomx-dev`.

With the [locked dependencies](Cargo.lock) cached locally, run these
commands from the project root.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo build --release --locked --offline
./target/release/xad shell
```

The console uses `.xad-expiry/master-pools-v18/`. Node 0 starts with mining off. You can try these commands without a wallet.

| At the `xad>` prompt | What to look for |
|---|---|
| `status` | All eight strand tips, numbered 0 through 7 |
| `relay 2 14658` | A one-atom quote for 1 → 2 on an empty strand 2 queue |
| `relay 2 18720` | A two-atom quote for 2 → 2 on the same queue |
| `scale 2 691200` | The final 26.4000 XAD subsidy before the first cut |
| `scale 2 after-cut` | Block 1 again, now paying 0.6000 XAD |
| `supply 2 live` | The [public balance ranges](#checking-live-supply-after-a-cut) on strand 2 |
| `help` or `quit` | List commands or leave the console |

The `relay` and `scale` commands preview the rules without sending a
payment or advancing the chain.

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

Bob gives Alice his address and goes to sleep. Alice can send a payment
using the address and her local ledger. Bob scans for it when he returns.

**1 XAD = 10,000 atoms.** Enter an integer for atoms or use the `XAD`
suffix with up to four decimal places. `5` and `0.0005XAD` mean the same thing.

Set `XAD_WALLET_PASSWORD` in the process environment before launching
the shell. Keep it out of source files and shell history. `wallet new alice`
creates an empty wallet. `wallet open alice` reopens it.

For this example Alice needs mature funds from the current period on
strand 2. Replace `ADDRESS_HEX` with the address Bob got from `address bob`.

```text
balance alice 2
coins alice 2
pay-offline alice ADDRESS_HEX 2 1.0000XAD 5
```

On confirmation, Bob receives **1.0000 XAD** and the miner earns **five
atoms**. If both wallets are open, `pay alice bob 2 1.0000XAD 5` does the
same thing. A fresh chain has no spendable rewards. To see the complete
flow with test funds, run the [wallet-to-block test](#transaction-sizes).

### From wallet to block

1. The [wallet](src/wallet/mod.rs) selects one or two mature inputs from
   a single strand and period. Each input has one real source and 15
   decoys. The wallet creates the outputs, prepares the [proofs](#payment-proofs),
   packs the statement, computes any sender work and signs with CLSAG.
2. The [node](src/node/admission.rs) checks the payment, fee and conflicts.
   Dandelion++ can relay it privately before public broadcast. Only public
   payments enter mining templates.
3. The miner packs payments into *slave blocks*. A signed *master block*
   commits to each slave's hash, payment count and ordered key images.
   The final slave carries the coinbase that pays the miner and any eligible provers.
4. Receiving nodes check the ticket, master signature, slave bodies,
   spends, proofs and public balances. Bob can see the payment before it
   [matures](#when-can-i-spend-it).

<a name="sender-work-and-fees"></a>
## ⚡ Sender work and fees

Alice signs a total fee and a work stamp. The fee influences the miner's
choice between eligible payments. The stamp determines how far into an
expanded relay queue or block the payment can fit.

| Decision | Rule |
|---|---|
| Minimum ordinary fee | Consensus requires one atom. The wallet uses this by default. |
| Relay | An empty queue asks for one atom per started 16 KiB of the signed payment. **Bid at least two atoms for 2 → 2.** A busy queue can ask for more. |
| Miner priority | The [block builder](src/node/templates.rs) prefers the highest miner fee per byte among eligible payments. |
| Work level | `work alice 2` selects level 2 for new payments. Reopening the wallet resets the level to 0. Existing signatures keep their level. |

Use `relay 2 18720 1` to quote a 2 → 2 payment at level 1 on strand 2.
A quote reserves no space. To bid two atoms, use `pay alice bob 2 2.0000XAD 2`.
The amount alone does not determine the input and output counts.

### What gets mined?

Each strand sets a baseline from the median size of its last 100 blocks,
or the available history at startup, with a floor of **300,000 bytes**.
Count the ticket, headers, coinbase and any checkpoint first. Then count
payments in block order. **The last byte of each payment sets its minimum
work level.**

| Level | Space available through | At the minimum baseline |
|---:|---:|---:|
| 0 | 100% | 300,000 bytes |
| 1 | 110% | 330,000 bytes |
| 2 | 120% | 360,000 bytes |
| 10 | 200% | 600,000 bytes |

Level 0 skips the search. Levels 1–10 require `12 + level` leading zero
bits in a SHAKE256 digest. Each level adds 10% of the baseline. The
relay queue and block fill independently.

<details>
<summary>📦 Block limits</summary>

| Item | Limit |
|---|---|
| Embedded conservation proof | 16,384 bytes per proof |
| [Payment slave](src/block/packing.rs) | 65,536 bytes including its 12-byte header. A larger payment must travel alone and fit the block limit. |
| [ZeroSync slave](src/block/checkpoint.rs) | One packet up to 1 MiB plus a 12-byte header and a 4-byte length |
| Complete block | Dynamic limit with a 32 MiB absolute cap |

A solo renewal follows the same work and packing rules as a payment.

[Relay and eviction](src/node/RELAY.md) · [Sender work and encoding](src/transaction/WORK.md)

</details>

<a name="protocol"></a>
## ⛏️ Mining across eight strands

Every node follows all eight strands. Each has its own blocks, pending
payments, outputs, spent key images and expiry calendar. A master every
120 seconds per strand gives a network target of **one master every
15 seconds** on average.

The miner builds a [ticket](src/ticket.rs) with the latest known master
hash on each strand, a fresh public key, a nonce and any renewal or
checkpoint commitments. The last three bits of a successful RandomX
hash select the strand to extend. The miner signs the new master with
the ticket key. Its parent must match that strand's entry. The other
seven strands can advance while the miner works.

[Optional Monero merge mining](src/app/mining.rs) lets one RandomX
calculation count toward independent XAD and Monero targets. The
console accepts supplied Monero templates. Standalone XAD needs no
Monero daemon. The wallet handles XAD only.

### Rewards and payments

Genesis is permanent at block 0 and issues nothing. The first 60 masters
on each strand allow no ordinary payments. This startup rule runs once.

| Schedule per strand | Miner subsidy per master | XAD per day per strand at target | XAD per day across eight at target |
|---|---:|---:|---:|
| First 691,200 masters | 26.4000 XAD | 19,008 | 152,064 |
| Every master thereafter | 0.6000 XAD | 432 | 3,456 |

A single coinbase splits the subsidy and fees across **16 miner
outputs** as evenly as whole atoms allow. A paid checkpoint adds a
17th output for ZeroSync. A paid conservation batch adds an 18th.
The table counts only miner subsidies.

### When can I spend it?

**Payments and change need 10 confirmations. Miner and prover rewards
need 60.** The funding master counts as one. A later master on any strand
counts once if it depends on the funding master directly or indirectly
and the spending ticket includes that history. The spending master itself
contributes zero. All 16 ring members must qualify.

For example, the funding master, four later local masters and five
dependent masters on other strands make ten. Confirmations carry over
into the next period. A renewed output starts a new count at one.
Use `sides STRAND HEIGHT` to preview [maturity](src/node/MATURITY.md).

<a name="when-outputs-expire"></a>
## ✂️ Expiry and renewals

A *month* is 21,600 master blocks on one strand. A *horizon* is 16 such
months, or **345,600 masters**. Every strand counts independently.
The first cut comes after 32 months. Each subsequent cut comes 16 months
later.

### When do my coins expire?

Suppose Alice receives **1 XAD in month 3**. Her wallet calls that
receipt an *output*. Spending it turns it into an *input*.

| Horizon | Months | What Alice can do |
|---|---|---|
| 🟢 A | 1–16 | Spend normally once mature. She can spend part and get change. |
| 🟡 B | 17–32 | Renew the whole output, less a fee, to herself or another address on the same strand. |
| 🔴 C | 33–48 | An unrenewed output from A has expired permanently. |

**Paying herself in month 15** gives Alice another A output with the
same deadline. **Renewing in month 20** creates a B output when the
renewal confirms. Its deadline is month 48. Alice can combine it with
other mature B outputs. Every input and decoy in one payment must come
from the same strand and horizon.

> [!IMPORTANT]
> **A renewal must confirm by the cutoff.** Check deadlines with
> `coins alice 2`. A queued payment or a signature
> alone cannot save an output. An archive cannot restore expired funds.

### Renewing a balance

Only the owner signs. Run `coins alice 2` and pick a row marked
`renewable`. Substitute its height and index in **one** of these commands.

| Destination | Command |
|---|---|
| A new output in Alice’s wallet | `renew alice 2 HEIGHT INDEX` |
| Bob, with a five-atom bid | `renew alice 2 HEIGHT INDEX bob fee 5` |

A recipient can also be a public address in hex. The old receipt must
cover the fee and leave at least one atom. The default fee is two atoms.
The wallet spends the whole receipt, subtracts the fee and creates one
new output. Its owner can later combine it with other mature funds.

The wallet uses 15 passive decoys from the older period. No partner or
advance payment is required. The chain records the ring, the fee and a
renewal marker. The receiver decrypts and checks the exact amount, even
after restoring a backup made before payment, as long as the new output
is still retained and the wallet has its keys.

On the default v18 network, if a ring includes a large decoy and little room remains, the wallet
can sign a smaller public limit. For a limit of 150 and a fee of two,
the new receipt must contain between one and 148 atoms. The node checks
this in the serial proof. The separate master proof adds 1,049 bytes
to relay and master weight. Both travel in one submission.
**Renew early and check confirmation.** Another renewal or a prover
award may use the available room first. [How renewal works](src/transaction/RENEWALS.md)

The [v19 experiment](src/ledger/RENEWAL_CAPACITY.md) uses the same
commands on a fresh isolated chain. Its public budget always accommodates
funded renewals. A conversion can reduce every surviving receipt at the
cut, including new ones. A three-atom receipt retains enough to renew
for two atoms and leave one. The resulting one-atom receipt cannot
fund another renewal by itself.

### How does a cutoff happen?

Accepting master **691,200** triggers the first cut on that strand.
The [node](src/ledger/mod.rs) validates the last eligible renewals and
rewards, discards masters 1 through 345,600 with their slave blocks,
and seals the boundary. All unspent outputs in the discarded history
expire. The surviving masters keep their numbers.

**Block 1 follows block 691,200.** Genesis keeps zero. The
next master reuses the first free number and names the sealed parent.
The subsidy drops once, even though the block numbers repeat.

### One strand across five cuts

| Cut at end of month | Masters retained after the cut | Next master number |
|---:|---|---:|
| 32 | 345,601 → 691,200 | 1 |
| 48 | 1 → 345,600 | 345,601 |
| 64 | 345,601 → 691,200 | 1 |
| 80 | 1 → 345,600 | 345,601 |
| 96 | 345,601 → 691,200 | 1 |

Every cut leaves 345,600 masters plus genesis. The next master brings
the count to 345,601. Each [signed payment](src/transaction.rs) includes
the ID of the last master before its period, distinguishing periods that
reuse block numbers.

### What if a payment misses the cutoff?

At the end of B the node clears payments signed for B from its
[mempool](src/node/admission.rs). An unconfirmed renewal leaves the
original A output to expire.
An ordinary payment that missed the cut leaves the sender's unspent B
outputs available for renewal in C. The intended recipient gets nothing.

<a name="wallets-and-swaps"></a>
## 🔁 Wallets and swaps

Ordinary payments stay on one strand. For a cross-strand swap, two
funded wallets use `offer`, `accept`, `fund` and `claim`. Each leg needs
at least two atoms and must leave a positive receipt after fees.
Use `offers NAME` and `swap NAME OFFER_ID` to follow settlement.

**Watch both clocks.** Each strand has its own refund height. A claim
or `refund` must confirm within the lock's funding period. The wallet
leaves a 20-master refund margin before rollover. An unsettled lock
cannot renew. Delays and reorganizations can interfere with recovery.
There is no background watcher.

Both parties can read the lock amount. Everyone can see the fee, lock ID,
deadline and shared condition linking the two legs. A claim reveals the
preimage. A claim or refund adds a 96-byte BLS12-381 point so validators
can check `locked amount = new credit + fee`.

<details>
<summary>🔐 Wallet files and recovery</summary>

Keep `.xad-expiry/master-pools-v18/` private. The [wallet](src/wallet/vault.rs) stages
encrypted data in `.pending` before replacing `.current` and keeps one
`.previous` backup. An interrupted save can leave a staging file that
blocks another save. Preserve all three files. A backup can lack recent
[swap state](src/wallet/swap.rs).

</details>

<a name="zerosync-across-eight-strands"></a>
## 🧾 ZeroSync across eight strands

A checkpoint records all eight tips, their positions and period seals.
A prover mines a SHA-256d header linked to the preceding checkpoint.
A recursive proof verifies the link, carries forward the cumulative
work and can include a proof of the public pool arithmetic. Nodes check
the recorded tips against the history named by the mining ticket. RandomX still selects the strand and determines native
[fork choice](src/node/choice.rs).

In five [v18 fresh-node runs](BENCHMARKS.md#fresh-node-sync), the median
time to sync 21 masters across eight strands was **6.221 seconds**.
Each run used one local peer and a warm RandomX engine. The timer covered
receipt verification and native replay. It excluded mining and proof
generation. A full post-cut history remains unmeasured.

### Who gets paid for a proof?

After the unpaid genesis receipt, a checkpoint must cover **at least
20 new masters across all strands combined**. A conservation batch also
needs at least 20. Each prover earns one atom per new master in its own
batch. The miner keeps the entire subsidy and fees.

Suppose ZeroSync covers 23 masters and the conservation prover checks 20.
Their rewards are 23 and 20 atoms. The remaining three can join a later
batch while the underlying records are still available. A checkpoint
without a conservation batch pays only the ZeroSync prover. Reusing an
already settled checkpoint pays neither prover.

One wallet can collect both rewards. In a [local run](BENCHMARKS.md#spending-both-rewards)
it received 20 atoms twice, waited for 60 confirmations, then sent
39 atoms in one payment and paid a one-atom fee.

Checkpoint `n` settles on strand `(n − 1) mod 8`, starting at `n = 1`.
A reorganization can remove its payout. Mining can continue without
a proof. Masters after the captured tips count toward the next proof.

For equal-work siblings, nodes prefer greater checkpoint coverage, then
more conservation work, then the lower checkpoint ID. A ticket signed
earlier can settle the smaller proof first. [Peer reputation](zerosync/PAID.md#mempool-and-relay) compares
public payment queues and uses verified checkpoint advances to break ties.
Private relay traffic stays out of that comparison.

### Where does the receipt live?

The first reference on each strand includes the full receipt in a
[dedicated slave](src/block/checkpoint.rs) before the coinbase. The
console stops including the receipt in new mining requests after settlement.
The [signed master](src/block.rs) commits to its bytes. Reusing the current
checkpoint requires a 32-byte ID and two 4-byte counts. The standalone
conservation proof stays off-chain. Nodes keep one 32-byte link in memory
per retained master to compare the proof with their own public accounts.

Nodes keep proof slaves for **4,320 masters per strand** by default,
about six days at target. [Retention rules](src/ledger/checkpoints.rs)
protect the active and last settled receipts and those needed for sealed
boundaries. Independent replay needs a copy of each missing slave.

### What happens at a cut?

A running node retains its 320-bit cumulative checkpoint work total.
On a [fresh node](zerosync/PAID.md#fresh-node-bootstrap), connect peers
and run `zerosync sync`. The node ranks settled receipts by cumulative
SHA-256d work, checks the opening boundaries and replays the retained
masters and slave blocks on all eight strands.
It matches tips and seals to the receipt and verifies settlement and the
remaining blocks before installing the ledger.

**Trust after a cut.** A fresh node assumes the strongest available
settled history is honest for the discarded portion. A receipt cannot
recheck discarded RandomX tickets or payments. If the checkpoint tips
are too old for the retained window, the node needs a newer settlement
or a locally pinned snapshot.

Use `zerosync` to inspect coverage and `save NAME` for a native snapshot
and validation pins. With the [CPU prover installed](zerosync/README.md#run-it),
launch `./zerosync/run.sh shell` and run `zerosync prove WALLET` with an
open wallet for the genesis proof. After it settles and 20 masters have
accumulated, the two operators can use separate wallets.

```text
zerosync conserve alice batch1 20
zerosync prove bob batch1
zerosync
```

Alice prepares `batch1.audit` with her public payout address. Bob checks
that file against the same settled parent and includes it in his next
proof. A new settlement can make a pending file stale. Run
`zerosync prove bob` to produce a checkpoint alone. Proving is manual.
[Checkpoint rules and payouts](zerosync/PAID.md)

<a name="supply-and-storage"></a>
## 🧮 Public supply and local storage

### Checking live supply after a cut

Run `supply all` to see the range of live backing across the eight
local tips. Together they have a **147,573,952.5896 XAD** ceiling.
Run `supply 2` for strand 2’s miner and prover issuance, the limits on
remaining and expired balances and the latest reduction. The node
replays the signed masters from genesis or the pinned boundary and
compares the result with its accounts.

Run `supply 2 live` to use only retained masters. This can give a wider
range when the initial balance is unknown. A renewal moves the same
hidden amount from the old pool to the new pool. It cancels out in
their sum. The previous period’s imports can still affect that sum.

```text
live backing = retained miner and prover issuance
             + value renewed from discarded history
             − reduction at the retained cut
```

Each strand caps live backing at **18,446,744.0737 XAD**. At a cut it
keeps room for 207,360 XAD of tail mining rewards and 1,935.36 XAD
for one maximum-span proof. Every accepted renewal must leave room
for scheduled miner rewards through the next cut. This keeps the
reduction calculable from public issuance in v18. In v19 the console
reports the excess of the public upper bound. Individual balances use
the [v19 conversion](src/ledger/RENEWAL_CAPACITY.md#what-a-receipt-is-worth).

The report also counts masters where some combination of the public
ranges could overdraw a pool. A positive count means the payment
records matter to the funding argument. It does not show inflation.

Wallet balances can be lower because of expiry and rounding. Some
receipts may still be immature.

[Public pool arithmetic](src/ledger/LIVE_SUPPLY.md) ·
[From a debit serial to the supply ceiling](src/ledger/CONSERVATION.md)

<details>
<summary>💾 Local storage and pruning</summary>

Local pruning changes which verified bodies a node keeps on disk.
Consensus expiry changes which outputs can be spent. Pruning keeps
signed masters, coinbases, wallet scan records and public checkpoint
statements. Balances and expiry deadlines stay the same. New blocks
always require full bodies.

| Command | Effect |
|---|---|
| `window all 720` | Keep the newest 720 masters' payment bodies per strand, about one day at target. |
| `window zerosync all 4320` | Set the six-day proof window on all eight strands. |
| `window zerosync 2 full` | Keep future proofs throughout strand 2's retained history. |
| `storage 2` | Show both windows and separate counts for local and pruned proof slaves. |
| `window 2 full` | Keep future payment bodies. Earlier pruned bodies remain absent. |
| `fetch 2 HEIGHT INDEX` | Check a slave against its signed master without retaining it. |
| `refill 2 HEIGHT` | Restore missing bodies inside their windows from connected peers. |
| `audit 2` | Recheck retained proofs using connected peers for any missing bodies. |

[Local validation pins](src/ledger/storage.rs) bind pruned records to
the rules used when the node validated them.

</details>

<a name="security-disclaimer"></a>
## 🛡️ Security and privacy limits

XAD is a research project. Its cryptography, parameters and combined
privacy properties have not been independently audited. Detecting all
hidden inflation under total cryptographic failure and proving every
forged authorization remain open research goals.

### Payment proofs

The [mempool](src/node/admission.rs) and [block validator](src/block.rs)
check the mandatory proofs. The [receiving wallet](src/output.rs) also
checks the opened amount against the output's binding and the protocol
ceiling.

| Check | What the node verifies |
|---|---|
| [CLSAG on Curve41417](src/crypto/clsag.rs) | Ring authorization and key images for detecting repeated spends |
| [Commitments and Bulletproofs+](src/crypto/range.rs) | Commitment balance including the public fee, and amount ranges |
| [Ordinary payments and swap funding](src/transaction/fail_stop/funding/compact.rs) | Selected credits match one-use serials and balance against outputs plus fee |
| [Private renewal](src/ledger/CONSERVATION.md#the-renewal-limit) | One older input funds the receipt plus the fee. The serial equations enforce any signed limit, which must match the master. |
| [Claims and refunds](src/transaction/fail_stop/funding/compact.rs) | The named lock is consumed once and its binding matches the new credit plus fee |
| [Public accounting](src/ledger/pools.rs) | Only scheduled miner subsidies and eligible prover payments add issuance |

The [BLS12-381 equations](src/transaction/fail_stop/algebra.rs) provide
a separate amount check. The [older detached proof argument](src/transaction/fail_stop/FUNDING.md#exact-scope-and-privacy)
covers a narrower claim than the current compact proof system.

<details>
<summary>🔎 Optional detached proofs</summary>

For supported payments, `funding relay` enables a separate proof exchange.
With two open wallets and mature funds, `pay-funded alice bob 0 600 1`
submits a payment. `funded bob 0` lists locally checked, unspent receipts
after confirmation. A private single-use invoice from `invoice bob` can
replace Bob's wallet name.

`funding miner` advertises verification. `funding off` clears the optional
cache and disables relay. Participating peers can see the opt-in. The
detached proof stays outside block storage, transaction fees and consensus.

</details>

### Ring privacy

Each horizon starts a new set of [ordinary decoys](src/select.rs). Once
the first reward of month 16 reaches 60 local confirmations, each ordinary
ring must draw from 16 distinct months. Renewals can repeat months.
Each renewal uses one real input and 15 passive decoys from the old period.

Fixed lengths remove one source of variation within each plain payment
type. Public rewards, fees and overlapping rings can still constrain
amounts and sources. If every possible input has the same known value,
an observer can compute the total after fees. A single output then
reveals its value.

### Reporting a verified failure

An invalid candidate is rejected before the ledger changes. If a node
detects inconsistent accepted balances, it repeats the accounting audit
and halts all eight strands on a confirmed mismatch. The 34-byte notice
identifies the strand and tip. Each receiving peer checks its own records
at that tip. A clean peer keeps running. The notice cannot establish which
copy of a damaged local record was originally correct.

Use `trail 2` to inspect the [funding trail](src/ledger/trail/mod.rs)
or `scan-for-scammers alice 2` for Alice's local view. A clean scan
alone cannot rule out hidden inflation.

The [safety verifier](src/safety.rs) accepts evidence that a confirmed
input used the key image of an output excluded from its possible sources,
or proof of knowledge of the discrete logarithm of the fixed amount
generator H. The second case establishes a failed assumption without
identifying how much money changed hands.

`prove-exclusion alice 2` searches retained history for the first kind
of evidence. **Publishing it links the output to its key image.** It
stays local until submitted with `report-proof HEX`. Each peer checks
the evidence independently. A peer missing the relevant history may be
unable to verify it. A node that verifies the proof halts payment relay,
block assembly and tip changes on **all eight strands**, then forwards
the evidence. Inspection remains available through `status`.

---

[🧪 Benchmarks and tests](BENCHMARKS.md) · [Private renewal rules](src/transaction/RENEWALS.md) · [🧾 ZeroSync guide](zerosync/README.md) · [🧮 Supply rules](src/ledger/LIVE_SUPPLY.md)
