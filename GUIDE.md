# XAD node and wallet guide

[Back to XAD](README.md) · [Benchmarks and tests](BENCHMARKS.md)

The examples use the default v14 node. Start with [a fresh local chain](#build-and-run).
The first session needs no wallet. The payment and renewal examples assume
you already have mature test funds on the selected strand.

[Sizes](#transaction-sizes) · [Run XAD](#build-and-run) · [Pay](#paying-an-offline-recipient) · [Fees](#sender-work-and-fees) · [Mine](#protocol) · [Expiry](#when-do-my-coins-expire) · [Renew](#renewing-a-balance) · [Swap](#wallets-and-swaps) · [ZeroSync](#zerosync-across-eight-strands) · [Supply](#supply-and-storage) · [Security](#security-disclaimer)

<a name="transaction-sizes"></a>
## 📏 Four fixed transaction sizes in v14

A plain payment has one exact length for each combination of inputs
and outputs, including change. The signed size includes every mandatory
proof and signature.

| Inputs → outputs | v12 bytes | v13 bytes | v14 bytes | Saved vs v12 | Minimum relay bid¹ |
|---|---:|---:|---:|---:|---:|
| 1 → 1 | 11,395 | 11,250 | **11,224** | 171 bytes | 1 atom |
| 1 → 2 | 16,240 | 16,076 | **16,039** | 201 bytes | 1 atom |
| 2 → 1 | 15,572 | 15,325 | **15,287** | 285 bytes | 1 atom |
| 2 → 2 | 20,417 | 20,151 | **20,103** | 314 bytes | 2 atoms |

**1 XAD and 1,000 XAD both take 20,103 bytes** in the [month-eight test](BENCHMARKS.md#same-size-payments-in-month-eight).
The 1 XAD payment returns one atom in change. The 1,000 XAD payment
returns one XAD. Both use two inputs and two outputs. The amount can
affect which inputs the wallet selects, but the length stays fixed
within each row. See the [wallet-to-block timings](BENCHMARKS.md#wallet-to-block)
for creation and validation costs.

¹ An empty queue asks for one atom per started 16 KiB. One atom is
0.0001 XAD. A busy queue can [ask for more](#sender-work-and-fees).

### Experimental v15

Run an isolated node with `cargo run --release --locked --features experimental-v15 -- status`.
The `--all-features` flag also selects v15. The
experiment uses `.xad-expiry/v15/`, separate snapshot formats and
incompatible transactions. Its [public tables](research/tx-sizes/README.md)
add 97,248 bytes over v14. The signed lengths for 1 → 1, 1 → 2, 2 → 1
and 2 → 2 are **10,414, 14,658, 14,477 and 18,720 bytes** respectively.
The changed setup and proof privacy still need independent review.

### Where the savings come from

For a 2 → 2 payment, v14 saves 48 bytes over v13. Encoding the two
sorted rings saves 12 bytes. Using the known order of the proof points
saves another 36. Nodes restore the original 16 members of each ring and
every compressed point before verification. Including v13's savings on
the header, rings, proof and CLSAGs, the total reduction is 314 bytes
from v12. No padding is needed.

The wallet keeps v12's input selection, change and decoy rules. The
[mixed-wallet test](BENCHMARKS.md#same-inputs-and-change) checks the
specific receipts left unspent and the exact change after confirmation.
Every private payment output proves the same range from one atom through
the strand capacity. No output inherits an amount interval from its ring.

The length still reveals the input and output counts. Ring
references, the fee and the work level remain public. Invoices,
swaps, ferry registrations and renewals have their own layouts.

<details>
<summary>🔬 Check the byte counts and reproduce the measurements</summary>

| Inputs → outputs | Packed conservation proof | Signed statement | Authorizations |
|---|---:|---:|---:|
| 1 → 1 | 8,728 bytes | 10,234 bytes | 990 bytes |
| 1 → 2 | 13,114 bytes | 15,049 bytes | 990 bytes |
| 2 → 1 | 11,590 bytes | 13,307 bytes | 1,980 bytes |
| 2 → 2 | 15,977 bytes | 18,123 bytes | 1,980 bytes |

The signed statement already includes the conservation proof. Each
input adds a 926-byte CLSAG and a 64-byte proof of serial possession.

```text
2 → 2 statement = 15,977 proof bytes + 2,146 other signed bytes
Full payment    = 18,123 + 2 × (926 + 64) = 20,103 bytes
```

After [setup](#build-and-run), run the tests from the project root.
The second test mines 60 RandomX masters and checks all four payments
through relay, block acceptance and synchronization between two nodes.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --features experimental-fail-stop,zerosync-prover --lib transaction::tests::privacy
cargo test --release --locked --offline --features experimental-fail-stop,zerosync-prover --lib wallet_to_block -- --ignored --nocapture
```

[Wire format](src/transaction/WORK.md#version-14-wire-format) · [Encoder and decoder](src/transaction/wire.rs) · [Size and privacy tests](src/transaction/tests/privacy.rs) · [Wallet-to-block test](src/node/payment_tests.rs)

</details>

<a name="build-and-run"></a>
## 🛠️ Build and run

> [!WARNING]
> **Experimental and unaudited.** Use disposable wallets and a fresh local
> chain. Upgrade every node together. v14 cannot read older payments.
> Keep earlier snapshots, validation pins, payment bodies and wallets
> with saved pre-v14 swap funding transactions separate.
> The default paid network also requires dedicated ZeroSync proof slaves
> and the [current checkpoint verifier](zerosync/PAID.md).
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

Node 0 starts with mining off. You can try these commands without a wallet.

| At the `xad>` prompt | What to look for |
|---|---|
| `status` | All eight strand tips, numbered 0 through 7 |
| `relay 2 16039` | A one-atom quote for 1 → 2 on an empty strand 2 queue |
| `relay 2 20103` | A two-atom quote for 2 → 2 on the same queue |
| `scale 2 691200` | The final 26.4000 XAD subsidy before the first cut |
| `scale 2 after-cut` | Block 1 again, now paying 0.6000 XAD |
| `supply 2 live` | The actual [public balances](#checking-live-supply-after-a-cut) on strand 2 |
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
   The final slave carries the coinbase that pays the miner and any prover.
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
| Miner priority | The [block builder](src/node/templates.rs) prefers the highest miner fee per byte among eligible payments. It deducts any registration burn first. |
| Work level | `work alice 2` selects level 2 for new payments. Reopening the wallet resets the level to 0. Existing signatures keep their level. |

Use `relay 2 20103 1` to quote a 2 → 2 payment at level 1 on strand 2.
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
<summary>📦 Block limits and the ferry exception</summary>

| Item | Limit |
|---|---|
| Embedded conservation proof | 16,384 bytes per proof |
| [Payment slave](src/block/packing.rs) | 65,536 bytes including its 12-byte header. A larger payment must travel alone and fit the block limit. |
| [ZeroSync slave](src/block/checkpoint.rs) | One packet up to 1 MiB plus a 12-byte header and a 4-byte length |
| Complete block | Dynamic limit with a 32 MiB absolute cap |

A block carrying one complete [ferry](#renewing-a-balance) and its
coinbase can reach 2 MiB at level 0 if overhead fits the baseline.
Mixed blocks use the normal limits. The lowest work level signed by
any of the 64 senders sets the allowance for the batch.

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

On the default network a single coinbase splits the subsidy and miner
fees across **16 outputs** as evenly as whole atoms allow. A positive
[prover reward](#who-gets-paid-for-a-proof) adds a 17th output for the
address in the proof. The table counts only miner subsidies.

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
> `coins alice 2`. A queued payment, a registration or a signature
> alone cannot save an output. An archive cannot restore expired funds.

### Renewing a balance

Both routes send one old output's entire converted value, less the fee,
to one address. There is no change. With no reduction, a five-atom fee
leaves **0.9995 XAD** from Alice's original XAD. The recipient can be offline.

| Choice | Public renewal | Ferry renewal |
|---|---|---|
| Self-payment | `renew-public alice 2 HEIGHT INDEX` | `renew alice 2 HEIGHT INDEX` |
| Pay Bob | `renew-public alice 2 HEIGHT INDEX bob fee 5` | `renew alice 2 HEIGHT INDEX bob fee 5` |
| Who must sign | The owner, with 15 passive decoys | All 64 seats in the batch |
| Registration | None | One atom burned per seat from current funds |
| Minimum settlement fee | Two atoms from the old receipt | Two atoms per old receipt, 128 atoms per ferry |
| Public information | Gross amount, fee and net amount during relay | Registered output references, aggregate debit and individual fees |

Replace `HEIGHT INDEX` with the pair shown for a renewable receipt by
`coins alice 2`. Omit the recipient to renew to yourself.

#### Renew independently and make the amount public

**Anyone who sees a public renewal learns the amount, even if it never
confirms.** A [public renewal](src/transaction/RENEWALS.md#public-solo-renewal)
needs no registration or current funds. It can still confirm in the last
master of the horizon. The wallet never switches to this route automatically.

A successful public submission stops future automatic boarding for that
output. Earlier signatures stay valid and a pending registration can
still confirm. Existing conflicts may prevent relay. Only one spend can
confirm on a branch.

#### ⛴️ Join a temporary ferry

A *seat* represents one old output. A *collector* gathers signed renewals
for one group of 64 seats. Keep the sending wallet open while it waits
for a match. Run `ferry status` to follow the request.

| Stage | What happens |
|---|---|
| 🎟️ Register | Prove control of the old output, solve 12 bits of work and pay for a seat. A confirmed, unused seat keeps its priority across rounds. |
| 🧾 Match | Every four masters the strand takes a snapshot. The snapshot and next master determine the oldest-first groups, two backup lists and four rings of 16. Each seat has at most three distinct choices. |
| ✍️ Sign | The wallet checks chain-derived rosters and signed work from collectors. The console favors complete disjoint groups, then fewer new signatures. Only complete batches enter relay. |
| ⛏️ Settle | The collector solves a 23-bit puzzle for the certificate, payments and current parent. The miner commits to the result in a RandomX ticket. Validators reconstruct the plan. |

**Why 65 seats can still produce only one ferry.** Two rosters suffice
to offer every compatible seat a place. They overlap, so only one group
can settle at a time. At exactly 64 seats, one absent signer can stall
the group. A [57-byte certificate](src/transaction/RENEWALS.md#how-wallets-agree-on-a-group)
lets nodes check the grouping. The certificate cannot establish who was
online or force anyone to sign.

**Start early.** The final registration must confirm at least three
masters before the cut. The last two masters offer the final settlement
opportunities. A confirmed registration stays paid even if no ferry
settles. The settlement miner receives the renewal fees. Proposing and
closing earn no separate reward.

**Privacy limits.** A collector with all shares learns the gross total
before mining. Anyone knowing 63 amounts can deduce the last one.
Readiness messages link seats to rosters, and overlapping rosters can
reveal more. [What the collector and the block reveal](src/transaction/RENEWALS.md#what-the-collector-and-the-block-reveal)

<details>
<summary>🎟️ Choose a roster, check cooperation or sponsor a seat</summary>

| Command | Purpose |
|---|---|
| `ferry cover 2` | Inspect the minimum number of rosters covering eligible seats and how many can settle together. Add a height to inspect confirmed certificates. |
| `ferry ready alice 2 HEIGHT INDEX` | Check readiness at a single collector and the time left. With the other 63 seats ready there, Alice holds the missing seat. |
| `ferry choices 2 HEIGHT INDEX` | Rank matching rosters and inspect verified neighbor receipts. |
| `ferry prefer alice 2 HEIGHT INDEX H I` | Require a companion on a queued, confirmed seat. Omit `H I` to clear the preference. |
| `ferry pool 2` and `ferry score alice` | Compare public batches and local observations of each collector. |
| `ferry leave alice 2 HEIGHT INDEX` | Stop future signing. Earlier signatures remain valid. |

A signed readiness notice proves control of a seat and signals interest.
It cannot spend funds. The wallet counts duplicate reports once. Even
64 ready seats still need 64 payment signatures, closure and confirmation.

At 63 or 64 ready seats, the wallet can compare [neighbor receipts](src/transaction/RENEWALS.md#miner-cooperation).
Each acknowledging neighbor checks the same roster, solves a 12-bit
puzzle and signs the result. One operator can run several keys. A receipt
adds no passengers.

The wallet uses [local collector history](src/transaction/RENEWALS.md#local-coordinator-history)
to limit signing to at most three different lists per output per session.
The queue, scores and signing limits disappear on exit. Check earlier
submissions before retrying.

If Alice has only old receipts, `renew alice 2 HEIGHT INDEX payer carol registration-fee 3`
uses Carol's current funds to register. One atom burns and the remaining
two go to the registration miner. Use `ferry register alice 2 H1 I1 H2 I2`
to register two seats together. Each old receipt must cover its own
settlement fee and leave at least one atom.

</details>

<details>
<summary>♻️ Manual proposals and independent submissions</summary>

| Who | Console command | Action |
|---|---|---|
| Miner | `ferry seats 2` | List unused seats by registration height. |
| Miner | `ferry propose 2 HEIGHT INDEX [CHOICE]` | Send a roster to neighbors and print the signed invitation. |
| Owner | `ferry review alice 0 2 HEIGHT INDEX HEX` | Verify node 0's assignment, work and neighbor receipts. |
| Owner | `ferry join alice 0 2 HEIGHT INDEX` | Pin node 0 as the collector for a confirmed seat. |
| Owner | `renew-share alice 2 HEIGHT INDEX [TO] [fee FEE]` | Return a signed submission. Insert `roster HEX` before the recipient to supply a specific roster. |
| Collector | `renew-add HEX` | Verify a submission and show the directory ID and count. |
| Collector | `renew-close 2 DIRECTORY` | Solve the closing proof after 64 submissions. |
| Collector | `renew-submit 2 DIRECTORY` | Verify and relay a complete batch. |
| Miner | `merge prepare SEED_HEX`, `merge load DIFF_HEX BLOCK HASHING`, `merge try NAME NONCE` | Prepare and try a ticket after public relay. |

After a missed manual batch, repeat `renew-close` and `renew-submit` on
the new parent. `renew-drop 2 DIRECTORY` discards local batch state.
Previously sent signatures remain valid. [Full renewal guide](src/transaction/RENEWALS.md)

</details>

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
original A output to expire. A confirmed registration fee stays paid.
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

Keep `.xad-expiry/` private. The [wallet](src/wallet/vault.rs) stages
encrypted data in `.pending` before replacing `.current` and keeps one
`.previous` backup. An interrupted save can leave a staging file that
blocks another save. Preserve all three files. A backup can lack recent
[swap state](src/wallet/swap.rs).

</details>

<a name="zerosync-across-eight-strands"></a>
## 🧾 ZeroSync across eight strands

A checkpoint records all eight tips, their positions and period seals.
A prover mines a SHA-256d header linked to the preceding checkpoint.
A recursive proof verifies the link and carries forward the cumulative
work. Nodes check the recorded tips against the history named by the
mining ticket. RandomX still selects the strand and determines native
[fork choice](src/node/choice.rs).

**Measured on a short history.** In five [fresh-node runs](BENCHMARKS.md#fresh-node-sync),
the median time to sync 21 masters across eight strands was **6.250 seconds**.
Each run used one local peer and a warm RandomX engine. The timer covered
receipt verification and native replay. It excluded mining and proof
generation. A full post-cut history remains unmeasured.

### Who gets paid for a proof?

After the unpaid genesis receipt, a proof must cover **at least 20 new
masters across all strands combined**. Settlement pays the address in the
proof **one atom per newly covered master**, once. A proof covering 23 earns
23 atoms. A repeat reference earns zero. The miner keeps the usual subsidy
and miner fees.

Checkpoint `n` settles on strand `(n − 1) mod 8`, starting at `n = 1`.
A reorganization can remove its payout. Mining can continue without
a proof. Masters after the captured tips count toward the next proof.

When eligible proofs compete, nodes prefer greater coverage and then
the lower checkpoint ID. A previously bound ticket can settle the smaller
proof first. [Peer reputation](zerosync/PAID.md#mempool-and-relay) compares
public payment queues and uses verified checkpoint advances to break ties.
Private relay traffic stays out of that comparison.

### Where does the receipt live?

The first reference on each strand includes the full receipt in a
[dedicated slave](src/block/checkpoint.rs) before the coinbase. The
[signed master](src/block.rs) commits to its bytes. Reusing the current
checkpoint requires a 32-byte ID and an 8-byte coverage count.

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
open wallet. Proving is manual. [Checkpoint rules and payouts](zerosync/PAID.md)

<a name="supply-and-storage"></a>
## 🧮 Public supply and local storage

### Checking live supply after a cut

Run `supply all` for the total live backing across the eight local tips
and its **147,573,952.5896 XAD** ceiling. Run `supply 2` for strand 2's
retained issuance, burns, remaining atoms and latest cutoff losses.
Both commands replay the public master amounts from genesis or the
retained boundary and compare the result with the node's accounts.

Run `supply 2 live` to rebuild strand 2's public balance from retained
masters. Each strand tracks one pool for the previous period and one
for the current period. A renewal transfers the gross amount between
them. The fee comes out of that amount. Neither pool may go negative.

```text
live backing = retained miner and prover subsidies
             + gross renewals imported from discarded history
             − retained registration burns
             − reduction at the retained cut
```

Renewals between two visible periods cancel out. Each strand caps live
backing at **18,446,744.0737 XAD**. The default network reserves 207,360 XAD
for the next period's miner subsidies and 1,935.36 XAD for one maximum-span
proof. If expiry frees too little room, a proportional reduction applies to
surviving outputs, including renewed ones. Each output rounds down to
whole atoms. The public balance includes immature funds and can include
rounding residue. [Public pool arithmetic](src/ledger/LIVE_SUPPLY.md) ·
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
| [Public renewal](src/transaction/expiry.rs) | One signed receipt matches the disclosed old pool debit after conversion and rounding |
| [Ferry](src/transaction/renewal.rs) | All 64 members reconcile with the aggregate old pool debit |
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
[detached proof](src/transaction/fail_stop/funding/benchmark.rs) stays
outside block storage, transaction fees and consensus.

</details>

### Ring privacy

Each horizon starts a new set of [ordinary decoys](src/select.rs). Once
the first reward of month 16 reaches 60 local confirmations, each ordinary
ring must draw from 16 distinct months. Public renewals can repeat months.
A ferry uses four disjoint rings of 16 registered outputs. All 64 seats
spend when the ferry confirms.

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

[🧪 Benchmarks and tests](BENCHMARKS.md) · [⛴️ Ferry protocol](src/transaction/RENEWALS.md) · [🧾 ZeroSync guide](zerosync/README.md) · [🧮 Supply rules](src/ledger/LIVE_SUPPLY.md)
