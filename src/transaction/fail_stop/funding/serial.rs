//! A one-time debit identifier. For a ledger point K = aG the selector
//! enforces aS = G. This fixes S even for an unbounded prover. K and S
//! are in the same source group. Neither is an amount generator.
use super::*;
use crate::crypto::curve::pack;

fn derive(domain: &[u8], secret: Scalar) -> Fr {
    let bytes = Zeroizing::new(pack(secret));
    let mut wide = Zeroizing::new([0; 64]);
    use sha3::digest::XofReader;
    crate::crypto::stream(domain, &[&*bytes]).read(&mut *wide);
    Fr::from_bytes_wide(&wide)
}

pub(crate) fn account_key(spend: Scalar) -> G1 {
    G1::generator() * derive(b"funding/account/v1", spend)
}

pub(crate) fn destination(public: G1, offset: Scalar) -> G1 {
    public + G1::generator() * derive(b"funding/offset/v1", offset)
}

pub(crate) fn opening(spend: Scalar, offset: Scalar) -> Fr {
    derive(b"funding/account/v1", spend) + derive(b"funding/offset/v1", offset)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Serial(pub(super) G1);

impl Serial {
    fn inverse(secret: Fr) -> Result<Fr> {
        Option::from(secret.invert()).ok_or(Error("zero debit key"))
    }

    pub(crate) fn new(secret: Fr) -> Result<Self> {
        Ok(Self(G1::generator() * Self::inverse(secret)?))
    }

    // Curve41417 encodes 414 y bits and a sign. Bit 414 is always clear.
    // Use this disjoint namespace in the existing per-strand spent set.
    pub(crate) fn marker(self) -> Compressed {
        let mut bytes = [0; WIDTH];
        bytes[..48].copy_from_slice(&bls12_381::G1Affine::from(self.0).to_compressed());
        bytes[51] = 0x40;
        bytes
    }
}

impl Encode for Serial {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
    }
}

impl Decode for Serial {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let point = G1::decode(input)?;
        require(point != G1::identity(), "empty debit serial")?;
        Ok(Self(point))
    }
}

// Prevent a bystander copying a pending serial into an unrelated payment
// and blocking the owner. This proves control of the marker only. Neither
// this check nor its hash is used in the algebraic conservation argument.
#[derive(Clone)]
pub(crate) struct Possession {
    challenge: Fr,
    response: Fr,
}

impl Possession {
    fn challenge(message: &Hash, serial: Serial, nonce: G1) -> Fr {
        let digest = hash(
            b"funding/serial/v1",
            &[message, &serial.bytes(), &nonce.bytes()],
        );
        let mut wide = [0; 64];
        wide[..32].copy_from_slice(&digest);
        Fr::from_bytes_wide(&wide)
    }

    pub(crate) fn prove(
        message: &Hash,
        serial: Serial,
        secret: Fr,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        let nonce = Zeroizing::new(nonzero(rng));
        let challenge = Self::challenge(message, serial, G1::generator() * *nonce);
        let response = *nonce - challenge * Serial::inverse(secret)?;
        Ok(Self {
            challenge,
            response,
        })
    }

    pub(crate) fn verify(&self, message: &Hash, serial: Serial) -> Result<()> {
        let nonce = G1::generator() * self.response + serial.0 * self.challenge;
        require(
            self.challenge == Self::challenge(message, serial, nonce),
            "invalid debit serial possession",
        )
    }
}

impl Encode for Possession {
    fn encode(&self, out: &mut Vec<u8>) {
        self.challenge.encode(out);
        self.response.encode(out);
    }
}

impl Decode for Possession {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            challenge: Fr::decode(input)?,
            response: Fr::decode(input)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    #[test]
    fn marker_is_canonical_separate_and_cannot_be_copied_with_its_proof() {
        assert!(Serial::new(Fr::zero()).is_err());
        assert!(Serial::from_bytes(&G1::identity().bytes()).is_err());
        let secret = nonzero(&mut OsRng);
        let marker = Serial::new(secret).unwrap();
        assert_eq!(marker.0 * secret, G1::generator());
        assert!(Point::decompress(marker.marker()).is_err());
        assert_eq!(
            Serial::from_bytes(&marker.bytes()).unwrap().marker(),
            marker.marker()
        );
        let proof = Possession::prove(&[1; 32], marker, secret, &mut OsRng).unwrap();
        proof.verify(&[1; 32], marker).unwrap();
        assert!(proof.verify(&[2; 32], marker).is_err());
    }
}
