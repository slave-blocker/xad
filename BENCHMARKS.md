# 🧪 XAD benchmarks and tests

[Back to XAD](README.md) · [Payment sizes](#wallet-to-block) · [ZeroSync](#zerosync) · [Test suite](#test-suite)

Restore the [local tests and demos](README.md#local-tests-and-research) first.
Run commands from the repository root with [build dependencies](README.md#build-and-run)
and locked Cargo packages available locally. Use two workers and run
one command at a time.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
```

## Wallet to block

The wallet-to-block test checks the exact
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

The independent layout test checks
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
apply to every row. The local archive includes the earlier measurements
in `research/tx-sizes/README.md`.

### Same inputs and change

The wallet test gives a buyer four mature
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

The month-eight tests use synthetic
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
outputs, the equation `sent + change = 16,499`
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
the optional detached attachment. Each solo renewal spends one old
receipt with a 16-member ring.

| Fixture | Signed v15 bytes |
|---|---:|
| Invoice with change | 14,690 |
| Swap claim | 7,100 |
| Swap refund | 7,068 |
| Solo renewal | 10,414 |
| Solo renewal with conversion after a reduction | 15,306 |
| Solo with a 300-atom limit, fee two and no conversion | 7,552 |
| Solo limited to one net atom | 6,598 |
| Solo limited to one net atom after conversion | 11,488 |

The last three rows use the v17 serial range check. Add **1,049 bytes**
to the signed size for the limit and master proof in the submission.
The 300-atom example therefore travels in 8,601 bytes, down from
11,463 with the full-capacity serial proof. The master still uses
1,128 bytes of pool fields for one limited renewal.

```sh
cargo test --release --jobs 1 --locked --offline --lib -- --test-threads=1 full_history_optional_attachment_and_respend payment_and_swap_settlement transaction::renewal
```

## ZeroSync

The following [recorded version 3 measurements](zerosync/PAID.md#timing-and-limits)
separate capture, proving, receipt verification and native replay. Each
operation answers a different performance question.

### Capture and restore

The v16 timing example starts with 20 masters and a settled genesis
receipt. The native snapshot occupied **384,602 bytes** plus **512 bytes**
for validation pins. The release test suite was running on a separate
worker during this measurement.

| Operation | Time | Sample |
|---|---:|---|
| Capture all eight tips for proving | 417 µs | Median of 101 runs |
| Encode the native snapshot in RAM | 208.96 ms | Median of 101 runs |
| Restore and validate the snapshot | 5.45 s | Single run |
| Import and verify the successor receipt | 42.77 ms | Single run |

### Fresh node sync

**Median 6.332 seconds for 21 masters across all eight strands.** The
proof covered 20 masters on seven strands. Strand 1 settled it with the
21st master. Five fresh receivers each used one local peer and a warm
RandomX engine.

The timer included receipt verification and replay through all eight
tips. It excluded setup, mining and proof generation. This short history
ends before the first cut. A fresh node after a cut still has to replay
all retained masters and their slave blocks. The time for a full
production-length cutoff remains unmeasured.

### Generating receipts

Each pair uses one CPU core and the same settled genesis receipt.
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
the renewal proofs in a transaction and its master.

### Pruning a proof slave

The retention test places a 280,464-byte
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

| Checks under `tests/unit/` | Coverage |
|---|---|
| Master pools<br>`pool/mod.rs` and `ledger/pools/tests.rs` | One-Send renewals, optional limits, miner and ZeroSync rewards, replay and expiry |
| Payment privacy<br>`transaction/tests/privacy.rs` | Four exact lengths, signature coverage, malformed encodings, scale reductions, different amounts and rings, mandatory range proofs and rejection of obsolete encodings |
| Relay<br>`node/admission/tests.rs` | Signed payments with reserved bytes to simulate full queues |
| Block packing<br>`block/packing/tests.rs` | The work level at each payment's last byte |
| Swap settlement<br>`transaction/tests.rs` | A one-atom change in either direction to the lock binding with the signed claim or refund intact |
| Two wallets<br>`wallet/swap/settlement_tests.rs` | Claims, timeout refunds, immediate pruning and snapshot restore with simulated ticket hashes |
| Renewals<br>`transaction/renewal.rs` | All 16 source positions, two independent renewals on a RandomX ticket, conversion, backup recovery and pruning at a synthetic boundary |
| Public accounting<br>`ledger/trail/tests.rs` | Funding constraints and the limits of separate observers' information |

Synthetic boundaries exercise cutoff rules without mining years of
history. Passing these checks leaves the [security assumptions](README.md#security-and-privacy-limits)
and [discarded-history trust requirement](README.md#what-happens-at-a-cut) in place.
