# Solo renewals on an isolated development chain

An owner can renew one old receipt directly to an ordinary address,
including another address in the same wallet. The recipient can be
offline. Only the owner signs. The other 15 ring members are passive.

**The recipient learns the exact amount.** The wallet derives the
delivery key, decrypts the amount and checks the one-time key and
commitment in [the output reader](../../src/output.rs). Each new output
has its own keys. The old debit marker prevents a second spend. There
is no chain of earlier proofs in the new output, and a validating node
does not need a private copy of the amount.

**The public still sees a ring, a fee, a time and a budget.** This
changes the master-level accounting contract. The previous budget can
understate unspent old claims. The current budget can overstate current
claims. Their sum bounds the total under the checked funding assumptions.
Neither budget is an exact measure of the corresponding private funds.
Use test funds only. Private solo renewal is the only renewal mode in v15.

## Run locally

From the repository root with the usual offline dependencies and RandomX
available, start each participant with the same build and fresh data.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo run --release --jobs 1 --offline --locked -- shell
```

With a mature receipt from the preceding period, either renew to the
same wallet or supply a recipient and fee. Substitute the retained block
label and output index shown by the wallet.

```text
coins alice 2
renew alice 2 HEIGHT INDEX
renew alice 2 HEIGHT INDEX bob fee 5
```

Use one command per receipt. The default fee is two atoms. The wallet's
`renewable` label checks the period, maturity and minimum fee. A chosen
ring still needs public budget room. Confirmation must precede expiry.
The wallet rejects an invalid fee, an unavailable source or a zero net
amount. There is no public fallback. The Rust API is
[Wallet::renew](../../src/wallet/renewal.rs).

The default paid build uses `.xad-expiry/private-renewals-v15/` and
accepts `XADDEV28` full snapshots and `XADLOC28` local snapshots.
The unpaid build has its own directory and format. No chain migration
is provided. A separate seal domain binds the first 345,600-master
boundary and subsequent signatures to these rules. A peer still needs
an independently authenticated parent to validate a truncated segment.

## Recovering a wallet across a cut

A wallet can rescan retained records with its keys. It needs no local
table mapping old serials to new serials. A confirmed fresh output in
the retained half remains discoverable even if the node prunes its
full slave body. The compact record still has the encrypted delivery,
the commitment and the spend information. The wallet checks for a
subsequent spend and applies the accepted period scale when appropriate.

[The recovery proof](Recovery.lean) assumes that the wallet can open
the retained statements and distinguish spend markers. A backup must
cover the receiving keys. Saving keys cannot revive an
output discarded at the cutoff. If the owner misses the deadline or
a renewal is still unconfirmed when the old output expires, there is
no retained credit to recover. A reorganization can also remove an
earlier confirmation. Rescan the accepted branch.

## What changes on the wire

The [signed tag](../../src/transaction/expiry.rs) is 0 for an ordinary
payment and 10 for a renewal. Validators reject all other tags.
The new receipt, fee, authorization by one of the 16 ring members,
debit marker, positive credit proof, balance equation and any required
conversion are checked together. The
[compact verifier](../../src/transaction/fail_stop/funding/compact.rs)
checks the selected source against the new credit plus fee. A renewal
must have one input and one output.

| Signed transaction | Funding proof | Full v15 |
|---|---:|---:|
| Ordinary 1 → 1 | 7,918 | 10,414 |
| Ordinary 1 → 2 | 11,733 | 14,658 |
| Ordinary 2 → 1 | 10,780 | 14,477 |
| Ordinary 2 → 2 | 14,594 | 18,720 |
| Solo, no reduction | 7,918 | 10,414 |
| Solo, prior reduction | 12,498 | 15,306 |

Sizes are bytes before relay and block framing. Each total already
includes the funding proof. The 13,114-byte figure in the
[pinned reference](signed-sizes.txt) is the older v14 proof for an
ordinary one-input, two-output payment. The conversion form remains
identifiable. The node checks the conversion relation whenever the
previous seal requires it. Additional shortcuts studied in Lean are
separate.

A master still has a public count of solo renewals. A reservation marker
uses the top bit of the created-backing field. No additional header
bytes are needed. The numerical amount returned by `created()` excludes
that flag. An authenticated old [boundary witness](../../src/ledger/boundary.rs)
uses eight additional bytes per distinct source position compared with
the pinned v14 format. Each stored private credit drops a one-byte
split marker. After the full carry, the closing pool section occupies
32 bytes on the paid network or 24 on the unpaid network. Earlier empty
slots and two obsolete counters no longer consume 2,764,808 bytes per
strand at a cut.
Neither the address nor the ordinary ring statement acquires a limit
field. Local in-memory accounting and indexes take additional space.

## What a validator checks

1. Obtain a public nominal upper limit for every old ring position. A
   reward has a known share. An ordinary payment position is bounded by
   its entire payment group's available funding, clipped to capacity.
   A split can therefore give several outputs the same outer bound.
   These values come from the public funding trail. Wallet observations
   never alter them.
2. Take the largest of the 16 limits. Convert it downward with the same
   integer ratio as the prior seal. Call the result `R`. Reject a missing
   reference or `R ≤ fee`. The amount equations imply
   `fee + 1 ≤ actual gross ≤ R`. The marker proves no such fact on its
   own. A known wallet receipt fixes a more precise demand locally.
3. For each master, sum the reservations into `D`. The miner and validator both derive this sum. The previous
   unallocated budget must cover it and any remaining maturity holds.
   The [master pool](../../src/pool/expiry.rs) deducts `D` from the old
   budget and credits it to the current budget. The new current budget is
   `carry + D + subsidy + prover reward`. Miner payout remains
   exactly `subsidy + validated fees`. Fees never mint extra stock.
4. While a private reservation is present in the current period, require
   the current budget plus all remaining scheduled miner subsidies through
   the cut to fit under the retained limit. The check continues on later
   ordinary masters. At the seal, a period with uncertainty has zero
   reduction. A period with exact current accounting can use the existing
   reduction rule. Unallocated previous backing expires, and the retained
   upper bound becomes the next opening budget.
5. The [payment trail](../../src/ledger/trail/network.rs) checks individual
   possibilities and distinct inputs. The wallet can additionally check
   the actual amount it received. The compact record keeps the fee and
   the same one-byte policy tag as the signed payment. A node derives
   the minimum renewal debit, `fee + 1`, and recomputes the upper limit
   from authenticated sources. Use `Transaction::is_renewal()` to distinguish renewals
   from ordinary payments and `apply_master` to replay signed backing
   transfers with their reservation flag.

For example, the signed two-renewal test uses a synthetic parent with a
200-atom upper limit for every eligible position. Two independent owners
spend 100 and 101 atoms with fees of 2 and 5. The public reservation is
400, the public minimum is 9 and the recipient decrypts a total of 194.
No one receives the unused 199 atoms of budget. They can still back old
receipts, and the conservative rule can deny later renewals that would
fit if their exact values were disclosed.

## What remains observable

The ring may contain only publicly known payouts of the same size.
Then the fee can suffice to calculate the net payment. A unique funding
assignment, a later disclosure or a tight budget can also reveal it.
An archive can retain old observations after the protocol drops old
bodies. Expiry ends spendability, without erasing outside copies.
No frequency of successful inference has been measured.

The public integer identity concerns **backing**. Exact receipt
conservation additionally needs correct funding equations, sound public
bounds and one-use records. This experiment does not establish detection
of every hidden inflation under simultaneous cryptographic failure.
[Reservation.lean](Reservation.lean) treats the arithmetic for solo
histories. It assumes checked payment relations and valid catalogs.
It does not verify Rust, cryptographic privacy, network inclusion,
independent bootstrap from an unknown parent or universal renewal
availability. The richer [inference research](README.md) includes
separate examples and refinements that the node does not implement.

## Reproduce the checks

Run the focused [test script](node.sh) from this directory. It uses
the local offline Rust cache, checks the wallet command, signed
renewals and ticket handling, and verifies all four ordinary payment
shapes in a fresh process.

```sh
./node.sh
```

To run the regular suite from the repository root, use

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --jobs 1 --offline --locked -- --test-threads=1
```

The sparse-parent tests use a synthetic sealed source catalog. The
two-owner case mines an ordinary RandomX ticket. Other fixtures use a
deterministic work verifier to exercise validation without mining an
entire retention window. Full transaction proofs still run. The cutoff
budget test replays the remaining 345,599 scheduled integer steps.

The [wallet recovery test](../../src/transaction/renewal.rs)
backs up a wallet before payment. It closes the period with a signed
100-atom renewal, removes the full body and restores the backup. The
wallet finds 98 atoms while the node retains an upper bound of 198.
After maturity the restored wallet signs again and delivers 96 atoms
using a fresh serial and the same transaction length.

That fixture simulates a sparse prior history. The normal append path
correctly rejects the missing masters. A test-only helper reconstructs
their integer entries for the window check and runs the normal effects,
accounting, truncation and sealing code for the closing master. The
next period uses ordinary append. This test does not validate the
missing signatures or reproduce a complete chain from genesis.
