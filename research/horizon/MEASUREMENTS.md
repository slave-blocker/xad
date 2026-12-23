# Byte accounting and scope

The [recorded run](results/run.log) completed seven Rust tests.
[check_costs.py](check_costs.py) reads the imported raw logs and recomputes
the master and payment sizes. [The resulting CSV](results/costs.csv)
separates signing, verification, work, transport and block bytes.
Durations are single samples under a two-core limit. Only the two
HORIZON rows include actual signed payment generation and payment audits.

## Fifty checked one-input renewals

| Experiment | Payment slaves | Signed master | Coinbase slave | Complete bytes |
|---|---:|---:|---:|---:|
| Public renewal size projection | 271,060 | 3,329 | 319 | 274,708 |
| Imported private trial reconstructed | 314,560 | 3,475 | 319 | 318,354 |
| Fixed roster, measured | 327,560 | 3,805 | 319 | 331,684 |
| Ticket reply, measured | 327,560 | 3,805 | 319 | 331,684 |

The first two rows are calculated comparisons. For the public projection,
repeat the 5,420-byte same-scale one-input record from the imported
`renew.csv` 50 times. Twelve such records fit per slave. The imported
private trial measured 119,450 signed bytes, 194,850 proof bytes, 200
framing bytes and five 12-byte headers. It reported a 325,954 capacity
charge including a conservative allowance for expansion. Treating that
charge as the encoded block would overstate the comparison.

Both projections use the prior lab convention of 523 master bytes
including one coinbase summary, a ticket and one signature. Add a
16-byte second deduction, 52 bytes per ordinary key image and 38 per
payment slave. The private projection adds two count bytes and a 144-byte
seal. The 420-byte knowledge-work object in the earlier trial already
contains a 316-byte ticket and 104-byte proof. The projection reuses
those slots, as in its capacity calculation. A separate final signature
covering the subsequent seal would cost another 104 bytes. The old
positive trial used a test inventory for the opening. It did not issue
a single, independently signed complete master in this format.

The new block adds 13,330 bytes over that private projection. Each of
the 50 records adds a 52-byte one-use public key, a 104-byte possession
proof and a 104-byte row signature. The master adds 200 bytes of link
nonces, 96 of branch hashes, 32 of roster ID and two extra format bytes.
The new format has an independent final master signature and no extra
knowledge-work proof. Public and hidden renewals use different source
histories. These are size comparisons, not security-equivalent choices.

All 50 payments use original units and a one-cent minimum source. Each
of the 32 source splits gives two fresh accounts totaling 1.65 XAD.
A random permutation of 64 receipts followed by a 50-entry prefix
necessarily includes at least 18 complete sibling pairs. These values
are correlated. The ideal independent prior in the theoretical
counterexample is not a claim about their distribution. The two
variants are mutually exclusive fixture histories.

## Scaling only

In these separate runs, the new mask arithmetic, one-use keys, responses,
admission work, chain links, RandomX, aggregate proofs, pool checks,
master and coinbase are exercised. Random buffers replace the signed
payment and proof portions. They are never presented to a payment
validator as genuine. The width model assumes 64 receipts per month
over 16 months, or 12 bytes for a ring, up from four in the signed run.
The extra eight bytes push ten records over the 64 KiB limit.

| Payments | Slaves excluding coinbase | Payment bytes with headers | Master | Block with coinbase | Signed responses |
|---:|---:|---:|---:|---:|---:|
| 50 | 6 | 327,972 | 3,843 | 332,134 | 9,800 |
| 100 | 12 | 655,944 | 6,871 | 663,134 | 19,600 |
| 200 | 23 | 1,311,876 | 12,889 | 1,325,084 | 39,200 |
| 500 | 56 | 3,279,672 | 30,943 | 3,310,934 | 98,000 |
| 1,000 | 112 | 6,559,344 | 61,071 | 6,620,734 | 196,000 |

For n payments in s payment slaves, the signed master occupies
815 + 56n + 38s bytes. Each filled payment slave uses 59,034 bytes in
the scale runs, compared with 65,512 in the signed run. One thousand
responses took 8.60 seconds for the serial wallet and collector work
in this sample. That timing excludes network delivery and verification
of all ordinary payments. It is not a live throughput estimate.

Only the 50-entry runs fit the initial lab weight limit of 600,000.
The driver models 100 low-demand masters, then fills at each current
limit until the simulated policy would permit the charge. The scale
runs first fit after 0, 150, 200, 251 and 302 simulated prior heights.
The archived controller is a model. Its history and the sparse receipt
fixture are independent. The tests do not establish that a concrete
node would accept these blocks today.

## Transport outside the block

The 50-entry signed run stamped 327,800 bytes of envelopes, including
an eight-byte nonce and a two-byte payment length per post. There are
9,800 additional response bytes in either mode. A stamp does not cover
a response. The original timing fixture treats the early response as
part of the same delivery without serializing an outer network frame.
For mode 0, even a roster without a count needs 156n bytes of keys and
possession proofs if it must be transmitted from scratch. For mode 1
the wallet must learn the winning proposal. At minimum the test
candidate preheader plus ticket occupies master minus 144 seal bytes,
52 pool bytes and 104 final signature bytes. Full verification also
requires the slave bodies and prior history if uncached. If unicast
in full to each wallet, the proposal alone would therefore cost
n times (block bytes minus 300), exclusive of network framing. These
costs are not part of chain storage.

An all-member response dependency can be costly near expiry.
[availability.py](availability.py) computes p^n under independent,
identical success probability p before a deadline. At p = 0.999 the
chance all replies arrive is 95.12% for 50 and 36.77% for 1,000.
See [sensitivity table](results/availability.csv). This is arithmetic
under an illustrative assumption. A single deliberate refusal can
stall either all-member path, independently of this probability.
