# Public accounting for private payments in XAD

[Read the nine-page report](XAD-Serial-Conservation.pdf) · [Open the main theorem](Xad.lean) · [Check the proof log](results/lean-and-integers.txt)

XAD hides individual payment amounts. Each of its eight parallel chains, called
*strands*, publishes two balances. Can outstanding credits exceed the sum of
those balances?

**Under the modeled rules, no.** Lean proves the following bound after each
accepted step on a fixed branch starting from genesis.

> Outstanding credits ≤ public backing ≤ 184,467,440,737 atoms per strand.

One XAD equals 10,000 atoms. Together, the eight strands can back at most
**147,573,952.5896 XAD** at once. The reserve for future rewards can lower
that ceiling at a given height. Issuance continues over time.

The analysis covers the default v14 paid-checkpoint rules at XAD revision
`a6530d700da4b17c04e65a4dbb151ce778fa8b70`.
The [ledger argument](../../src/ledger/CONSERVATION.md) relates the model to
the Rust implementation. This package makes no change to consensus or the
transaction format.

## What the proof needs

Each payment selects one source per ring. Its serial marks that source as
spent, so a second debit fails. Separate amount equations constrain the
outputs and fee. The proof assumes exact equations, canonical records from
the correct parent and independently authorized rewards.

**What if the relationships between Bulletproofs+ generators are known?**
The same supply bound follows under those assumptions.
[`verify_payment`](../../src/transaction.rs) checks both the
[Bulletproofs+ range proof](../../src/crypto/range.rs) and a separate
[monetary proof](../../src/transaction/fail_stop/funding/compact.rs).
[`Xad.conservation`](Xad.lean) uses the latter's interpreted equations.
It needs neither Bulletproofs+ soundness nor CLSAG unforgeability. The
[monetary encoding](Xad/Encoding.lean) still requires valid public parameters,
a fixed mask direction with a nonzero first coordinate and exact arithmetic.
The result makes no claim about the security of Bulletproofs+ itself,
ownership or privacy.

**Which range matters?** For ordinary outputs, the monetary proof checks
1 through 184,467,440,737 atoms independently of the 64-bit Bulletproofs+
range check. The [`s` field](../../src/crypto/range.rs) in a Bulletproofs+
proof is a response scalar. The [scalar decoder](../../src/crypto/curve.rs)
requires its encoding to be below the group order. The debit serial `S`
separately marks the source as spent.

## What changes under weaker assumptions?

* **Arbitrary serials.** Seventeen locally balanced payments can name just
  sixteen possible sources. Reusing one share would create an excess of
  16,500 atoms in this weaker model. The real serial rule forbids reuse.
  The funding graph independently detects the missing source. Nodes must
  check the graph in v14. That computation adds zero transaction bytes.
* **Unreliable amounts.** A 16,500-atom source with a one-atom fee can pay
  either (8,250, 8,249) or (8,249, 8,250). Each recipient can separately
  see 8,250 in a valid split. With only the public funding records and one
  receipt per wallet, neither wallet can always spot that both claims
  together would exceed the budget by one atom. The exact amount equation
  rules out that pair. The example establishes no spendable extra atom.
* **Rejection and recovery.** From every valid modeled public state, the
  arithmetic checker can reject a proposed extra atom and accept the
  correct successor immediately. A node halts locally if it independently
  confirms a contradiction in its own committed accounts.

## Reproduce the results

From the repository root, run the checks in order. The Lean proofs and
integer experiments need only Lean 4.12.0 with its bundled libraries and
Python 3. Rust and TeX are optional for these checks.

```bash
cd research/serial-conservation
sha256sum --check SHA256SUMS
bash verify.sh
```

[`verify.sh`](verify.sh) compiles each module with one worker in a fresh
directory, using trust level zero and treating warnings as errors. It then
runs [kernel replay](Replay.lean) and [independent integer checks](search.py).
Set `LEAN` to the Lean 4.12.0 executable if it is outside `PATH`. No Lake
dependencies are required.

The replay uses Lean's own kernel and a fresh `Std` environment. It checks
all safe project declarations, rejects new logical axioms and permits only
`propext`, `Classical.choice` and `Quot.sound` as transitive logical
dependencies. Compiler-generated unsafe or partial code is excluded from
replay. The proofs use no `sorry`, `admit`, `native_decide` or custom axioms.

### Rebuild the report and run the isolated Rust tests

From this directory, each command can run independently.

```bash
bash build-pdf.sh
bash run-rust.sh
```

* [`build-pdf.sh`](build-pdf.sh) builds the [TeX source](XAD-Serial-Conservation.tex)
  with shell escape disabled. The reference build used pdfLaTeX from TeX
  Live 2023 with TeX Gyre fonts, AMS math, TikZ, tcolorbox, microtype,
  hyperref, fancyhdr, booktabs, enumitem and tabularx.
* [`run-rust.sh`](run-rust.sh) requires the pinned commit in local Git
  history, Rust 1.88.0, the locked dependencies in Cargo's cache and
  [RandomX](../../README.md#build-and-run). It exports a separate source
  copy, renames the test crate and adds [six tests](serial_trial.rs) only
  to that copy. The script runs offline using `PATH` and `CARGO_HOME`.
* In the repository, generated files go under `target/serial-conservation/`
  and the Rust build reuses `target/`. The Lean and PDF scripts can also
  run outside a checkout, where they default to `.build/`. Set `XAD_BUILD`
  to override the Lean and PDF output directory or `XAD_ROOT` to point to
  another checkout.

## Finding a result in Lean

[`Xad.conservation`](Xad.lean) starts with a
[`VerifiedRun`](Xad/Verification.lean), a sequence of blocks checked
against the same interpretation of the monetary equations. For each
block, the model checks source records, fresh and distinct serials,
the two public balances and the reward payout. It derives the local
payment conditions in [`Accepted`](Xad/Ledger.lean). The proof then
constructs a valid assignment of funding sources for the retained rings
without assuming a successful graph search.

| Question | Lean sources under `Xad/` | Important results |
| --- | --- | --- |
| What fixes the selected source? | [Algebra](Xad/Algebra.lean), [Selector](Xad/Selector.lean), [Rows](Xad/Rows.lean) | `one_hot`, `serial_unique`, `two_amounts`, `lock_amount` |
| Why does a coefficient product restrict a digit? | [Polynomial](Xad/Polynomial.lean), [Factors](Xad/Factors.lean), [DigitRows](Xad/DigitRows.lean) | `split_factors`, `extract_digit` |
| Can the v14 layout skip a value? | [Classic](Xad/Classic.lean), [Alphabets](Xad/Alphabets.lean), [Range](Xad/Range.lean) | `exact_interval`, `classic_tables`, `centered_table`, `normalized_value` |
| How do scalar checks become debits? | [Encoding](Xad/Encoding.lean), [Evidence](Xad/Evidence.lean), [Lanes](Xad/Lanes.lean), [Verification](Xad/Verification.lean) | `read_candidate`, `paired_projection`, `convert_paid`, `evidence_local`, `from_rows_to_stock` |
| Where do the monetary bounds come from? | [Arithmetic](Xad/Arithmetic.lean), [Payments](Xad/Payments.lean), [Public](Xad/Public.lean) | `lift_transfer`, `cut_total`, `local_balance`, `word_bounds`, `public_history` |
| Why is no extra matching witness required? | [Sources](Xad/Sources.lean), [Ledger](Xad/Ledger.lean), [History](Xad/History.lean), [Funding](Xad/Funding.lean) | `step_sound`, `without_graph`, `matching_gate_iff`, `funding_gate_iff` |
| What gets rejected or halted? | [Audit](Xad/Audit.lean), [Progress](Xad/Progress.lean) | `alarm_iff`, `one_atom_then_continue`, `any_length` |
| Where do stronger claims fail? | [Bootstrap](Xad/Bootstrap.lean), [Unbound](Xad/Unbound.lean), [Observation](Xad/Observation.lean) | `reachable_separation`, `unbound_counterexample`, `instant_detection_impossible` |

## What remains outside the proof

The model starts with interpreted scalar equations. It assumes correct
decoding, setup, group arithmetic and execution. The scalar modulus in
[Xad.lean](Xad.lean) comes from the pinned BLS12-381 dependency. Lean
checks its size and reasons over domains with the stated arithmetic laws.
It does not verify the Rust implementation, group libraries, compiler or
checkpoint proof system.

The proof tracks selected sources and unspent credits as mathematical
objects. Nodes do not receive this private information. Lean shows that
a distinct assignment and sufficient shared funding exist. The Rust
validator also checks maturity, batch limits and replay, and uses filters
and interval approximations. The equivalence theorems do not verify
those implementation choices.

The example through height 61 uses the model's local payment conditions.
The signed Rust test is an independent experiment. The two examples with
weaker rules demonstrate limits on the available information. In the
receipt example, wallets do not communicate and have no other reliable
evidence of the hidden amounts. Neither example constructs a forged
payment accepted by the full validator.

The progress result constructs an arithmetic successor with no payments
or extra checkpoint award. Real blocks must also meet the transaction
minimum, authorization and mining rules. The result gives no guarantee
of block availability, fork selection or a simultaneous network halt.

## Recorded checks

[The Lean log](results/lean-and-integers.txt) reports 265 explicitly written
theorems across 26 proof files. Kernel replay checked 1,480 safe declarations,
including generated lemmas. The Rust logs below omit absolute paths and
random directory suffixes.

| Run | Passed | Details |
| --- | ---: | --- |
| [Default library](results/rust-library.txt) | 213 | Seven were marked ignored in that run |
| [Extended library](results/rust-extended.txt) | 4 | Filled block, real RandomX wallet-to-block test, two 64-member renewals |
| [Paid integration](results/rust-integration.txt) | 13 | Payouts, reorganization, retention and authenticated recovery. The legacy ZeroSync target contains zero tests with the paid feature enabled |
| [Isolated trial](results/rust-isolated.txt) | 6 | Signed overlap, pruning and restore, public rejection and recovery, matching across blocks, shared value and receipt checks |

Three optional cases remain outside these runs. They cover long checkpoint
retention, a manual benchmark and parameter generation. The signed overlap
test uses a stub for ticket hashing and verifies genuine payments. The
negative tests of the funding graph use integer records directly. The
deterministic test keys have no production use.

[The independent Python enumeration](search.py) compares exhaustive
assignments with Hall's condition for 73,849 small ring families. It
covers nonempty rings over three sources with up to five inputs and over
four sources with up to four inputs, including repeated rings. It also
checks private splits, reductions and an arithmetic trace of 3,801,601
steps. These bounded experiments supplement the proofs.

## Repeating the library and integration tests

Run the following commands at the root of the pinned XAD revision with
Rust, the offline Cargo cache and RandomX available.

```bash
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 RAYON_NUM_THREADS=1
cargo test --release --jobs 1 --offline --locked --lib -- --test-threads=1
cargo test --release --jobs 1 --offline --locked --lib -- --ignored \
    node::payment_tests::wallet_to_block \
    transaction::renewal::tests::signed_renewal_batch \
    block::packing::tests::sender_work_controls_expansion_on_a_live_strand \
    --test-threads=1
cargo test --release --jobs 1 --offline --locked \
    --test paid_checkpoint --test zerosync -- --test-threads=1
```
