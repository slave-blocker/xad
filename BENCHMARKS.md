# 🧪 XAD benchmarks and tests

[Back to XAD](README.md) · [Payment sizes](#wallet-to-block) · [ZeroSync](#zerosync) · [Test suite](#test-suite)

Run commands from the repository root with [build dependencies](README.md#build-and-run)
and locked Cargo packages available locally. Use two workers and run
one command at a time.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
```

## Wallet to block

**15,033 bytes** for the signed 2 → 2 payment, including its mandatory
proofs. These are individual samples from one release run of the
[v10 wallet-to-block test](src/node/payment_tests.rs) on the default
paid network. Sizes vary with the ring references and amount bounds.

| Inputs → outputs | Work level | Conservation proof (bytes) | Other bytes | Total bytes | Create | Validate |
|---|---:|---:|---:|---:|---:|---:|
| 1 → 1 | 0 | 3,888 | 2,507 | **6,395** | 1,412 ms | 390 ms |
| 1 → 2 | 0 | 8,016 | 2,952 | **10,968** | 3,513 ms | 675 ms |
| 2 → 1 | 0 | 6,768 | 3,692 | **10,460** | 926 ms | 641 ms |
| 2 → 2 | 1 | 10,896 | 4,137 | **15,033** | 1,418 ms | 926 ms |

- **Total bytes** cover the serialized transaction in its payment slave.
  Other bytes include ring references, CLSAG signatures, Bulletproofs+,
  outputs and the period anchor. Slave headers, checkpoint receipts and
  coinbase outputs are separate block data.
- **Create** covers input selection, proof generation, sender work and
  signing. **Validate** checks a decoded payment against the ledger.
  Both timers exclude relay, mining, block acceptance and synchronization.
- **Setup** uses 60 RandomX masters on strand 1. Each row starts from
  that same ledger and spends mature rewards in its own block at height 61.
  The 2 → 2 case also exercises checkpoint settlement and block expansion.
  The work levels in the table describe these particular blocks.

The test checks the block's fees and reward outputs. After the two nodes
synchronize, it checks balances, key images, prover issuance and mempool
removal on both nodes. Both ledgers reject a second spend of the inputs.

```sh
cargo test --release --locked --offline --lib wallet_to_block -- --ignored --nocapture
```

For the format limits, see [Transaction sizes](README.md#transaction-sizes).
For the rule that determines the work level, see [Sender work and fees](README.md#sender-work-and-fees).

## ZeroSync

The following [recorded version 3 measurements](zerosync/PAID.md#timing-and-limits)
separate capture, proving, receipt verification and native replay. Each
operation answers a different performance question.

### Capture and restore

The [timing example](examples/zerosync.rs) starts with one master and a
settled genesis receipt. The native snapshot occupied **285,787 bytes**
plus **512 bytes** for validation pins.

| Operation | Time | Sample |
|---|---:|---|
| Capture all eight tips for proving | 354 µs | Median of 101 runs |
| Encode the native snapshot in RAM | 8.63 ms | Median of 101 runs |
| Restore and validate the snapshot | 283 ms | Single run |
| Import and verify the successor receipt | 33.3 ms | Single run |

### Fresh node sync

**Median 2.254 seconds for eight masters, one per strand.** The proof
covered the first master on strand 0. Strand 1 settled the proof, then
the other six strands each added a master. Five fresh receivers each
used one local peer and a warm RandomX engine.

The timer included receipt verification and replay through all eight
tips. It excluded setup, mining and proof generation. This short history
ends before the first cut. A fresh node after a cut still has to replay
all retained masters and their slave blocks. The time for a full
production-length cutoff remains unmeasured.

### Generating receipts

These two-thread CPU samples use the same guest. Both successors start
from the same genesis receipt and cover masters on strand 0.

| Receipt | SHA-256d search | Recursive proving | Packet bytes |
|---|---:|---:|---:|
| Genesis | 3.13 s | 144.50 s | 280,462 |
| One new master | 1.28 s | 201.96 s | 280,460 |
| Two new masters | 0.08 s | 204.65 s | 280,462 |

The nonce search varies with luck and difficulty. Each recursive proof
covers all eight tips. These samples give no steady-state proving rate.

With the [local ZeroSync toolchain](zerosync/README.md#run-it) installed,
choose the command for the operation you want to measure.

| Command | Scope |
|---|---|
| `./zerosync/run.sh timings` | Capture, snapshot, restore, receipt import and eight-strand sync |
| `./zerosync/run.sh demo` | Verify saved receipts and check the miner and prover payments |
| `./zerosync/run.sh prove-demo` | Generate genesis and a one-master successor with disposable wallets |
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
| [Relay](src/node/admission/tests.rs) | Signed payments with reserved bytes to simulate full queues |
| [Block packing](src/block/packing/tests.rs) | The work level at each payment's last byte |
| [Swap settlement](src/transaction/tests.rs) | A one-atom change in either direction to the lock binding with the signed claim or refund intact |
| [Two wallets](src/wallet/swap/settlement_tests.rs) | Claims, timeout refunds, immediate pruning and snapshot restore with simulated ticket hashes |
| [Renewals](src/transaction/renewal/tests.rs) | Signed batches, pruning and rollover at a synthetic period boundary with a simulated ticket hash |
| [Public accounting](src/ledger/trail/tests.rs) | Funding constraints and the limits of separate observers' information |

Synthetic boundaries exercise cutoff rules without mining years of
history. Passing these checks leaves the [security assumptions](README.md#security-disclaimer)
and [discarded-history trust requirement](README.md#what-happens-at-a-cut) in place.
