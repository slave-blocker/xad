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
signed sizes on the paid network. All four v14 payments keep the v12
ring size, serial possession proofs, independent conservation checks
and Bulletproofs+. The [v14 encoding](src/transaction/WORK.md#version-14-wire-format)
saves 26–48 additional bytes per plain payment compared with v13.
All four lengths include the complete signed transaction.

| Inputs → outputs | v12 total | v13 total | Packed proof | Other v14 bytes | v14 total | Saved vs v13 |
|---|---:|---:|---:|---:|---:|---:|
| 1 → 1 | 11,395 | 11,250 | 8,728 | 2,496 | **11,224** | 26 |
| 1 → 2 | 16,240 | 16,076 | 13,114 | 2,925 | **16,039** | 37 |
| 2 → 1 | 15,572 | 15,325 | 11,590 | 3,697 | **15,287** | 38 |
| 2 → 2 | 20,417 | 20,151 | 15,977 | 4,126 | **20,103** | 48 |

| Inputs → outputs | Work level | Bid in atoms | Create | Validate |
|---|---:|---:|---:|---:|
| 1 → 1 | 0 | 1 | 2,674 ms | 497 ms |
| 1 → 2 | 0 | 1 | 1,127 ms | 736 ms |
| 2 → 1 | 0 | 1 | 766 ms | 672 ms |
| 2 → 2 | 1 | 2 | 1,229 ms | 913 ms |

- **Total bytes** cover the serialized transaction in its payment slave.
  Other bytes include ring references, authorizations, Bulletproofs+,
  outputs and the period anchor. Slave headers, checkpoint receipts
  and coinbase outputs are separate block data.
- **Proof bytes** count only the mandatory conservation evidence. In
  the 2 → 2 case, the verifier expands 15,977 bytes back into 16,080
  bytes of compressed BLS12-381 points. The optional detached proof
  travels separately.
- **Bids** match the [empty relay queue](src/node/RELAY.md) for each
  payment. The 2 → 2 wire exceeds 16 KiB, so its sender bids two atoms.
  The consensus minimum for an ordinary payment remains one atom.
- **Create** covers input selection, proof generation, sender work and
  signing. **Validate** checks a decoded payment against the ledger.
  Both timers exclude relay, mining, block acceptance and synchronization.
  The timings are individual samples from a release run of the isolated
  all-features test with one test thread, rounded to milliseconds.
  The 1 → 1 payment ran first and includes first-use setup.
- **Setup** replays the 20-master checkpoint batch on seven strands,
  then mines 60 RandomX masters on strand 1. Each row starts from
  that same ledger and spends mature rewards in its own block at height 61.
  The 2 → 2 case also exercises checkpoint settlement and block expansion.
  The work levels in the table describe these particular blocks.

The test checks the block's fees and reward outputs. After the two nodes
synchronize, it checks balances, key images, prover issuance and mempool
removal on both nodes. Both ledgers reject a second spend of the inputs.

```sh
cargo test --release --locked --offline --features experimental-fail-stop,zerosync-prover --lib wallet_to_block -- --ignored --nocapture --test-threads=1
```

### Where the remaining bytes go

The two-input, two-output case costs 20,103 bytes. Here is the full
breakdown before and after packing the mandatory proof.

| Component | Bytes |
|---|---:|
| [Two input selections, serial and balance equations](src/transaction/fail_stop/funding/link/compact/total.rs) | 6,768 |
| [Full-range proof](src/transaction/fail_stop/funding/compact/digits.rs), shared elements | 480 |
| Full-range proof, two outputs at 4,416 each | 8,832 |
| [Proof prefix packing](src/transaction/fail_stop/funding/compact/packed.rs) | −103 |
| **Packed conservation proof** | **15,977** |
| Header and counts, ring references, input fields, outputs, nonce, Bulletproofs+, length and projection | 2,146 |
| Two CLSAGs and two serial possession proofs | 1,980 |
| **Signed transaction** | **20,103** |

With the other 4,126 bytes unchanged, the 16 KiB relay band leaves
12,258 bytes for conservation. Reaching it would require saving another
3,719 bytes in that proof. All comparisons include the mandatory
evidence in the transaction. [Payment privacy requirements](src/transaction/WORK.md#payment-privacy-requirements)
apply to every row.

The [test-only experiments](research/tx-sizes/README.md) measure
the effect of changing proof parameters separately. The smallest
fixtures are 10,652 bytes for 1 → 1 and 14,896 bytes for 1 → 2.
The v14 node keeps the original parameters.

### Same inputs and change

The [wallet test](src/node/funding/tests.rs) gives a buyer four mature
receipts worth 8,250, 500, 500 and 16,499 atoms in ledger order. Each
payment starts from that same balance. Both versions spend the 8,250
and 16,499 atom receipts in all four cases, including the first where
the final receipt alone could cover the payment and fee.

| Sent in atoms | Fee | Change in atoms | v12 bytes | v14 bytes |
|---:|---:|---:|---:|---:|
| 16,497 | 2 | 8,250 | 20,417 | 20,103 |
| 16,496 | 2 | 8,251 | 20,417 | 20,103 |
| 16,997 | 2 | 7,750 | 20,417 | 20,103 |
| 16,998 | 2 | 7,749 | 20,417 | 20,103 |

The v12 measurements use the same four requests at `12dad73`. The v14
test confirms each transaction on a separate branch, checks that the
two original 500-atom receipts remain unspent and verifies the new change.
Each payment saves **314 bytes** from v12 and **48 bytes** from v13 at `8581d66`.

```sh
cargo test --release --locked --offline --features experimental-fail-stop,zerosync-prover --lib compact_payments_include_their_proofs_in_slaves
```

### Same-size payments in month eight

The [month-eight test](src/transaction/tests/privacy.rs) builds and verifies
two 2 → 2 payments against a synthetic ledger. Both pay a two-atom fee.

| Sent | Change | Packed conservation proof | Signed payment |
|---|---|---:|---:|
| 1,000 XAD | 1 XAD | 15,977 bytes | 20,103 bytes |
| 1 XAD | 1 atom | 15,977 bytes | 20,103 bytes |

Both examples use private receipts. Ring references occupy 58 bytes per
input for these payments and for mature rewards at height 61. The same
test module covers all four sizes at the final height with a nonzero
scale shortfall. In every case the shortfall field takes four bytes.

```sh
cargo test --release --locked --offline --lib transaction::tests::privacy
```

For the format limits, see [Transaction sizes](README.md#transaction-sizes).
For the rule that determines the work level, see [Sender work and fees](README.md#sender-work-and-fees).

### Other transaction types

These are signed sizes for specific fixtures. The invoice row excludes
the optional detached attachment. Both ferries use one-byte bids with
no scale reduction. Their v12 ring lengths varied with the heights of
the inputs. In v14 both use a [248-byte directory](src/transaction/RENEWALS.md#closing-a-batch).

| Fixture | v12 bytes | v14 bytes | Saved |
|---|---:|---:|---:|
| [Invoice with change](src/node/funding/tests.rs) | 16,152 | 16,071 | 81 |
| [Swap claim](src/transaction/tests.rs) | 7,520 | 7,480 | 40 |
| [Swap refund](src/transaction/tests.rs) | 7,488 | 7,448 | 40 |
| [64 renewals at the first rollover](src/transaction/renewal/tests.rs) | 724,503 | 712,248 | 12,255 |
| [64 renewals after height wrap](src/transaction/renewal/tests.rs) | 722,711 | 712,248 | 10,463 |

```sh
cargo test --release --locked --offline --features experimental-fail-stop,zerosync-prover --lib -- full_history_optional_attachment_and_respend payment_and_swap_settlement
cargo test --release --locked --offline --features experimental-fail-stop,zerosync-prover --lib signed_renewal_batch -- --ignored --test-threads=2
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
| [Payment privacy](src/transaction/tests/privacy.rs) | Four exact lengths, signature coverage, malformed encodings, scale reductions, different amounts and rings, mandatory ranges and ferry marker encoding |
| [Relay](src/node/admission/tests.rs) | Signed payments with reserved bytes to simulate full queues |
| [Block packing](src/block/packing/tests.rs) | The work level at each payment's last byte |
| [Swap settlement](src/transaction/tests.rs) | A one-atom change in either direction to the lock binding with the signed claim or refund intact |
| [Two wallets](src/wallet/swap/settlement_tests.rs) | Claims, timeout refunds, immediate pruning and snapshot restore with simulated ticket hashes |
| [Renewals](src/transaction/renewal/tests.rs) | Reconstruction of every signed member, pruning and rollover at a synthetic period boundary with a simulated ticket hash |
| [Public accounting](src/ledger/trail/tests.rs) | Funding constraints and the limits of separate observers' information |

Synthetic boundaries exercise cutoff rules without mining years of
history. Passing these checks leaves the [security assumptions](README.md#security-disclaimer)
and [discarded-history trust requirement](README.md#what-happens-at-a-cut) in place.
