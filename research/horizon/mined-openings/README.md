# Mined ferry certificates and consensus payouts

[Read the eight-page PDF](XAD-Mined-Ferry-Opening.pdf) or open the
[standalone pdfLaTeX source](XAD-Mined-Ferry-Opening.tex).
This local study uses XAD revision `898c7e6ec295bcd7c48bada55fb040a5529a3219`.
It supersedes the earlier sender-funded proposal. The protocol issues the
premium to the miner who includes the certificate.

## What the chain pays for

The winning ticket miner publishes a reproducible assignment for 128
compatible registered receipts. A valid claim **requires one extra atom
of issuance in the coinbase**. The assigned group has earned its single
payment as soon as the master is accepted on the active branch. The miner
does not collect a transfer from a signer. The opening leaves every
receipt unspent. A later successful renewal can pay ordinary fees to a
different miner. The first miner keeps the premium even if nobody boards.

One atom, 128 seats, a 12-bit opening job, one paid group per master and
oldest eligible group first are experimental choices. The price is
0.0001 XAD. This is a proposed change to issuance implemented in a
disposable source tree. No installed wallet, active node or live funds
are involved.

## Decision procedure

1. Use registrations already confirmed on the selected strand's parent.
   The proof domain in this revision is `renewal/paid-seat-with-options/v1`.
   A receipt authorizes a public assignment without authorizing a spend.
   The version change prevents silently reinterpreting earlier proofs.
   Registration still costs at least one fee atom per seat and a payment
   can register at most 64 seats. A sponsor can pay that existing fee.
2. Keep the existing compatibility classes, including source category,
   period anchor and amount scale. Within each class use increasing
   (confirmation height, output ID) order. Split into consecutive groups
   of 128 and number complete groups across classes from slot zero in
   order of the last member's confirmation position. Keep redeemed records
   in this order. A pre-opening redemption permanently skips its group
   on this branch. An incomplete tail waits for later registrations.
3. If the last seat arrived at height `r`, freeze at the first
   `f >= r` with `f mod 4 = 1`. Use the next master's hash as the draw.
   Both must be confirmed. Select the oldest intact, unpaid, seeded group.
   The opening has to leave a later height before expiry. Other groups
   cannot overtake the first eligible one. If it conflicts with a renewal
   in the proposed block, leave off the claim or choose another block body.
4. Compute the plan, labels and opening work as specified below. Insert
   the claim before ordinary RandomX. The final three bits of the ticket
   digest select the strand as usual. The ticket key signs the master.
   Only the selected strand's claim can earn a payout. An unclaimed strand
   pays zero premium. A bad selected claim invalidates the block.
5. After the ordinary work and transaction checks, reconstruct the group
   from the parent, verify the opening work and reject same-block redemptions
   from that group. Check the public premium flag, integer credit and actual
   reward. Record the slot only after acceptance. Rewind restores the surviving
   branch's payments and registry. Slots reset when the spending period ends.

An unclaimed group is still derivable from chain data. Publishing the claim
fixes a common, branch-specific plan that survives later four-master draws.
The economic service is a durable assignment. A wallet can already have
off-chain options before the opening. The rule neither promises an increase
in live choices nor demonstrates that anyone received an invitation.

## Encoding and verification

The experiments use the project's ordinary domain-separated SHAKE256 hash
`H` with its existing field length prefixes. Fixed integers use the XAD
little-endian encoding. The names below abbreviate hash domains.

| Domain | Input fields in order |
|---|---|
| `ferry/issue-plan/v1` | strand, period anchor, compatibility class, slot, freeze master ID, draw master ID, concatenated registration records |
| `ferry/issue-label/v1` | plan, output ID |
| `ferry/issue-job/v1` | strand, current parent ID, compressed ticket public key, slot, plan |
| `ferry/issue-work/v1` | job, opening nonce |

Each record is its registration height followed by the encoded ferry seat.
The consensus rule verifies 128 distinct receipt keys. Sort by label digest
then by output ID. Number the results 0 through 127. Nonce and payout key
do not enter the label order. An opening nonce passes if the first 12
digest bits are zero. Expected trials under uniform hashing are 4,096.
This additional work does not change fork weight.

The extension follows the ticket's ordinary nonce. It contains a one-byte
mask and a pair of 32-bit integers (slot, opening nonce) per set bit in
ascending strand order. Length is `1 + 8 * popcount(mask)` bytes. Empty,
single-claim and all-eight encodings take 1, 9 and 65 bytes respectively.
The explicit slot lets a wallet or a pruned node recover the reference
from the signed master. Validators also compute the expected slot locally.
Nine bytes is the measured layout for one claim, with no minimality claim.
The signed numeric pool uses bit 30 of its entry tag for the premium.
Boundary snapshots add an eight-byte retained-period counter. The
experimental master and renewal format bytes are `0x38` and `0x28`.

The serial order has a useful implementation property. Appending a
registration fills exactly one class tail. The receipt that fills a tail
defines the next global slot, so an ordinary append never sorts the entire
registry. The cursor moves past paid or damaged groups. A lookup reads the
selected group and derives its 128 labels. Memory still grows with the
registry. A rewind rebuilds this index from retained history.

## What the passenger can do

For each seven-bit nonzero direction `a`, label `x` gets the 64 seats
`p` with `parity(a & p) == parity(a & x)`. This yields 127 choices per
receipt in 254 rosters. Each direction supplies a complementary pair.
Two different options through one signer share 31 companions. Every other
seat appears in exactly 63 of the 127 options. That meets the lower bound
on the maximum repetition of a companion for these parameters.

The review path takes the slot, direction and owner's output ID. It
derives the label side and the actual four rings of 16. The signing path
rechecks the plan and the reviewed directory against the current branch.
One CLSAG authorization covers one chosen directory. A complete renewal
requires all 64 members and at least two fee atoms per member. A later
refusal can still strand a particular signature. An earlier submission
may remain valid after the wallet considers a replacement.

The [exact counts](counts.txt) assume a present signer and willingness
from every remaining owner before signing. One missing seat leaves 64
choices and two leave 32. Exactly 2,667 of 333,375 absent triples block
every choice through the signer. No network uptime model enters consensus.

The minimum number of absent seats that hits the entire family is eight.
Any seven labels have at most six independent differences from the first.
Some nonzero normal is perpendicular to all of them. All seven then lie in
one half and the opposite half remains full. The set consisting of zero
and the seven unit vectors meets both halves for every nonzero normal.
This explains why one signer can lose all options while a full ferry
for other people still exists.

## Money and incentives

For base subsidy S, fees F, deductions D and verified premium B in {0, 1},
the block must satisfy all three equations.

    coinbase       = S + F + B
    pool credit    = D + S + B
    gross issuance = S + B

Fees are inside D. The premium matures with the miner's reward. The
integer audit checks the amount and height bounds. The block validator
also checks the paid event. Validating amounts alone cannot establish
registration eligibility or ticket work.

No premium is possible in the first 345,600 heights. In a later period
the first two and last heights are unavailable. Each strand can issue
at most 345,597 bonus atoms per period. The second bound is the sum of
the whole 128-seat groups per compatibility class. The tail reserve grows
by 345,600 atoms per strand. That reduces the cutoff retention ceiling by
34.56 XAD in this build. At 120 seconds per master on each of eight strands,
5,760 bonuses would amount to 0.576 XAD per target day. Block heights
govern issuance regardless of the elapsed time.

A miner can control many outputs and may recover registration fees when
mining its own payments. A group requires at least 128 fee atoms in prior
registrations, so the one-atom bonus is at most 1/128 of those fees.
That ratio does not bound the net cost to a miner who also collects fees.
Inclusion and the future draw can also be influenced by block producers.
The price is illustrative. The protocol cannot infer independent ownership,
actual delivery, availability or the value of the service from the certificate.
Publishing stable group membership creates a linkability cost. The opening
does not publish the payment destination or the masked contribution.

The two numerical limits are ceilings. Fee funding, output maturity,
registration timing and redemptions can all make them unattainable on a
specific branch. This experiment makes no claim to independent detection of
every monetary failure or to privacy under arbitrary participant behavior.

## What ran

The [recorded Rust results](results.txt) include all 163 test outcomes
and the experiment's output. The release library run passed 158 tests
with zero failures. Five tests already marked as ignored stayed out of
the run. The lab includes its own complete 64-member settlement.

| Check | Observation |
|---|---|
| Zero-fee master on the same parent | Native RandomX produced an ordinary reward of 6,000 atoms and a certified reward of 6,001 atoms. The opening miner decrypted the certified reward. |
| Certificate size | The master plus its slave bodies used 5,178 bytes with an empty mask and 5,186 with a single claim. All 256 masks round-tripped. Each truncated extension failed to decode. |
| Registration ordering | The index matched a full sort for 1,000,000 synthetic rows spread over three classes. It produced 7,812 complete groups and 64 remaining seats. Removing one member from every eleventh group skipped 711 slots and left 7,101 eligible. |
| Branch replacement | Rewinding a pruned copy removed the extra atom. Replacing the certified block restored it once. A different draw at the same slot invalidated the earlier wallet review. |
| Actual authorization | Of 127 candidate directories through a signer, only the chosen one accepted the contribution. After four intervening masters, 64 owners signed a complete renewal. A separate miner received 6,128 atoms including 128 in fees. One complementary roster remained and total premiums stayed at one atom. |
| Conflict | A competing ticket and master with the opening and 64 simultaneous redemptions from that group passed mining and failed validation. Wrong slot, bad work and a duplicate claim also failed. An unselected strand received zero. |
| Public ledger | 1,036,800 consecutive integer transitions exercised two cuts with maximum height-based premium counts. The audit rejected missing, excess, duplicate and unmarked credit. |

The registration fixture begins at a sparse synthetic sealed parent with
independently generated receipt keys. Two real payments each register 64
seats. Setup and intervening masters use simulated work. The opening,
competing claims and later settlement use native RandomX at test difficulty.
The tests exercise the signing guard using stored test spending data.
They do not run a user interface, a public peer network or an end-to-end
history from genesis. The large registration test uses positions alone.
The public ledger test uses synthetic amount statements without mining a
million blocks or supplying a million opening proofs.

## Reproduce locally

From this directory on the XAD workstation, run the following in sequence.

```sh
python3 -B check.py
./lab.sh
./pdf.sh
```

The [mathematical checks](check.py) use Python 3.10+ and the standard
library. The [lab script](lab.sh) uses the local Rust toolchain, locked
offline dependencies, native RandomX and the existing project sysroot.
It copies sources into `build/mined-openings/trial.*`, applies the
[consensus patch](consensus.patch) there and adds the five modules below.
The source checkout stays unchanged. Up to two build jobs finish before
tests start. The default filter uses a single test thread and runs
ledger and opening checks. `./lab.sh opening` selects the opening checks.
`./lab.sh full` selects all enabled library tests with two test threads.
The PDF build runs
pdfLaTeX twice without shell escape and extracts the resulting text.

| File | Purpose |
|---|---|
| [opening.rs](opening.rs) | Slots, ordering reference, group index, draw, claim checks and roster derivation |
| [ticket.rs](ticket.rs) | Ticket encoding, opening preparation and strand-mask checks |
| [mined_choice.rs](mined_choice.rs) | Reviewed assignment and guard before signing |
| [mined_test.rs](mined_test.rs) | Registration payments, mining, validation, reorganization and settlement |
| [amount_tests.rs](amount_tests.rs) | Three periods of independent public integer accounting |

The isolated branch runs with `--no-default-features`. Its supplemental
issuance columns track ferry premiums. Paid ZeroSync checkpoints are
disabled and joint accounting would need a separate design. Activation,
migration of older records, actual registration throughput, fee economics
and interoperability are outside this experiment.
