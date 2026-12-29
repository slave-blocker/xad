# Sender work and block expansion

A payment inside the baseline needs no expansion stamp. Ferry seat
and closing work still apply. To qualify for expansion, a sender solves a work stamp
before signing. The fee and stamp are part of the CLSAG message. Changing
either requires a fresh signature. The recipient can be offline. A valid
stamp proves a qualifying result was signed, without identifying which
computer performed the search.

The sender bids a total fee in atoms. The wallet defaults to the consensus
minimum of one atom (0.0001 XAD) per ordinary payment or registered seat.
Swap funding, claims and refunds each carry a bid. A public renewal
costs at least two atoms. A [renewal batch](RENEWALS.md)
combines 64 signed bids of at least two atoms each, for a minimum of
128 atoms. The [local relay minimum](../node/RELAY.md) can be higher. All
bids are public, so an unusual fee can make a payment easier to recognize.
The miner receives the scheduled subsidy plus verified fees less the
one-atom burn per registered seat. Expansion
does not reduce the subsidy or change the RandomX ticket.

## Local selection

When building a block, the node orders public candidates by descending
miner fee per byte of the complete serialized transaction. Registration
with k seats and bid B pays the miner B − k. For a batch, the node uses
the sum of member fees divided by the encoded batch size. To compare A
and B, it compares `fee_A × bytes_B` and `fee_B × bytes_A` as 128-bit
integers. For instance, 8 atoms for 8,000 bytes wins against 10 atoms for
15,000 bytes if both payments qualify.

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
prepared swap transactions and signed renewal submissions.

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

### Ferry work

A [public solo renewal](RENEWALS.md#public-solo-renewal) uses ordinary
sender work. Level zero requires none. Higher levels cover the signed
amount disclosure as part of the payment statement.

At level 0 the [ferry](RENEWALS.md#temporary-ferries) requires work at
registration and closing. Only the optional payment work counts toward
expansion.

| Who | Target in leading zero bits | What the proof covers |
|---|---:|---|
| Wallet reserving a seat | 12 | Old output and receipt bound to their strand, category, sealed period and scale. Checked on-chain. |
| Collector proposing a roster | 12 | Current tip, partition, roster and collector key. Checked off-chain. |
| Neighbor acknowledging delivery | 12 | Both session keys and the exact signed proposal. Checked off-chain. |
| Sender choosing level 1–10 | 12 + level | The payment, fee and projection, including any registrations or signed renewal share digest and directory. |
| Collector closing the ferry | 23 | All 64 signed payment IDs in order, the directory, construction certificate, parent and next RandomX difficulty. |

The collector searches once per closed batch on that parent, before
ticket mining. The fixed target costs 8,388,608 expected hashes. The
[closing proof](RENEWALS.md#closing-a-batch) grants no expansion, extra
fees or strand work. Nodes check it even when the batch fits the baseline.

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

The existing [renewal exception](RENEWALS.md#rollover-and-availability)
keeps a single indivisible batch eligible on a quiet strand. When a block
contains only that batch and the coinbase, W may reach 2 MiB if overhead
fits B. Validators check every signature and any claimed expansion work.
Mixed blocks and larger blocks use the normal inequalities, with the
lowest signed member level applied to the entire batch. The 64 KiB slave
packing rule and its single oversized transaction exception still apply.

## Version 11 wire format

Ordinary outputs carry the amount commitment, encrypted delivery, independent
binding and debit key. The verifier derives the range from the protocol's
strand capacity. Every ordinary credit proves that its amount minus one is
between zero and `CAPACITY - 1`, inclusive. The proof is mandatory for
single-output payments as well as splits. A renewal that converts units
also proves the remainder against the public conversion divisor.

Output tag 7 remains the public reward. Tags 14, 15 and 16 identify address,
invoice and swap-lock outputs respectively. On address and invoice tags,
bit 7 marks the first shuffled position of a two-output payment with no
lock. This keeps both sides of a split in separate ferry categories. Tags
8 through 13 are retired. Boundary ring records use credit tag 3 and
store the marker as a canonical 0 or 1 after the debit key and binding.

The low 32 bits of the period word carry the boundary. Its upper 32 bits
carry the stamp. The stamp is `(level << 28) | nonce`. Levels 11 through
15 are invalid. Level 0 requires a zero counter and skips the search,
including for renewal members. At higher levels the wallet tries counters
from 0 through 2²⁸ − 1 and reports failure on exhaustion. This adds zero
bytes to a current-period payment. A combined renewal has a zero header
stamp. Its seal carries a [57-byte certificate](RENEWALS.md#how-wallets-agree-on-a-group)
immediately after the parent, followed by 64 public fees encoded as
canonical unsigned LEB128, then 64 stamps, both
in member order, followed by a little-endian u32 closing nonce and a
32-byte commitment. Verification checks the sum against the header fee and
reconstructs every signed member with its own fee and stamp. Bids from
2 through 127 atoms occupy one byte each, adding 64 bytes to a batch
if every bid is in that range. The collector hashes all 64 signed
IDs in order starting at the directory digest. The [closing proof](RENEWALS.md#closing-a-batch)
covers this chain, the directory, certificate, parent and next difficulty. The ticket
commits to the result. A new parent requires new closing work.

Use [XAD's hash function](../crypto/mod.rs), which takes 32 output bytes
from SHAKE256 after the raw prefix `XAD/dev/1` and the domain and fields,
each prefixed by its own little-endian 64-bit byte length.

```text
statement = encode(core with zero stamp) || encode(projection)
seed      = hash("sender/statement/v11", statement)
digest    = hash("sender/work/v11", seed, little_endian_u32(stamp))
```

All nonzero payment levels require at least
`12 + level` leading zero bits, starting with the most significant bit
of the first digest byte. The statement includes the
strand, period anchor, inputs, outputs, embedded proofs and the current
payment tag, registration list or renewal directory. A detached proof or masked share is
bound by its digest. The CLSAG message uses the actual stamp. A lucky
digest with additional zeroes grants only the declared level.

Ordinary payments retain tag 0. Independent members use tag 4.
Paid registrations and certified ferries use tags 6 and 8 respectively.
Tags 1–3, 5 and 7 are rejected. Start
with a fresh development chain. Locally pruned records rely on pins
created after full validation. Only full bodies permit independent
verification. This mechanism prices block admission in expected work.
It gives no bound on network traffic, attempted invalid messages, hardware
advantages, censorship or sustained growth of the rolling median.

## Reproduction

The [full-block test](../block/packing/tests.rs) funds separate wallets
on the first 90 masters and builds a candidate for height 91. It uses
real payment proofs, signatures, wire encoding and ledger validation
with a simulated ticket hash. The candidate exceeds 300,000 bytes by
at most 10%. The node rejects it at level 0 and keeps its tip. The miner then
skips an ineligible higher bid and includes a 7-atom level-1 bid ahead of
a 3-atom level-2 bid. The test checks the final reward, the packer's byte
estimate and the receiving node's acceptance. The [peer test](../node/funding/tests.rs)
checks the ranking when four voters endorse only the lowest bid.

Run the focused tests from the repository root with local dependencies.

```sh
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cargo test --release --locked --offline --all-features -- --include-ignored sender_work fee_rate_bids
cargo test --release --locked --offline --all-features -- compact_payments_include_their_proofs_in_slaves
cargo test --release --locked --offline --all-features -- --ignored signed_renewal_batch
```
