# Experimental fail-stop payments

The [single-ledger funding attachment](FUNDING.md) reuses the algebra below.
The rest of this page describes the separate original Book experiment. It keeps XAD's Curve41417 CLSAG
signature with 16 members and a Bulletproofs+ check on every payment. A
separate BLS12-381 proof binds the funding record to the full 52-byte image,
a response and a value. The ordinary node rejects this wire format.
No new Curve41417 amount generator is used.

```sh
cargo run --release --locked --features experimental-fail-stop --example fail_stop
cargo test --release --locked --features experimental-fail-stop --lib fail_stop
```

The [example](../../../examples/fail_stop.rs) uses ephemeral in-memory
wallets and no network. Use disposable inputs only. There is no audit,
formal anonymity proof, persistent one-use key store or recovery protocol.

## Scope

[Book](book.rs) starts with the 16 equal rewards from height 1 of one
strand. It allows one ordinary input, one or two outputs and a public fee.
It checks maturity, canonical references, unique destinations and spent
images. The first possible spend is at height 61. The last supported
height is 345,600. There is no further issuance in this model.

The sole public pool starts at the initial subsidy. Each fee moves from
the remaining balance into a separate fee total. The two integers alone
cannot certify hidden claims. The algebraic proof below is essential.
The book does not implement masters, a network halt, migration, pruning,
reorganizations, swaps, multiple inputs or the full XAD monetary safeguard.

## Space and cost

These are serialized byte counts from the tests. The first two transfers
have zero fee. The mixed ring includes a previously created private output.

| Payment | Bytes |
| --- | ---: |
| Reward transfer, 24 reference bytes | 9,983 |
| Mixed-ring transfer, 32 reference bytes | 9,991 |
| Reward split, 3-atom fee | 23,707 |
| Mixed-ring split, 1-atom fee, 32 reference bytes | 36,483 |

One invoice is 632 bytes off-chain with the version 6 address. Validators share 13,636 bytes of
parameters once. Each signature is 936 bytes, the accompanying response
64 bytes and the selection proof 7,104 bytes. The last figure includes
15 pairs of G1 points, a pair of G2 points, 16 product proofs of 288
bytes each and an 864-byte linear proof. Compressed points occupy
[48 and 96 bytes](https://docs.rs/bls12_381/latest/bls12_381/notes/serialization/index.html).

A reference costs nine bytes for a full height and index, or one for a
positive index difference up to 255 at the same height. A transfer with
16 full references reaches 10,103 bytes. Proof sizes can also change with
the public fee. The 10,000-byte target only holds for some transfers.

A release example on the development machine took approximately 0.6 s
to decode and accept a transfer, 1.3 s for a reward split and 2.1 s for
a mixed split. These are single-run observations. No throughput guarantee
follows from them.

## Who sees what

* The recipient prepares an independent, single-use destination and a
  masked invoice. Anyone with the invoice can recognize the destination
  on the ledger. Deliver each invoice privately. A public reusable stealth
  address would need a different design.
* The payer sees the invoice and amounts. It derives the ordinary mask
  and an independent encryption key from a fresh ephemeral exchange.
  The encrypted amount and authentication tag occupy 24 bytes. The payer
  also rerandomizes the invoice's five points.
* The recipient checks the destination, authenticated amount, Curve41417
  commitment, masked invoice and the separate BLS amount. Receipt
  recognition alone does not establish that the image is still unspent.
* Observers see references, one CLSAG image, the fee, output count,
  commitments, proofs and the response. A ring of equal rewards already
  reveals the combined payment value. A single such output has a publicly
  inferable value. Two outputs can split that budget privately.
* The observer's inability to determine amounts or indices is a
  computational privacy goal. It has not been proved for this composition.
  Total cryptographic failure can destroy privacy and authorization.

## Why an accepted payment has a bounded funding source

Assume a correctly implemented prime-order group, nondegenerate pairing,
canonical subgroup decoding, a common pinned parameter set and a valid
parent book. The following argument allows an unbounded prover. All
scalar equations involving group points use exponent notation. Validators
check the equations by group operations and pairings. They never need
private coordinates.

### Parameters and amounts

In [setup.rs](setup.rs) each polynomial has two public columns. The
first is fixed and monic. For each coefficient A, the second coefficient
B must satisfy B = d A for a single d. With Q the opposite generator and
K a fixed point, the certificate contains U = rQ, V = dQ + rK and one
T = rA per coefficient. Import checks both equations independently.

```text
e(A,U) = e(T,Q)
e(A,V) = e(B,Q) e(T,K)
```

The two pairing arguments are reversed for the other source group.
The first equality forces T = rA. Substitution in the second gives
B = dA, where d is determined by V minus rK. This argument also applies
if the setup randomness becomes known. Generate parameters honestly for
privacy and agree on the same bytes before accepting any payments.

The top two coefficients of the right columns give the matrix with
columns (1,b) and e(1,b). An amount pair E therefore opens to exactly
one scalar E₁ − b E₀ even if the two individual masks are ambiguous.
A wallet derives the masks from its ordinary opening and checks both
points. A ciphertext inconsistent with them can burn value. It cannot
give a correct wallet a larger accepted receipt.

### One member for every payment equation

The [selector](selector.rs) encodes weights wᵢ as two-component points
Cᵢ = d rᵢ + z wᵢ and the index as Y = f s + h t. Here d,z and f,h
are the columns of triangular matrices with determinant one. Deriving
the final Cᵢ as z minus all previous Cᵢ enforces a sum of one. The
four componentwise pairing checks for each i impose

```text
Cᵢ (Y − i h)ᵀ = d πᵢᵀ + θᵢ fᵀ.
```

Projecting out d on the left and f on the right gives wᵢ(t − i) = 0.
The indices are distinct in the field. Exactly one wᵢ is one, and the
others vanish. The [linear checks](linear.rs) use exactly those weights
to impose M ξ = Σ wᵢ xᵢ. Projecting each encoded witness onto z removes
its correction term.

The six [invoice rows](invoice.rs) require a single mask, both 208-bit
halves of the actual CLSAG image, a response, and two coordinates of the
difference between total credits plus fee and that source's amount.
The first row fixes the mask. The two limbs fix at most one possible
image for that record. Rejecting a repeated image therefore prevents
funding a second payment from the same record. A collision can strand
funds. Neither a hash nor an additional spend marker identifies the debit.

The payer signs with that same slot through XAD's CLSAG implementation.
Validators check the same ring and image in both mechanisms. An arbitrary
malformed invoice might encode an image unrelated to its destination.
There is no unconditional proof of CLSAG signer identity. The monetary
argument only needs the unique debit selected by the supplementary proof.

### A bounded integer instead of a field residue

The [range proof](range.rs) uses the [factor encoding](factors.rs).
For a public limit T, choose m such that 2ᵐ − 1 ≤ T < 2ᵐ⁺¹ − 1.
For each full byte, select five of the eleven fixed weights. Their sum
plus 126 covers exactly 0 through 255. Scale each group by its byte
position. Remaining bits use pairs of zero and a power of two. A final
pair of zero and T − (2ᵐ − 1) covers the residual interval. The tests
enumerate the entire byte alphabet. For T = 0 a zero pair keeps both
polynomial degrees positive.

Write P(X) = ∏ (X + weight). The records encode two masked polynomials
C,D with degrees k,l. In exponent notation let A = aα and B = bβ be
the two pairs of public columns with monic a,b. Let R = Cₖ − 1 and
S = Dₗ − 1. The proof supplies H,K and two affine vectors U,V.
Each equality is checked at more distinct points than its degree.

```text
C D = P + Aᵀ H + Kᵀ B
R D = αᵀ H + Vᵀ B
C S = Kᵀ β + Aᵀ U
R S = αᵀ U + Vᵀ β
```

Subtract a times the second and b times the third from the first and
add ab times the fourth. This gives (C − aR)(D − bS) = P. Both factors
are monic. Unique factorization forces the second factor to select l
roots with their multiplicities. Its next coefficient plus the offset
is exactly the amount projection above. Even an arbitrary selection
across digit boundaries cannot exceed the sum of all positive weights
or fall below the sum of all negative weights. After the offset these
extremes are T and zero. They fit without field wrap. A full unsigned
64-bit proof occupies 19,440 bytes.

Each original reward is MINER_SHARE. With one input, no descendant can
exceed this amount. A mixed-ring split bounds both outputs by MINER_SHARE
minus the fee. When every candidate is a bootstrap reward, the input
value is fixed and bounding the first output also bounds the change.
A zero-fee transfer inherits its input range. Otherwise a single output
from a mixed ring requires a bound as well. The verifier derives these
cases from the message. The scalar modulus exceeds two u64 credits
plus a u64 fee. Consequently conservation is ordinary integer equality.
Do not reuse the reward bound for arbitrary parents or multi-input spends.

## Failure evidence and halting

The independent receiver samples four uniform scalars u,v,z,t. Its
two hidden response points are uQ + vJ and zQ + tJ for a fixed J. For
intent challenge c it releases (u + cz, v + ct). The fourth selection
row checks this pair against the chosen invoice. CLSAG covers the whole
payment, its response and the selection proof.

Condition on both points and at most one previously published response.
At a different challenge there are exactly q equally likely honest
responses for group order q. This follows by varying one free scalar
of the slope opening. A forger without the private randomness matches
the honest pair with probability 1/q for a single attempt. Otherwise
the recipient has two distinct openings of the same point. If distinct
intents have the same challenge, walking backwards over the length-bound
compression chain gives two different 64-byte blocks with the same result.

[Certificate](evidence.rs) carries a type byte and either two scalar
pairs or two compression inputs. All 129 bytes can be checked against
fixed maps, with no supplied bases or private wallet state. A certificate
demonstrates a security failure. It does not identify a thief or prove
that a particular human withheld consent. Copied secrets, invoice reuse,
a different record with a conflicting image and multiple releases fall
outside the probability argument. A mempool signature already counts as
a release. The example's one-use guard is in memory only.

The book rejects an invalid payment without halting. It halts on a
verified certificate. Tests reject false reports and exhaust the response
count in a toy group. No actual cryptographic failure was generated.

## Background

The [fail-stop signature model](https://doi.org/10.1137/S009753979324557X)
motivates the response. The pairing equations draw on
[Groth and Sahai](https://eprint.iacr.org/2007/155),
[Escala and Groth](https://eprint.iacr.org/2013/662) and
[Wang et al.](https://eprint.iacr.org/2023/1857). Those works do not
establish privacy or production safety for this experimental combination.
