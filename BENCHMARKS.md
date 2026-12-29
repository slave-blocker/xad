# 🧪 XAD benchmarks and tests

[Back to XAD](README.md) · [Payment sizes](#wallet-to-block) · [ZeroSync](#zerosync) · [Test suite](#test-suite)

Run commands from the repository root with [build dependencies](README.md#build-and-run)
and locked Cargo packages available locally. Use two workers and run
one command at a time.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
```

## Wallet to block

**20,417 bytes** for every signed plain 2 → 2 address payment, including
mandatory proofs and zero padding. The [v12 wallet-to-block test](src/node/payment_tests.rs)
checks each exact size on the paid network. The amount of padding in this
table is specific to the short reward references at height 61.

| Inputs → outputs | Work level | Bid (atoms) | Conservation proof (bytes) | Other bytes | Padding bytes | Total bytes | Create | Validate |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 → 1 | 0 | 1 | 8,784 | 2,491 | 120 | **11,395** | 858 ms | 731 ms |
| 1 → 2 | 0 | 1 | 13,200 | 2,920 | 120 | **16,240** | 1,512 ms | 1,063 ms |
| 2 → 1 | 0 | 1 | 11,664 | 3,676 | 232 | **15,572** | 1,075 ms | 957 ms |
| 2 → 2 | 1 | 2 | 16,080 | 4,105 | 232 | **20,417** | 1,671 ms | 1,307 ms |

- **Total bytes** cover the serialized transaction in its payment slave.
  Other bytes include ring references, CLSAG signatures, Bulletproofs+,
  outputs and the period anchor. The test log groups padding with other
  bytes. Slave headers, checkpoint receipts and coinbase outputs are
  separate block data.
- **Bids** match the [empty relay queue](src/node/RELAY.md) for each
  payment. The 2 → 2 wire exceeds 16 KiB, so its sender bids two atoms.
  The consensus minimum for an ordinary payment remains one atom.
- **Create** covers input selection, proof generation, sender work and
  signing. **Validate** checks a decoded payment against the ledger.
  Both timers exclude relay, mining, block acceptance and synchronization.
  The timings are individual samples from one release run of the
  all-features test suite with two test threads, rounded to milliseconds.
- **Setup** replays the 20-master checkpoint batch on seven strands,
  then mines 60 RandomX masters on strand 1. Each row starts from
  that same ledger and spends mature rewards in its own block at height 61.
  The 2 → 2 case also exercises checkpoint settlement and block expansion.
  The work levels in the table describe these particular blocks.

The test checks the block's fees and reward outputs. After the two nodes
synchronize, it checks balances, key images, prover issuance and mempool
removal on both nodes. Both ledgers reject a second spend of the inputs.

```sh
cargo test --release --locked --offline --lib wallet_to_block -- --ignored --nocapture
```

### Same-size payments in month eight

The [month-eight test](src/transaction/tests/privacy.rs) builds and verifies
two 2 → 2 payments against a synthetic ledger. Both pay a two-atom fee.

| Sent | Change | Conservation proof | Padding | Signed payment |
|---|---|---:|---:|---:|
| 1,000 XAD | 1 XAD | 16,080 bytes | 196 bytes | 20,417 bytes |
| 1 XAD | 1 atom | 16,080 bytes | 196 bytes | 20,417 bytes |

The payments need different input totals. Each uses two rings whose
references occupy 50 bytes per ring, compared with 32 in the height-61
sample. The 36 extra reference bytes replace 36 padding bytes. A separate
test covers all four sizes with 64-byte rings and an eight-byte scale
reduction. That leaves 80 bytes of padding for one input and 160 for two.

```sh
cargo test --release --locked --offline --lib transaction::tests::privacy
```

For the format limits, see [Transaction sizes](README.md#transaction-sizes).
For the rule that determines the work level, see [Sender work and fees](README.md#sender-work-and-fees).

## ZeroSync

The following [recorded version 3 measurements](zerosync/PAID.md#timing-and-limits)
separate capture, proving, receipt verification and native replay. Each
operation answers a different performance question.

### Capture and restore

The [timing example](examples/zerosync.rs) starts with 20 masters and a
settled genesis receipt. The native snapshot occupied **385,170 bytes**
plus **512 bytes** for validation pins.

| Operation | Time | Sample |
|---|---:|---|
| Capture all eight tips for proving | 295 µs | Median of 101 runs |
| Encode the native snapshot in RAM | 139.80 ms | Median of 101 runs |
| Restore and validate the snapshot | 5.60 s | Single run |
| Import and verify the successor receipt | 25.08 ms | Single run |

### Fresh node sync

**Median 6.250 seconds for 21 masters across all eight strands.** The
proof covered 20 masters on seven strands. Strand 1 settled it with the
21st master. Five fresh receivers each used one local peer and a warm
RandomX engine.

The timer included receipt verification and replay through all eight
tips. It excluded setup, mining and proof generation. This short history
ends before the first cut. A fresh node after a cut still has to replay
all retained masters and their slave blocks. The time for a full
production-length cutoff remains unmeasured.

### Generating receipts

These two-thread CPU samples use the same guest. Both successors start
from the same genesis receipt and cover masters on seven strands.

| Receipt | SHA-256d search | Recursive proving | Packet bytes |
|---|---:|---:|---:|
| Genesis | 1.70 s | 106.98 s | 280,464 |
| 20 new masters | 0.75 s | 164.18 s | 280,466 |
| 21 new masters | 2.08 s | 155.52 s | 280,456 |

The nonce search varies with luck and difficulty. Each recursive proof
covers all eight tips. These samples give no steady-state proving rate.

### Pruning a proof slave

The [retention test](src/ledger/checkpoints/tests.rs) places a 280,464-byte
genesis packet in a slave and supersedes it. The original slot occupies
280,480 bytes with its header and length. After pruning, its local record
uses 956 bytes, including the 940-byte public journal. This saves **279,524
bytes** of encoded ledger data for that slot. Snapshot framing, validation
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
| `./zerosync/run.sh demo` | Verify saved receipts and check the miner and prover payments |
| `./zerosync/run.sh prove-demo` | Generate genesis and a 20-master successor with disposable wallets |
| `./zerosync/run.sh test` | Run the focused paid checkpoint checks |

## Test suite

This command includes ignored checks such as the four ordinary payments.
It skips benchmarks matching `benchmark` and the radix parameter generator.

```sh
cargo test --release --locked --offline --all-targets --all-features -- \
  --include-ignored --skip benchmark --skip generate_radix_parameters --test-threads=2
```

| Checks | Coverage |
|---|---|
| [Payment privacy](src/transaction/tests/privacy.rs) | Four exact lengths, signed zero padding, malformed padding, scale reductions, different amounts and rings, mandatory ranges and ferry marker encoding |
| [Relay](src/node/admission/tests.rs) | Signed payments with reserved bytes to simulate full queues |
| [Block packing](src/block/packing/tests.rs) | The work level at each payment's last byte |
| [Swap settlement](src/transaction/tests.rs) | A one-atom change in either direction to the lock binding with the signed claim or refund intact |
| [Two wallets](src/wallet/swap/settlement_tests.rs) | Claims, timeout refunds, immediate pruning and snapshot restore with simulated ticket hashes |
| [Renewals](src/transaction/renewal/tests.rs) | Signed batches, pruning and rollover at a synthetic period boundary with a simulated ticket hash |
| [Public accounting](src/ledger/trail/tests.rs) | Funding constraints and the limits of separate observers' information |

Synthetic boundaries exercise cutoff rules without mining years of
history. Passing these checks leaves the [security assumptions](README.md#security-disclaimer)
and [discarded-history trust requirement](README.md#what-happens-at-a-cut) in place.
