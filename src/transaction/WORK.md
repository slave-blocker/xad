# Sender work and block expansion

A payment inside the baseline needs no expansion stamp. To qualify for
expansion, a sender solves a work stamp before signing. The fee and stamp are part of the CLSAG message. Changing
either requires a fresh signature. The recipient can be offline. A valid
stamp proves a qualifying result was signed, without identifying which
computer performed the search.

The sender bids a total fee in atoms. The wallet defaults to the consensus
minimum of one atom (0.0001 XAD) per ordinary payment. Swap funding,
claims and refunds each carry a bid. A [private renewal](RENEWALS.md)
costs at least two atoms. The [local relay minimum](../node/RELAY.md)
can be higher. Bids are public, so an unusual fee can make a payment
easier to recognize. The miner receives the scheduled subsidy plus
verified fees. Expansion preserves the subsidy and RandomX ticket rules.

## Local selection

When building a block, the node orders public candidates by descending
fee per byte of the complete serialized transaction. To compare A and B,
it compares `fee_A × bytes_B` and `fee_B × bytes_A` as 128-bit integers.
For instance, 8 atoms for 8,000 bytes wins against 10 atoms for 15,000
bytes if both payments qualify.

The miner tries each payment at its turn and skips one that cannot fit or
lacks the required work. A payment with extra work has no ranking advantage.
Here is a race for a position that takes a 15,000-byte payment into the
110–120% band. All three payments have that size.

| Fee | Signed level | Outcome |
|---:|---:|---|
| 100 atoms | 0 | Ineligible at this position |
| 7 atoms | 2 | Wins this position |
| 3 atoms | 4 | Considered for the next position |

Equal fee rates use the peer-agreement order first, then the earliest
public round and transaction ID. Private stems stay out. Only selected
payments supported by the peer panel can enter the existing local omission
review, up to a quarter of the payment budget. This review can briefly
defer a block. It cannot reserve space ahead of a higher bid. Fee ranking
is a local policy because validators cannot know every bid a miner saw.
They can independently enforce work, fee bounds and balance.

## Choosing a level

Use `work alice` to see the current setting or `work alice 3` to select
level 3 for new transactions. Levels run from 0 to 10. Opening a wallet
resets it to 0. Existing signed payments keep their level, including
prepared swap transactions and signed renewals.

| Level | Expected trials | Multiple of 4,096 trials | Ceiling at a 300,000-byte baseline |
|---:|---:|---:|---:|
| 0 | 0 | 0× | 300,000 bytes |
| 1 | 8,192 | 2× | 330,000 bytes |
| 2 | 16,384 | 4× | 360,000 bytes |
| 3 | 32,768 | 8× | 390,000 bytes |
| 4 | 65,536 | 16× | 420,000 bytes |
| 5 | 131,072 | 32× | 450,000 bytes |
| 6 | 262,144 | 64× | 480,000 bytes |
| 7 | 524,288 | 128× | 510,000 bytes |
| 8 | 1,048,576 | 256× | 540,000 bytes |
| 9 | 2,097,152 | 512× | 570,000 bytes |
| 10 | 4,194,304 | 1,024× | 600,000 bytes |

Trial counts assume independent uniform hashes. An individual solution
can take one try. No level guarantees inclusion.

## Exact validation rule

Let B be the greater of 300,000 bytes and the median of the previous
100 serialized block sizes on the same strand, using all available samples
at startup. For an even count, round the midpoint down. W is the full
encoded block length including signed master, ticket, any merged-mining
proof, repeated key images, all summaries, slave headers and coinbase.
Let t[i] be each serialized payment length in block order and L[i] its
signed level. The overhead H is W minus the sum of those lengths.
Require H ≤ B and W ≤ min(2B, 32 MiB). For every payment i require

```text
H + sum(t[j] for j ≤ i) ≤ floor(B × (10 + L[i]) / 10)
```

All overhead counts before the first payment. Each payment must qualify
for the band containing its last byte, even when it straddles a threshold.
Work on an earlier payment cannot cover a later one. At B = 300,000,
a level-0 payment ending at byte 300,001 fails even if the previous
payment supplied level 10.

The [builder and verifier](../block/packing.rs) maintain one running
ceiling C, initialized to B. On adding a transaction with length t and
level L, set C to the smaller of C + t and floor(B × (10 + L) / 10).
The first term preserves all previous limits because the new payload
sits after every earlier payment. The second enforces the new payment's
own limit. Checking W ≤ C therefore accounts for new header bytes against
all earlier limits as well. This check is independent of the fee ordering
policy and applies in the actual order chosen by the miner.

Each renewal uses the same work and packing rules as an ordinary payment.
A transaction over the 64 KiB slave target must occupy a slave alone
and fit the master weight limit.

## Version 15 wire format

A plain payment uses ring policy tag 0, ordinary inputs and only address
outputs. The [wire decoder](wire.rs) checks the statement size before
reading the authorizations. Each input adds a 926-byte CLSAG and a
64-byte proof of serial possession. The sizes include all mandatory
proofs. No transaction carries zero padding.

| Inputs → outputs | Signed statement | Authorizations | Total bytes |
|---|---:|---:|---:|
| 1 → 1 | 9,424 | 990 | 10,414 |
| 1 → 2 | 13,668 | 990 | 14,658 |
| 2 → 1 | 12,497 | 1,980 | 14,477 |
| 2 → 2 | 16,740 | 1,980 | 18,720 |
| Solo renewal | 9,424 | 990 | 10,414 |
| Solo renewal with conversion | 14,316 | 990 | 15,306 |
| Solo with a signed limit | 5,608–9,424 | 990 | 6,598–10,414 |
| Solo with a signed limit and conversion | 10,498–14,316 | 990 | 11,488–15,306 |

Renewals use policy tag 10. Their first eight nonce bytes encode the
gross limit in little-endian order, with zero for no declaration. The
remaining 24 bytes are random. Only a prior reduction adds the conversion
fields and remainder proof. The reader checks the corresponding size
even if the inner proof length was changed to match a shorter or longer
payload. Tests for the [proof layout](fail_stop/funding/compact/packed.rs)
cover both ends of the permitted reduction interval.

Use transaction version 15 with master format `0x68`. Start a fresh development
chain and keep earlier payment bodies, snapshots and pins separate.

### Payment privacy requirements

- Keep input selection, change, decoy sampling and 16-member rings.
  Compare the same spend, bid and work level when measuring savings.
- Prove the full interval from one atom through strand capacity for
  every ordinary credit, including a single output funded by rewards.
  No public ring-derived intervals belong in the payment, the retained
  credit record or the statement used to spend it later.
- For a given plain input and output count, both the proof length and
  total signed length stay constant across amounts, ring composition,
  height, fee, work level and scale reductions.
- Preserve CLSAG, serial possession, independent serial and amount
  conservation, Bulletproofs+ and the recipient's opening checks.
  Count every byte of mandatory evidence, including authorizations.

The privacy tests cover the wire and the
wallet test confirms the selected receipts.
Public ring members and fee information can still constrain amounts.

### Header and references

All integers below use little-endian byte order. The first 49 bytes
end with the input count.

| Offset | Bytes | Field |
|---:|---:|---|
| 0 | 1 | Version 15 |
| 1 | 1 | Strand |
| 2 | 5 | Fee in atoms, below strand capacity |
| 7 | 1 | Current period in the low nibble and source period in the high nibble |
| 8 | 4 | Scale shortfall in atoms, zero when there is no reduction |
| 12 | 4 | Sender work stamp |
| 16 | 32 | Sealed period anchor |
| 48 | 1 | Input count |

Each period number is a boundary divided by 345,600 and must be in
0 through 6. The current boundary determines the scale epoch. The source
number identifies the physical period of all ring members, even when a
renewal crosses the height wrap. The validator still checks this period
against the ledger and the payment type.

Each [ring](references.rs) uses 58 bytes. The 32 MiB block limit and
the minimum 4 KiB of embedded proof per output allow at most 8,192
payment outputs. Add the 256 reserved reward positions to obtain
8,448 slots per height. For source boundary `start`, number each
output as `(height - start - 1) × 8,448 + output_index`.

Write the low three bytes of all 16 numbers in ring order. Their
high bytes `h[i]` are nondecreasing and range from 0 to 174. Adding
the zero-based position gives 16 strictly increasing numbers below 190.
Write their rank in the next ten bytes.

```text
rank = sum of C(h[i] + i, i + 1) for i = 0 through 15
```

Here C(n, k) is a binomial coefficient, zero for n below k. Reject
ranks at or above C(190, 16). Recover the positions from last to first
by taking the largest x with C(x, i + 1) at most the remaining rank.
Subtract that term and set `h[i] = x - i`. Reject numbers outside
the period and any duplicate or out-of-order member. Sorting is already
a ring rule, so decoding preserves every member's position.

Action 0 is an ordinary spend.
For a claim or refund, the low four bits identify the public lock's
position in the ring. The high four bits are 1 for a claim and 2 for
a refund. A claim also carries the 32-byte preimage. The pruned record
retains the complete lock ID.

The output count follows the inputs. After the outputs, read one proof
bundle containing the 32-byte nonce, Bulletproofs+, a u16 length and
the packed conservation proof. The ring policy byte ends the statement.

### Proof and signature packing

The [conservation encoder](fail_stop/funding/compact/packed.rs) uses
the public proof layout. A G1 point has one 48-byte field element.
A G2 point has two. The first element of either point has 55 possible
leading bytes. Map `80–9a`, `a0–ba` and `c0` to 0–26, 27–53 and 54.
The second element of G2 has 27 possible leading bytes, `00–1a`,
which already represent 0–26.

For each group of up to 19 elements, let each radix be 55 or 27
as above. Encode the leading digits as one little-endian mixed-radix
integer, first digit least significant. Its width is the number of
bytes needed to represent the product of those radices minus one.
Follow it with the 47-byte tails in order. Even the last short group
uses its exact width. Neither the width nor the grouping depends on
the digit values.

The verifier uses the checked ring count, output count, signed renewal
limit, fee and public conversion or swap rules to reconstruct the layout. Reject a wrong
length or any code at or above its radix product. Restore the original
BLS12-381 compressed point bytes before normal decoding, subgroup
checks and verification of every proof equation. The optional detached
attachment keeps its existing encoding.

A payment [CLSAG](../crypto/clsag.rs) starts with the 52-byte auxiliary
point. Write the low 51 bytes of the initial challenge and each of the
16 responses in order, then their 17 three-bit fragments in a seven-byte
little-endian integer. The initial challenge occupies the low three
bits. The top five bits of the final byte must be zero. Reconstruct each
scalar and apply the usual canonical scalar check.

Ordinary outputs carry the amount commitment, encrypted delivery, independent
binding and debit key. The verifier derives the range from the protocol's
strand capacity. Every ordinary credit proves that its amount minus one is
between zero and `CAPACITY - 1`, inclusive. The proof is mandatory for
single-output payments as well as splits. A renewal with a signed
limit `U` uses `U − fee − 1` for the maximum offset. Reject a limit
at or below the fee, above capacity or different from the master slot.
A renewal that converts units also proves the remainder against the
public conversion divisor.

Output tag 7 remains the public reward. Tags 14, 15 and 16 identify address,
invoice and swap-lock outputs respectively. The decoder rejects any other
tag. Boundary records use credit tag 4 followed by the debit key and
binding. A separate eight-byte boundary witness field holds the public
source limit used for renewal accounting.

The stamp is `(level << 28) | nonce`. Levels 11 through 15 are invalid.
Level 0 requires a zero counter and skips the search. At higher levels
the wallet tries counters from 0 through 2²⁸ − 1 and reports failure on
exhaustion. The stamp takes the same space at every level.

Use [XAD's hash function](../crypto/mod.rs), which takes 32 output bytes
from SHAKE256 after the raw prefix `XAD/dev/1` and the domain and fields,
each prefixed by its own little-endian 64-bit byte length.

```text
statement = encode(core with zero stamp) || encode(policy)
seed      = hash("sender/statement/v15", statement)
digest    = hash("sender/work/v15", seed, little_endian_u32(stamp))
signed    = encode(core with actual stamp) || encode(policy)
message   = hash("transaction/statement", signed)
```

All nonzero payment levels require at least
`12 + level` leading zero bits, starting with the most significant bit
of the first digest byte. The statement includes the strand, period
anchor, inputs, outputs, embedded proofs and policy. A detached proof
is bound by its digest. CLSAG and the serial possession
proof cover the same statement with the actual stamp. A lucky
digest with additional zeroes grants only the declared level.

Current payments use tag 0. Solo renewals use tag 10. Nodes reject
all other tags. Locally pruned records rely on pins
created after full validation. Only full bodies permit independent
verification. This mechanism prices block admission in expected work.
It gives no bound on network traffic, attempted invalid messages, hardware
advantages, censorship or sustained growth of the rolling median.

## Reproduction

The full-block test funds separate wallets
on the first 90 masters and builds a candidate for height 91. It uses
real payment proofs, signatures, wire encoding and ledger validation
with a simulated ticket hash. The candidate exceeds 300,000 bytes by
at most 10%. The node rejects it at level 0 and keeps its tip. The miner then
skips an ineligible higher bid and includes a 7-atom level-1 bid ahead of
a 3-atom level-2 bid. The test checks the final reward, the packer's byte
estimate and the receiving node's acceptance. The peer test
checks the ranking when four voters endorse only the lowest bid.

Restore the [local tests](../../README.md#local-tests-and-research). Run the
focused checks from the repository root with local dependencies.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --all-features -- --include-ignored sender_work fee_rate_bids
cargo test --release --locked --offline --all-features -- compact_payments_include_their_proofs_in_slaves
cargo test --release --locked --offline --lib -- --test-threads=1 solo_renewal private_renewal
```
