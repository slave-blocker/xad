# Keeping unused candidates in every spending ring

The [first directory test](DIRECTORY.md) uses each selected output both
as a source of masking keys and as a monetary input. That saves bytes.
It also tells an observer that every selected output has been spent.
The [second version](credential.rs) keeps these roles separate. A
wallet still transmits once and uses only old-period records. It must
already control an unrelated eligible receipt as well as the receipt it
wants to renew. This is a material new restriction.

## What moves

In the signed fixture, 16 months each contain six two-output splits.
The first four positions in each month form four fixed membership
rings of 16. The remaining eight positions form eight disjoint funding
rings of 16. A complete group has 64 wallets. The fixture assigns each
one membership receipt and one funding receipt before submissions.
Eight funding outputs per ring are chosen from the shuffled eligible
records. There is no assignment service in the protocol. Holding both
receipts is an assumption of this example.

Each wallet creates a self-renewal using its funding receipt alone.
It derives the pairwise masks using its membership receipt, signs a
digest of the masked contribution into the renewal and attaches a
separate one-use membership proof covering the signed record and
its proof. Only the funding input has a monetary effect. The public
verifier requires 16 distinct membership uses in each membership ring,
eight distinct ordinary spends in each funding ring, the same aggregate
and pool checks, and disjoint sets of public input candidates.

For membership, a domain-specific additive offset t is derived from the
directory and a member's public key P. The public key in the membership
ring is P + tG. Its owner uses the corresponding one-time scalar x+t.
The second CLSAG row uses the public commitment C of the member and a
fresh pseudo commitment C−dG with random d. The witness is the adjusted
scalar and d for the same hidden slot. The statement covers the directory,
the membership ring number and the exact payment bytes. The adjusted
key image serves only to detect repeated use in the directory. It never
enters the ordinary spent set. The test compares this image with the
two ordinary images. Inequality on a sample does not prove unlinkability.
The use of related public keys in multiple roles needs independent review.

## What the public counts imply

For one funding ring there are C(16,8) = 12,870 possible consumed sets
if the only facts are the ring and eight distinct uses. Every candidate
occurs in some sets and is absent from others. For eight labeled posts
the number of injective assignments is 16! / 8! = 518,918,400. For each
post, fixing any one candidate leaves 15! / 8! assignments. With only
these counts and a uniform prior, each candidate has probability 1/16.
This is a statement about counting before further evidence. An exact
total, related receipts, known positions, previous spending and network
metadata can constrain it further. There is no demonstrated posterior
anonymity bound for the full system.

All 64 credentials participate, revealing which membership records
were used in that capacity. They do not thereby reveal a debit. The
collector has the same early access to aggregate blindings as in the
first design. The complete-graph ideal pad theorem applies with the
assignment of the membership roles as its permutation. No proof here
covers the joint signature, repeated-key and monetary transcripts.

## Failure conditions

Completion still requires every designated membership holder. In
addition, the combined funding choices must hit the eight quotas.
For independent uniform ring choices, ignoring ownership conflicts,
the probability of exactly eight in each ring is

    64! / ((8!)^8 × 8^64).

The generation harness conditions on success by constructing suitable
holdings in advance. It demonstrates feasibility of a valid instance.
It cannot establish viable live participation. Allowing arbitrary
substitution after a missing post would need a new privacy argument.
Neither design addresses all the constraints of general deployment.

The proof adds a ring number, a 52-byte image, a 52-byte pseudo
commitment and a 926-byte CLSAG bundle. These 1,031 bytes cover a
separate eligibility statement. The signed payment also has two more
calendar bytes because the fixture has twelve eligible outputs per
month. The predicted record is 7,357 bytes including the monetary
proof and record framing.
