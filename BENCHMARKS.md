# 🧪 XAD benchmarks and tests

[Back to XAD](README.md) · [Payment sizes](#wallet-to-block) · [ZeroSync](#zerosync) · [Test suite](#test-suite)

Run commands from the repository root with [build dependencies](README.md#build-and-run)
and locked Cargo packages available locally. Use two workers and run
one command at a time.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
```

## Wallet to block

The [wallet-to-block test](src/node/payment_tests.rs) checks the exact
signed sizes on the paid network. [Version 15](src/transaction/WORK.md#version-15-wire-format)
retains 16-member rings, serial possession proofs, conservation checks
and Bulletproofs+. The funding proof is included in each total.

| Inputs → outputs | Packed proof | Other bytes | Signed v15 | Saved vs v14 | Empty queue bid |
|---|---:|---:|---:|---:|---:|
| 1 → 1 | 7,918 | 2,496 | **10,414** | 810 | 1 atom |
| 1 → 2 | 11,733 | 2,925 | **14,658** | 1,381 | 1 atom |
| 2 → 1 | 10,780 | 3,697 | **14,477** | 810 | 1 atom |
| 2 → 2 | 14,594 | 4,126 | **18,720** | 1,383 | 2 atoms |

Total bytes cover the serialized transaction in its payment slave.
Slave headers, checkpoint receipts and coinbase outputs are separate
block data. The optional detached proof travels separately. The
2 → 2 transaction exceeds the 16 KiB [relay band](src/node/RELAY.md).
The consensus minimum for an ordinary payment remains one atom.

The test replays the 20-master checkpoint batch on seven strands,
then mines 60 RandomX masters on strand 1. Each row starts from
the same ledger and spends mature rewards in its own block at height 61.
The 2 → 2 case also exercises checkpoint settlement and block expansion.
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

The [independent layout test](src/transaction/tests/privacy.rs) checks
the following components of a two-input, two-output payment.

| Component | Bytes |
|---|---:|
| Conservation evidence, compressed points before packing | 14,688 |
| [Proof prefix packing](src/transaction/fail_stop/funding/compact/packed.rs) | −94 |
| **Packed conservation proof** | **14,594** |
| Header and counts, ring references, input fields, outputs, nonce, Bulletproofs+, length and policy tag | 2,146 |
| Two CLSAGs and two serial possession proofs | 1,980 |
| **Signed transaction** | **18,720** |

With the other 4,126 bytes unchanged, the 16 KiB relay band leaves
12,258 bytes for conservation. Reaching it would require saving another
2,336 bytes. The [payment privacy requirements](src/transaction/WORK.md#payment-privacy-requirements)
apply to every row. See the [earlier measurements](research/tx-sizes/README.md)
for historical proof parameters.

### Same inputs and change

The [wallet test](src/node/funding/tests.rs) gives a buyer four mature
receipts worth 8,250, 500, 500 and 16,499 atoms in ledger order. Each
payment starts from that same balance. Both versions spend the 8,250
and 16,499 atom receipts in all four cases, including the first where
the final receipt alone could cover the payment and fee.

| Sent in atoms | Fee | Change in atoms | v12 bytes | v15 bytes |
|---:|---:|---:|---:|---:|
| 16,497 | 2 | 8,250 | 20,417 | 18,720 |
| 16,496 | 2 | 8,251 | 20,417 | 18,720 |
| 16,997 | 2 | 7,750 | 20,417 | 18,720 |
| 16,998 | 2 | 7,749 | 20,417 | 18,720 |

The v12 measurements use the same four requests at `12dad73`. The v15
test confirms each transaction on a separate branch, checks that the
two original 500-atom receipts remain unspent and verifies the new change.
Each payment saves **1,697 bytes** from v12 and **1,383 bytes** from v14.

```sh
cargo test --release --jobs 1 --locked --offline --lib compact_payments_include_their_proofs_in_slaves
```

### Same-size payments in month eight

The [month-eight tests](src/transaction/tests/privacy.rs) use synthetic
parents. The first example holds the ring, the input, the work level and
the fee fixed. Every possible source is a public 16,500-atom miner share.
The fee is one atom.

| Sent in atoms | Change in atoms | Signed bytes |
|---:|---:|---:|
| 16,499 | None | 10,414 |
| 1 | 16,498 | 14,658 |
| 10,000 | 6,499 | 14,658 |
| 16,498 | 1 | 14,658 |

The wallet signs each case against the same parent. Only one could be
confirmed. One output fixes the amount exactly. With two positive
outputs, the [integer equation](research/renewal-inference/V15.lean)
admits **16,498** ordered splits. Only three of those splits are signed
in this test. Their transaction IDs differ. No distribution of real
payments or success rate for amount inference is assumed.

A second example uses two different rings of private inputs. Both
2 → 2 transactions pay a two-atom fee.

| Sent | Change | Packed conservation proof | Signed payment |
|---|---|---:|---:|
| 1,000 XAD | 1 XAD | 14,594 bytes | 18,720 bytes |
| 1 XAD | 1 atom | 14,594 bytes | 18,720 bytes |

In this second example, ring references occupy 58 bytes per
input for these payments and for mature rewards at height 61. The same
test module covers all four sizes at the final height with a nonzero
scale shortfall. In every case the shortfall field takes four bytes.

The million-XAD test signs two alternative payments from the same
synthetic private input of 1,000,002.0001 XAD. The fee is one atom.
Both use the same 16 sources, one input and two outputs.

| Recipient decrypts | Sender decrypts as change | Signed bytes |
|---|---|---:|
| 1 XAD | 1,000,001 XAD | 14,658 |
| 1,000,000 XAD | 2 XAD | 14,658 |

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
the optional detached attachment. Both solo renewals use ordinary mining
tickets and spend one old receipt with a 16-member ring.

| Fixture | Signed v15 bytes |
|---|---:|
| [Invoice with change](src/node/funding/tests.rs) | 14,690 |
| [Swap claim](src/transaction/tests.rs) | 7,100 |
| [Swap refund](src/transaction/tests.rs) | 7,068 |
| [Solo renewal](src/transaction/renewal.rs) | 10,414 |
| [Solo renewal with conversion after a reduction](src/transaction/renewal.rs) | 15,306 |

```sh
cargo test --release --jobs 1 --locked --offline --lib -- --test-threads=1 full_history_optional_attachment_and_respend payment_and_swap_settlement transaction::renewal
```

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
cargo test --release --locked --offline --all-targets --features experimental-fail-stop,zerosync-prover -- \
  --include-ignored --skip benchmark --skip generate_radix_parameters --test-threads=2
```

| Checks | Coverage |
|---|---|
| [Payment privacy](src/transaction/tests/privacy.rs) | Four exact lengths, signature coverage, malformed encodings, scale reductions, different amounts and rings, mandatory range proofs and rejection of obsolete encodings |
| [Relay](src/node/admission/tests.rs) | Signed payments with reserved bytes to simulate full queues |
| [Block packing](src/block/packing/tests.rs) | The work level at each payment's last byte |
| [Swap settlement](src/transaction/tests.rs) | A one-atom change in either direction to the lock binding with the signed claim or refund intact |
| [Two wallets](src/wallet/swap/settlement_tests.rs) | Claims, timeout refunds, immediate pruning and snapshot restore with simulated ticket hashes |
| [Renewals](src/transaction/renewal.rs) | All 16 source positions, two independent renewals on a RandomX ticket, conversion, backup recovery and pruning at a synthetic boundary |
| [Public accounting](src/ledger/trail/tests.rs) | Funding constraints and the limits of separate observers' information |

Synthetic boundaries exercise cutoff rules without mining years of
history. Passing these checks leaves the [security assumptions](README.md#security-and-privacy-limits)
and [discarded-history trust requirement](README.md#what-happens-at-a-cut) in place.
