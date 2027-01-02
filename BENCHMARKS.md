# 🧪 XAD benchmarks and tests

[Back to XAD](README.md) · [Payment sizes](#wallet-to-block) · [ZeroSync](#zerosync) · [Test suite](#test-suite)

**XAD runs v19 only.** Timings and byte counts marked v18 describe
archived runs. Their blocks and proofs cannot be replayed as v19 data.
For current renewal rules and measurements, see
[v19 renewal capacity](src/ledger/RENEWAL_CAPACITY.md#measurements).

Restore the [local tests and demos](README.md#local-tests-and-research) first.
Run commands from the repository root with [build dependencies](README.md#build-and-run)
and locked Cargo packages available locally. Use two workers and run
one command at a time.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
```

## Wallet to block

The wallet-to-block test checks the exact
signed sizes on the paid network. [Version 16](src/transaction/WORK.md#version-16-wire-format)
retains 16-member rings, serial possession proofs, conservation checks
and Bulletproofs+. The funding proof is included in each total.

| Inputs → outputs | Packed proof | Other bytes | Signed v16 | Saved vs v14 | Empty queue bid |
|---|---:|---:|---:|---:|---:|
| 1 → 1 | 7,915 | 2,496 | **10,411** | 813 | 1 atom |
| 1 → 2 | 11,728 | 2,925 | **14,653** | 1,386 | 1 atom |
| 2 → 1 | 10,775 | 3,697 | **14,472** | 815 | 1 atom |
| 2 → 2 | 14,589 | 4,126 | **18,715** | 1,388 | 2 atoms |

Total bytes cover the serialized transaction in its payment slave.
Slave headers, checkpoint receipts and coinbase outputs are separate
block data. The optional detached proof travels separately. The
2 → 2 transaction exceeds the 16 KiB [relay band](src/node/RELAY.md).
The consensus minimum for an ordinary payment remains one atom.

The test replays the 20-master checkpoint batch on seven strands,
then mines 60 RandomX masters on strand 1. Each row starts from
the same ledger and spends mature rewards in its own block at height 61.
The 2 → 2 block settles both prover rewards. Even with the combined
receipt, it fits in the 300,000-byte base block allowance at work level zero.
The timers printed by the test measure wallet creation and validation
of the decoded transaction. They exclude relay, mining, block acceptance
and synchronization. The 1 → 1 payment includes first-use setup.

After the two nodes synchronize, the test checks balances, key images,
prover issuance and mempool removal. Both nodes reject a second spend
of the inputs.

```sh
cargo test --release --jobs 1 --locked --offline --lib wallet_to_block -- --ignored --nocapture --test-threads=1
```

### Where the remaining bytes go

The independent layout test checks
the following components of a two-input, two-output payment.

| Component | Bytes |
|---|---:|
| Conservation evidence, compressed points before packing | 14,688 |
| [Proof prefix packing](src/transaction/fail_stop/funding/compact/packed.rs) | −99 |
| **Packed conservation proof** | **14,589** |
| Header and counts, ring references, input fields, outputs, nonce, Bulletproofs+, length and policy tag | 2,146 |
| Two CLSAGs and two serial possession proofs | 1,980 |
| **Signed transaction** | **18,715** |

At `de0192b` the v15 format used 14,594 bytes for the same proof.
The v16 prefix code saves five bytes. It keeps all 118 G1 and 94 G2
points and the same setup. Even the 306 unmodified 46-byte tails by
themselves take 14,076 bytes. This limits what prefix packing can do.

With the other 4,126 bytes unchanged, the 16 KiB relay band leaves
12,258 bytes for conservation. Reaching it would require saving another
2,331 bytes. The [payment privacy requirements](src/transaction/WORK.md#payment-privacy-requirements)
apply to every row. The local archive includes the earlier measurements
in `research/tx-sizes/README.md`.

### Same inputs and change

The wallet test gives a buyer four mature
receipts worth 8,250, 500, 500 and 16,499 atoms in ledger order. Each
payment starts from that same balance. Both versions spend the 8,250
and 16,499 atom receipts in all four cases, including the first where
the final receipt alone could cover the payment and fee.

| Sent in atoms | Fee | Change in atoms | v12 bytes | v16 bytes |
|---:|---:|---:|---:|---:|
| 16,497 | 2 | 8,250 | 20,417 | 18,715 |
| 16,496 | 2 | 8,251 | 20,417 | 18,715 |
| 16,997 | 2 | 7,750 | 20,417 | 18,715 |
| 16,998 | 2 | 7,749 | 20,417 | 18,715 |

The v12 measurements use the same four requests at `12dad73`. The v16
test confirms each transaction on a separate branch, checks that the
two original 500-atom receipts remain unspent and verifies the new change.
Each payment saves **1,702 bytes** from v12 and **1,388 bytes** from v14.

```sh
cargo test --release --jobs 1 --locked --offline --lib compact_payments_include_their_proofs_in_slaves
```

### Same-size payments in month eight

The month-eight tests use synthetic
parents. The first example holds the ring, the input, the work level and
the fee fixed. Every possible source is a public 16,500-atom miner share.
The fee is one atom.

| Sent in atoms | Change in atoms | Signed bytes |
|---:|---:|---:|
| 16,499 | None | 10,411 |
| 1 | 16,498 | 14,653 |
| 10,000 | 6,499 | 14,653 |
| 16,498 | 1 | 14,653 |

The wallet signs each case against the same parent. Only one could be
confirmed. One output fixes the amount exactly. With two positive
outputs, the equation `sent + change = 16,499`
admits **16,498** ordered splits. Only three of those splits are signed
in this test. Their transaction IDs differ. No distribution of real
payments or success rate for amount inference is assumed.

A second example uses two different rings of private inputs. Both
2 → 2 transactions pay a two-atom fee.

| Sent | Change | Packed conservation proof | Signed payment |
|---|---|---:|---:|
| 1,000 XAD | 1 XAD | 14,589 bytes | 18,715 bytes |
| 1 XAD | 1 atom | 14,589 bytes | 18,715 bytes |

In this second example, ring references occupy 58 bytes per
input for these payments and for mature rewards at height 61. The same
test module covers all four sizes at the final height with a nonzero
scale shortfall. In every case the shortfall field takes four bytes.

The million-XAD test signs two alternative payments from the same
synthetic private input of 1,000,002.0001 XAD. The fee is one atom.
Both use the same 16 sources, one input and two outputs.

| Recipient decrypts | Sender decrypts as change | Signed bytes |
|---|---|---:|
| 1 XAD | 1,000,001 XAD | 14,653 |
| 1,000,000 XAD | 2 XAD | 14,653 |

Both transactions pass decoding and verification. Given the same
incoming balance, the [encoded master accounts](src/pool/mod.rs)
match byte for byte. The only increase comes from the scheduled
subsidy. Neither payment requires an advance declaration. This
comparison covers the accounting fields, not the complete master
or the ability to infer an amount from other evidence. The test
supplies the input directly and does not mine its history.

```sh
cargo test --release --jobs 1 --locked --offline --lib transaction::tests::privacy -- --test-threads=1
```

For the format limits, see [Transaction sizes](README.md#transaction-sizes).
For the rule that determines the work level, see [Sender work and fees](README.md#sender-work-and-fees).

### Other transaction types

These are signed sizes for specific fixtures. The invoice row excludes
the optional detached attachment. Each solo renewal spends one old
receipt with a 16-member ring.

| Fixture | Signed v16 bytes |
|---|---:|
| Invoice with change | 14,685 |
| Swap claim | 7,097 |
| Swap refund | 7,065 |
| Solo renewal | 10,411 |
| Solo renewal with conversion after a reduction | 15,300 |

Both renewals travel as a single signed transaction. A master uses
78 bytes of pool fields for one or more renewals.

```sh
cargo test --release --jobs 1 --locked --offline --lib -- --test-threads=1 full_history_optional_attachment_and_respend payment_and_swap_settlement transaction::renewal
```

## Renewal capacity

The [v19 capacity argument](src/ledger/RENEWAL_CAPACITY.md#why-the-room-check-passes)
covers every otherwise valid, funded renewal. In the [four-cut
simulation](src/ledger/RENEWAL_CAPACITY.md#measurements) the public
budget admitted all 62,193,656 funded requests. A separate service
limit of 20 renewals per master left 5,530,390 queued at month 48.

<details>
<summary>Archived v18 comparison with the earlier capacity rule</summary>

The measurements below used the former signer-selected ceiling and
the v18 reserve. They describe the experiment that motivated v19.

### Two signed renewals

A local test started two branches with 150 atoms of room, ample mature
backing and a ring ceiling of 200. The first owner renewed 100 atoms,
paying two in fees. The recipient received 98 on both branches.

| First signed ceiling | Remaining public room | Next owner renewing 50 |
|---:|---:|---|
| 150 | 0 | Wallet refused to sign |
| 100 | 50 | Confirmed, recipient received 48 |

The wallet automatically chose 150. For the control, the same owner
signed against a 100-atom quote with identical source records and
submitted that transaction where 150 was available. Both proofs
passed validation. The test used a sparse parent, simulated ticket
work and single-strand ledger validation for the second block.

### First cutoff at month 32

On one simulated strand, 90% participation produced 5,597,823 requests
by the first cutoff. They totaled 8,210,452.1430 XAD against room for
9,113,608.7137 XAD. The [public upper bound](src/ledger/LIVE_SUPPLY.md#checking-a-candidate)
reached that limit after 5,523,249 simulated acceptances. Only one
needed the extra proof. The remaining 74,574 requests could all
have fit with exact accounting.

Each row uses seed 202701, steady arrivals and room to process up to
20 renewals per master. Participation is the probability that an eligible
**receipt** requests renewal. The denominator is the number of requests.
No request was left in the queue in these rows.

| Splits per eligible master | Participation | Requests | Blocked by capacity | Share blocked |
|---:|---:|---:|---:|---:|
| 0 | 100% | 5,529,600 | 6,201 | 0.1121% |
| 2 | 50% | 3,110,319 | 0 | 0% |
| 2 | 80% | 4,976,403 | 0 | 0% |
| 2 | 88% | 5,473,414 | 0 | 0% |
| 2 | 89% | 5,535,381 | 12,132 | 0.2192% |
| 2 | 90% | 5,597,823 | 74,574 | 1.3322% |
| 2 | 100% | 6,220,680 | 697,431 | 11.2115% |
| 4 | 80% | 5,529,372 | 6,037 | 0.1092% |

With two splits, seeds 202701 through 202703 gave zero capacity
refusals at 80% and 1.3299% to 1.3480% at 90%. The four-split row
shows why the participation percentage alone cannot predict the result.

With equal miner shares, the first row leaves only 3,637 atoms, too
little for another 16,500-atom receipt.
With two splits and 100% participation, the requests together exceed
the budget by 10,231.2863 XAD. Public bounds stop renewals much earlier.
Each refused receipt would fit individually alongside the accepted set,
but accepting all of them would be impossible.

Splitting a reward creates two receipts. Each can have a public limit
close to the original reward. The [shared limit](src/pool/splits.rs)
can tighten the bound within one master. When owners renew in different
masters, both upper bounds can accumulate. The wallet can sign a tighter
limit for its own renewal. It cannot retroactively tighten earlier ones.

### Later cutoffs and waiting time

With two splits and 50% participation, all 19,051,267 requests across
months 32, 48, 64 and 80 succeeded in the steady run. Moving half the
first window’s requests into its final month left **36.11%** waiting at
expiry. The public capacity check refused none.

At 80% participation, the steady workload outgrew the assumed 20 slots
per master. The shares still waiting at the four cutoffs were **0%,
22.85%, 34.22% and 34.20%**. Raising the assumed service rate to 25
reduced the month-48 queue to 3.56%. These are queue outcomes under
chosen service rates. XAD packs by bytes, fees and sender work. It has
no fixed 20-renewal limit.

To isolate the monetary check, a second run let every request reach
that check before expiry. The table shows the share refused by the
public capacity rule with two splits per eligible master.

| Participation | Month 32 | Month 48 | Month 64 |
|---:|---:|---:|---:|
| 80% | 0% | 0% | 0% |
| 90% | 1.33% | 0% | 0% |
| 100% | 11.21% | 6.96% | 12.02% |

This comparison required up to 50 renewals in a master. It isolates
accounting pressure without asserting that a miner can pack that many
at the default work level. More confirmations also create more receipts
that owners can renew again at the next cutoff.

### How to interpret the simulation

Each period has 345,600 masters. Starting at the 61st master of each
period, each ordinary split spends a distinct mature miner share and
pays a one-atom fee. The two output amounts follow a random split with
at least three atoms each. Renewals pay two atoms. The model samples
15 distinct decoys using the wallet’s reward or payment preference,
carries receipt limits and fees forward, and expires unrenewed outputs.
The rows above assume no prover rewards. Each generated master passes
the public accounting replay. The [current replay](src/zerosync/protocol/money.rs) uses v19.

The workload is synthetic. It approximates ordinary payment ring ages
and assumes valid funding, a stable chain and a queue that retries in
arrival order. It does not execute signatures, full payment validation,
relay or byte-level mining. These are conditional results, with no
measured failure rate for real wallets. The [local archive](README.md#local-tests-and-research)
contains the simulator, additional seeds, service rates, prover payouts
and raw results in `research/renewal-frequency/`.

</details>

## Signed subtemplates across strands

**Experimental only.** XAD v19 uses [local template review](src/node/templates.rs).
This experiment tested a stronger rule inspired by
[Honest Mining](https://github.com/BawdyAnarchist/Monero-Simulator/issues/1)
in a disposable build with a different wire format.

A peer signs an announcement. A miner can then publish one complete
transaction in a signed master. The experimental field costs eight
bytes plus the transaction, capped at 32 KiB of payload. Publication
alone pays no fee and spends no input.

The validator looks at the exact parent and then the seven other
masters referenced by the ticket, in cyclic strand order. The first
eligible proposal must appear in the block. A proposal from another
strand counts only if it names the same target parent.

| Local Rust test | Result |
|---|---|
| Parent published a 14,653-byte payment | A node with an empty mempool rejected omission and accepted the payment alongside another one. |
| Strand 1 published a 10,411-byte renewal for strand 0 | A ticket referencing the proposal required inclusion. The recipient received 98 atoms after fees. |
| A ticket predated the same proposal | The node accepted the block without the renewal. |

The payment test used deterministic test work. The renewal test used
RandomX and a sparse starting ledger. Both passed. Lean 4.12.0 checked
23 theorems about the model. The proofs assume correct validation of
the signed records. They cannot guarantee that a miner publishes a
request or that a reorganization preserves its parent.

### Visibility in the next master

In 200,000 synthetic trials, one eligible request waited for the next
master on its strand. Each master independently picked a uniform strand.
With probability 10%, its producer included the request on the target
strand or published it on another strand. Only the latest proposal
on each side strand could count.

| Chance the ticket references each latest side tip | Calculated inclusion | Simulated inclusion |
|---:|---:|---:|
| 0% | 10.00% | 9.91% |
| 50% | 24.27% | 24.29% |
| 100% | 35.93% | 35.85% |

The model assumes independent visibility, no competing requests and
no reorganizations. The 10% describes producer behavior on the retained
chain. These results give no security threshold for adversarial hashrate.

With the matching [local archive](README.md#local-tests-and-research)
and offline tools, run the checks sequentially. The simulation uses
seed 1908.

```sh
bash research/subtemplates-v19/check.sh
python3 -B research/subtemplates-v19/visibility.py
bash research/subtemplates-v19/native.sh
```

## ZeroSync

These [local measurements](zerosync/PAID.md#timing-and-limits)
separate capture, proving, receipt verification and native replay. Each
operation answers a different performance question.

### Capture and restore

The v18 timing example starts with 20 masters and a settled genesis
receipt. The native snapshot occupied **315,464 bytes** plus **512 bytes**
for validation pins. A second worker was running release tests or
building the default node during this measurement.

| Operation | Time | Sample |
|---|---:|---|
| Capture all eight tips for proving | 418 µs | Median of 101 runs |
| Prepare the public inputs for 20 conservation rows | 4.43 ms | Median of 101 runs |
| Encode the native snapshot in RAM | 203.42 ms | Median of 101 runs |
| Restore and validate the snapshot | 5.40 s | Single run |
| Import and verify the combined successor receipt | 48.84 ms | Single run |

### Fresh node sync

**Median 6.221 seconds for 21 masters across all eight strands.** The
combined v18 receipt covered 20 masters on seven strands. Strand 1
settled it and paid both provers with the 21st master. Each of five
fresh nodes used one local peer and a warm RandomX engine.

The timer included receipt verification and replay through all eight
tips. It excluded setup, mining and proof generation. This short history
ends before the first cut. A fresh node after a cut still has to replay
all retained masters and their slave blocks. The time for a full
production-length cutoff remains unmeasured.

### Generating receipts

The v19 CPU run used the pinned guest, real RandomX tickets and
disposable wallets. The example imported each generated receipt,
mined its settlement and checked the wallet balances. The times below
measure proof generation in one run. They exclude the separate search
for checkpoint work.

| v19 work | New masters | Proving | User cycles | Packet bytes |
|---|---:|---:|---:|---:|
| Unpaid genesis | 0 | 170.07 s | 47,826 | 209,552 |
| Conservation contribution, off-chain | 20 | 249.04 s | 169,262 | 208,554 |
| Combined checkpoint | 20 + 20 | 268.24 s | 74,249 | 208,807 |

The settling block measured 214,630 bytes. Its coinbase paid 264,000
atoms to the miner and 20 to each prover. The node reported zero further
payment for that receipt. Reproduce this run with
`./zerosync/run.sh prove-demo` and the [local tools](zerosync/README.md#run-it).
Addresses, tickets, proof sizes and timings vary.

#### Archived measurements

The v18 CPU run produced a separate proof of conservation and verified
it inside the next checkpoint. The last two rows show competing
checkpoints from the same parent. A paying master includes just the
winning packet.

| v18 work | New masters | Proving | User cycles | Packet bytes |
|---|---:|---:|---:|---:|
| Unpaid genesis | 0 | 274.72 s | 47,826 | 211,326 |
| Conservation contribution, off-chain | 20 | 468.47 s | 169,062 | 210,512 |
| Combined checkpoint | 20 + 20 | 464.01 s | 74,249 | 210,583 |
| Wider sibling using the same contribution | 21 + 20 | 456.46 s | 74,249 | 211,061 |

The 20 + 20 run covered the same 20 masters twice, once per role.
The SHA-256d search took 0.28 seconds. The settling block measured
216,406 bytes with its signed master, proof slave and coinbase. It paid
264,000 atoms to the miner and 20 atoms to each prover. The first
conservation proof and the combined receipt were produced in sequence.
The wider sibling checked one more master after 0.45 seconds of nonce
search. Its 216,884-byte block paid 21 atoms to ZeroSync and 20 to
conservation on a separate local branch.

A second run continued from the 21 + 20 settlement. It added 20 masters,
including the master that paid for the first batch. Conservation caught
up by checking those 20 and the one outstanding master. The new receipt
paid **20 + 21**. An immediate repeat paid zero and occupied 5,191 bytes.
After snapshot restore the two provers had earned 41 atoms each across
the branch, with 43 native masters mined and 41 covered by each role.

| Work on the next batch | Proving | User cycles | Packet bytes |
|---|---:|---:|---:|
| Conservation, 21 public rows | 443.29 s | 174,624 | 209,968 |
| Combined, 20 checkpointed masters and 21 rows | 455.58 s | 74,071 | 211,031 |
| ZeroSync alone, same parent and tips | 373.07 s | 57,891 | 211,276 |

**One receipt or two?** On the same eight tips, the ZeroSync-only packet
and the conservation contribution totaled **421,244 bytes**. The combined
packet was **211,031 bytes**, 49.9% smaller. This compares the two existing
files with the combined packet. An independently payable second receipt
would also need its own settlement rules and framing.

The ZeroSync-only block measured 216,810 bytes. The combined block
measured 216,854. The second payment added a 289-byte output and the
compressed receipt happened to shrink by 245 bytes. Packet size varies,
so the 44-byte difference between these two blocks is specific to this
sample. The ZeroSync-only branch paid 20 atoms, left 22 public rows
unpaid and did not displace the settlement on the other branch.

For a separate encoding comparison, the [compact codec](src/zerosync/seal.rs)
repacked an existing v17 sample from 280,462 to 210,806 bytes, restoring
all 55,667 original seal words. This measures a **24.8% reduction** on
the same input. Current nodes require v19 packets.

Earlier measurements follow. Each pair used one CPU core and the same
settled genesis receipt.
The v17 prover ran at low priority while a second worker checked tests
or Lean proofs. Every run verified the full 264,000-atom miner payment
and a separate prover payment of one atom per newly covered master.

| Master format | New masters | SHA-256d search | Recursive proving | Packet bytes |
|---|---:|---:|---:|---:|
| v17 | 20 | 0.39 s | 504.90 s | 280,462 |
| v17 | 21 | 1.61 s | 437.17 s | 280,460 |
| v16 | 20 | 1.93 s | 453.42 s | 280,462 |
| v16 | 21 | 0.30 s | 440.05 s | 280,464 |

The nonce search varies with luck and difficulty. Each recursive proof
covers all eight tips. These samples give no steady-state proving rate.
The batches contain no renewals. The ZeroSync packet is separate from
the mandatory proof in a renewal transaction.

### Spending both rewards

In a separate v18 run, one wallet earned 20 atoms for each role in a
single coinbase. It saw 40 atoms immediately and could spend zero.
After [60 confirmations](src/node/MATURITY.md), a single Send spent
both outputs. The recipient received 39 atoms and the miner collected
one atom in fees. The **14,477-byte** payment had two inputs and one
output in the v15 format.

The CPU prover produced a 209,341-byte contribution and a 211,503-byte
combined receipt. The test recorded the 61 signed blocks on the paying
strand and checked that a new request could reconstruct all 61 public
rows. The original signed spend now tests rejection of the old encoding.

A separate run with payment format v16 produced a 209,845-byte
contribution and a single 211,975-byte combined receipt. Those sizes
depend on the run. The signed spend uses **14,472 bytes**. The full
61-block recording grew from 543,417 to 543,884 bytes because the
independently generated receipt grew by 472 bytes while the signed
payment shrank by five. Use the payment bytes in its slave to compare
the two codecs. Replay the new recording without running a prover
with this command.

```sh
cargo test --release --jobs 1 --offline --locked --features zerosync-prover \
  --test rolling_proof replay_spend_of_the_two_reward_slots
```

### What the receipt adds to the chain

The measured 20 + 20 example adds **211,215 bytes** to a quiet master
of 5,191 bytes. That is one 210,583-byte packet, 54 bytes of summary and
framing, and two 289-byte rewards. Every normal ticket already reserves
40 bytes for the ID and counts. A contribution adds no second proof slave.

The following estimates hold that packet size fixed and assume 5,760
masters a day, full coverage, two unreduced awards per settlement, and
no competing receipts on other strands. MB is decimal. Only the first
batch size was measured in this example.

| Masters per settlement | One copy per batch | A copy on all eight strands |
|---:|---:|---:|
| 20 | 60.83 MB/day | 485.47 MB/day |
| 100 | 12.17 MB/day | 97.09 MB/day |
| 500 | 2.43 MB/day | 19.42 MB/day |

For each row, divide 5,760 by the batch size and multiply by
`copies × (210,583 + 54) + 578`. The console stops attaching a
checkpoint once it has settled. Before settlement, other strands can
carry a copy. Competing offers, reward reductions and local pruning
change the result. These estimates exclude payments, baseline masters,
peer relay and the operator's off-chain proof exchange.

The [local index](src/ledger/conservation.rs) stores a 32-byte link
per retained master. The links alone take 88.47 MB at 345,600 masters
per strand across eight strands and about 176.95 MB just before a
simultaneous cutoff. They are rebuilt on replay. The sealed opening
stores one 32-byte link per strand.

### Pruning a proof slave

The v18 genesis packet occupies 211,326 bytes. Its slave occupies
211,342 bytes with the header and length. After pruning, its local record
uses 1,212 bytes, including the 1,196-byte public journal. This saves
**210,130 bytes** of encoded ledger data for that slot. Snapshot framing, validation
pins and the signed master are outside this comparison.

The default window is 4,320 masters per strand. To exercise the exact
cutoff with simulated strand selection and real signatures, run

```sh
cargo test --release --locked --offline --lib default_window_expires_at_exactly_4320_later_masters -- --ignored
```

### Local measurements

With the [local ZeroSync toolchain](zerosync/README.md#run-it) installed,
choose the command for the operation you want to measure.

| Command | Scope |
|---|---|
| `./zerosync/run.sh timings` | Capture, snapshot, restore, receipt import and eight-strand sync |
| `./zerosync/run.sh demo` | Verify saved receipts and check all three payments |
| `./zerosync/run.sh prove-demo` | Generate genesis and a 20-master successor with disposable wallets |
| `./zerosync/run.sh test` | Run the focused paid checkpoint checks |

## Test suite

This command replays the archived receipts and runs the longer payment,
packing and pruning tests. It skips the separate benchmark, parameter
generators and the three CPU jobs that create new proof fixtures.

```sh
cargo test --release --locked --offline --all-targets --all-features -- \
  --include-ignored --skip benchmark --skip generate_radix_parameters \
  --skip record_rolling --skip record_checkpoint_only --skip spend_both_roles --test-threads=2
```

| Checks under `tests/unit/` | Coverage |
|---|---|
| Master pools<br>`pool/mod.rs` and `ledger/pools/tests.rs` | Solo renewals, ring-derived bounds, miner and both prover rewards, replay and expiry |
| Public accounts<br>`ledger/conservation.rs` | Compare native and guest arithmetic at each of 2,419,300 simulated positions, including renewals, staggered rewards and height rollover |
| Payment privacy<br>`transaction/tests/privacy.rs` | Four exact lengths, signature coverage, malformed encodings, scale reductions, different amounts and rings, mandatory range proofs and rejection of obsolete encodings |
| Relay<br>`node/admission/tests.rs` | Signed payments with reserved bytes to simulate full queues |
| Block packing<br>`block/packing/tests.rs` | The work level at each payment's last byte |
| Swap settlement<br>`transaction/tests.rs` | A one-atom change in either direction to the lock binding with the signed claim or refund intact |
| Two wallets<br>`wallet/swap/settlement_tests.rs` | Claims, timeout refunds, immediate pruning and snapshot restore with simulated ticket hashes |
| Renewals<br>`transaction/renewal.rs` | All 16 source positions, two independent renewals on a RandomX ticket, conversion, backup recovery and pruning at a synthetic boundary |
| Public accounting<br>`ledger/trail/tests.rs` | Funding constraints and the limits of separate observers' information |

The long accounting test calls both implementations directly on the
same rows. It crosses the first height rollover and checks another
100 positions. No mining or proof generation enters that comparison.
Passing these checks leaves the [security assumptions](README.md#security-and-privacy-limits)
and [discarded-history trust requirement](README.md#what-happens-at-a-cut) in place.
