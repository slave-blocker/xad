//! Schnorr proofs for expiry accounting, tickets and off-chain templates.
//! A Chaum-Pedersen proof identifies the conditional output a swap key
//! image consumes. Every transaction input still requires CLSAG.
use super::{
    Hash,
    clsag::image_base,
    curve::{G, Point, Scalar, challenge, random},
};
use crate::codec::{Decode, Encode, Reader};
use crate::{Result, require};
use rand_core::CryptoRngCore;
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
pub struct Proof {
    c: Scalar,
    s: Scalar,
}

impl Encode for Proof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.c.encode(out);
        self.s.encode(out);
    }
}

impl Decode for Proof {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            c: Scalar::decode(input)?,
            s: Scalar::decode(input)?,
        })
    }
}

fn image_challenge(message: &Hash, public: Point, image: Point, a: Point, b: Point) -> Scalar {
    challenge(
        b"swap/link",
        &[
            message,
            &public.compress(),
            &image.compress(),
            &a.compress(),
            &b.compress(),
        ],
    )
}

impl Proof {
    fn sign(domain: &[u8], message: &Hash, secret: Scalar, rng: &mut impl CryptoRngCore) -> Self {
        let nonce = Zeroizing::new(random(rng));
        let c = challenge(
            domain,
            &[message, &(G * secret).compress(), &(G * *nonce).compress()],
        );
        Self {
            c,
            s: *nonce - c * secret,
        }
    }

    fn valid(&self, domain: &[u8], message: &Hash, public: Point) -> bool {
        let a = G * self.s + public * self.c;
        !public.is_identity()
            && !a.is_identity()
            && self.c == challenge(domain, &[message, &public.compress(), &a.compress()])
    }

    pub(crate) fn prove_debit(
        message: &Hash,
        secret: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Self {
        Self::sign(b"expiry/debit/v1", message, secret, rng)
    }

    pub(crate) fn verify_debit(&self, message: &Hash, public: Point) -> Result<()> {
        require(
            self.valid(b"expiry/debit/v1", message, public),
            "invalid expiry debit proof",
        )
    }

    pub fn sign_ticket(message: &Hash, secret: Scalar, rng: &mut impl CryptoRngCore) -> Self {
        Self::sign(b"ticket/owner", message, secret, rng)
    }

    pub fn verify_ticket(&self, message: &Hash, public: Point) -> Result<()> {
        require(
            self.valid(b"ticket/owner", message, public),
            "invalid ticket signature",
        )
    }

    // Off-chain proof of control of a proposed seat. Never a spend authorization.
    pub(crate) fn reserve(message: &Hash, secret: Scalar, rng: &mut impl CryptoRngCore) -> Self {
        Self::sign(b"renewal/reserve/v1", message, secret, rng)
    }

    pub(crate) fn verify_reservation(&self, message: &Hash, public: Point) -> Result<()> {
        require(
            self.valid(b"renewal/reserve/v1", message, public),
            "invalid seat reservation",
        )
    }

    pub(crate) fn sign_readiness(
        message: &Hash,
        secret: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Self {
        Self::sign(b"renewal/ready-owner/v1", message, secret, rng)
    }

    pub(crate) fn verify_readiness(&self, message: &Hash, public: Point) -> Result<()> {
        require(
            self.valid(b"renewal/ready-owner/v1", message, public),
            "invalid ferry readiness signature",
        )
    }

    pub fn sign_template(message: &Hash, secret: Scalar, rng: &mut impl CryptoRngCore) -> Self {
        Self::sign(b"relay/subtemplate", message, secret, rng)
    }

    pub fn verify_template(&self, message: &Hash, public: Point) -> Result<()> {
        require(
            self.valid(b"relay/subtemplate", message, public),
            "invalid template signature",
        )
    }

    pub(crate) fn sign_ferry(message: &Hash, secret: Scalar, rng: &mut impl CryptoRngCore) -> Self {
        Self::sign(b"renewal/coordinator/v1", message, secret, rng)
    }

    pub(crate) fn verify_ferry(&self, message: &Hash, public: Point) -> Result<()> {
        require(
            self.valid(b"renewal/coordinator/v1", message, public),
            "invalid ferry proposal signature",
        )
    }

    pub fn bind_image(message: &Hash, secret: Scalar, rng: &mut impl CryptoRngCore) -> Self {
        let public = G * secret;
        let base = image_base(public);
        let nonce = Zeroizing::new(random(rng));
        let c = image_challenge(message, public, base * secret, G * *nonce, base * *nonce);
        Self {
            c,
            s: *nonce - c * secret,
        }
    }

    pub fn verify_binding(&self, message: &Hash, public: Point, image: Point) -> Result<()> {
        let a = G * self.s + public * self.c;
        let b = image_base(public) * self.s + image * self.c;
        require(
            !public.is_identity()
                && !image.is_identity()
                && !a.is_identity()
                && self.c == image_challenge(message, public, image, a, b),
            "wrong output key image",
        )
    }
}

impl Proof {
    // The reporter must never be able to choose the public point.
    pub(crate) fn verify_generator(&self) -> Result<()> {
        let message = crate::crypto::hash(b"safety/amount/v4", &[&[0]]);
        require(
            self.valid(b"safety/generator/v4", &message, *super::curve::H),
            "invalid generator proof",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SafetyProof, node::Node};
    use rand_core::OsRng;

    #[test]
    fn generator_evidence_requires_the_protocol_point() {
        let secret = random(&mut OsRng);
        let msg = crate::crypto::hash(b"safety/amount/v4", &[&[0]]);
        let proof = Proof::sign(b"safety/generator/v4", &msg, secret, &mut OsRng);
        assert!(proof.valid(b"safety/generator/v4", &msg, G * secret));
        let mut wire = vec![0];
        proof.encode(&mut wire);
        let mut node = Node::new();
        assert!(
            node.report(SafetyProof::from_bytes(&wire).unwrap())
                .is_err()
        );
        assert!(node.halt_proof().is_none());
        wire[0] = 1;
        assert!(SafetyProof::from_bytes(&wire).is_err());
    }
}
