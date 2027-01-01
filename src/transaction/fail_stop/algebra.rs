//! Arithmetic and strict encodings for the optional proof layer. The
//! identity is a valid polynomial coefficient. The transaction still uses
//! nonzero Curve41417 public keys and CLSAG images.
use super::*;
use bls12_381::{
    G1Affine, G2Affine, G2Prepared, Gt,
    hash_to_curve::{ExpandMsgXmd, HashToCurve},
    multi_miller_loop,
};
use setup::Element;
use sha2_09::Sha256;

pub(super) fn scalar(rng: &mut impl CryptoRngCore) -> Fr {
    let mut bytes = Zeroizing::new([0u8; 32]);
    loop {
        rng.fill_bytes(bytes.as_mut());
        bytes[31] &= 0x7f;
        if let Some(value) = Option::from(Fr::from_bytes(&bytes)) {
            return value;
        }
    }
}

pub(super) fn nonzero(rng: &mut impl CryptoRngCore) -> Fr {
    loop {
        let value = scalar(rng);
        if value != Fr::zero() {
            return value;
        }
    }
}

pub(super) fn fixed(label: &[u8]) -> G2 {
    <G2 as HashToCurve<ExpandMsgXmd<Sha256>>>::hash_to_curve(
        label,
        b"XAD_fail-stop_v1_BLS12381G2_XMD:SHA-256_SSWU_RO_",
    )
}

pub(super) fn fixed_left(label: &[u8]) -> G1 {
    <G1 as HashToCurve<ExpandMsgXmd<Sha256>>>::hash_to_curve(
        label,
        b"XAD_fail-stop_v1_BLS12381G1_XMD:SHA-256_SSWU_RO_",
    )
}

impl Encode for Fr {
    fn encode(&self, out: &mut Vec<u8>) {
        self.to_bytes().encode(out);
    }
}

impl Decode for Fr {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Option::from(Self::from_bytes(&input.array()?)).ok_or(Error("non-canonical proof scalar"))
    }
}

macro_rules! point_codec {
    ($projective:ty, $affine:ty) => {
        impl Encode for $projective {
            fn encode(&self, out: &mut Vec<u8>) {
                <$affine>::from(self).to_compressed().encode(out);
            }
        }

        impl Decode for $projective {
            fn decode(input: &mut Reader<'_>) -> Result<Self> {
                // from_compressed includes the curve and subgroup checks.
                let point = <$affine>::from_compressed(&input.array()?);
                Option::<$affine>::from(point)
                    .map(Self::from)
                    .ok_or(Error("invalid proof point"))
            }
        }
    };
}
point_codec!(G1, G1Affine);
point_codec!(G2, G2Affine);

pub(super) fn read_array<T: Decode, const N: usize>(input: &mut Reader<'_>) -> Result<[T; N]> {
    let items = (0..N)
        .map(|_| T::decode(input))
        .collect::<Result<Vec<T>>>()?;
    items.try_into().map_err(|_| Error("wrong proof dimension"))
}

pub(super) fn write<T: Encode>(items: &[T], out: &mut Vec<u8>) {
    for item in items {
        item.encode(out);
    }
}

// One separate final exponentiation for every equality. Grouping a whole
// proof under a single hash challenge would change its soundness claim.
pub(super) fn check(terms: &[(G1, G2)]) -> Result<()> {
    let terms = terms
        .iter()
        .filter(|(a, b)| a != &G1::identity() && b != &G2::identity())
        .map(|(a, b)| (G1Affine::from(a), G2Prepared::from(G2Affine::from(b))))
        .collect::<Vec<_>>();
    let pairs = terms.iter().map(|(a, b)| (a, b)).collect::<Vec<_>>();
    let result = multi_miller_loop(&pairs).final_exponentiation();
    require(result == Gt::identity(), "invalid proof equation")
}

#[derive(Clone)]
pub(super) struct Bases<P: Element = G1> {
    pub blind: [P; 2],
    pub value: [P; 2],
    pub other_blind: [P::Other; 2],
    pub other_value: [P::Other; 2],
}

impl<P: Element> Bases<P> {
    // Each matrix is triangular with determinant one. The second row
    // of the blinding column only affects privacy, never independence.
    pub fn protocol() -> Self {
        Self {
            blind: [P::base(), P::fixed(b"selector/weight")],
            value: [P::zero(), P::base()],
            other_blind: [P::Other::base(), P::Other::fixed(b"selector/index")],
            other_value: [P::Other::zero(), P::Other::base()],
        }
    }

    pub fn hide(&self, value: Fr, mask: Fr) -> [P; 2] {
        std::array::from_fn(|i| self.blind[i] * mask + self.value[i] * value)
    }
}

pub(super) fn masks(mask: Scalar) -> Zeroizing<[Fr; 3]> {
    use crate::crypto::{curve::pack, stream};
    use sha3::digest::XofReader;

    // Bootstrap rewards have public zero masks.
    if mask == Scalar::ZERO {
        return Zeroizing::new([Fr::zero(); 3]);
    }
    let bytes = Zeroizing::new(pack(mask));
    let fields = [&bytes[..]];
    let mut source = stream(b"fail-stop/opening/v1", &fields);
    Zeroizing::new(std::array::from_fn(|_| {
        let mut wide = Zeroizing::new([0; 64]);
        source.read(&mut *wide);
        Fr::from_bytes_wide(&wide)
    }))
}
