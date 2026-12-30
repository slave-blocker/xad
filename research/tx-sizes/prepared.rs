use super::*;

// Imported into the selector of the test-only crate. Keep the two base
// points outside the wire. The prover only needs public group elements.
mod prepared {
    use super::*;

    const POSITIONS: usize = 2 * RING_SIZE;
    const BYTES: usize = 2 * 96 + POSITIONS * 48;

    pub(super) struct Table {
        pub(super) h: G2,
        pub(super) k: G2,
        pub(super) divisors: [G1; POSITIONS],
    }

    fn generate(rng: &mut impl CryptoRngCore) -> Result<Vec<u8>> {
        let seed = Zeroizing::new([nonzero(rng), nonzero(rng)]);
        let mut bytes = Vec::with_capacity(BYTES);
        for &s in seed.iter() {
            (G2::generator() * s).encode(&mut bytes);
        }
        for z in 1..=POSITIONS {
            let inverse = Zeroizing::new(invert(seed[0] + fr(z) * seed[1])?);
            (G1::generator() * *inverse).encode(&mut bytes);
        }
        Ok(bytes)
    }

    fn read(bytes: &[u8]) -> Result<Table> {
        require(bytes.len() == BYTES, "wrong selector setup length")?;
        let mut input = Reader::new(bytes);
        let [h, k] = read_array::<G2, 2>(&mut input)?;
        require(
            h != G2::identity() && k != G2::identity(),
            "empty selector base",
        )?;
        let divisors = read_array::<G1, POSITIONS>(&mut input)?;
        let mut base = h;
        for &divisor in &divisors {
            base += k;
            check(&[(divisor, base), (-G1::generator(), G2::generator())])?;
        }
        require(input.remaining() == 0, "trailing selector data")?;
        Ok(Table { h, k, divisors })
    }

    pub(super) static TABLE: LazyLock<Table> = LazyLock::new(|| {
        let bytes = generate(&mut rand_core::OsRng).expect("nonzero selector denominators");
        read(&bytes).expect("checked trial selector bases")
    });

    #[test]
    fn trial_selector_setup_checks_every_position() -> Result<()> {
        let bytes = generate(&mut rand_core::OsRng)?;
        assert_eq!(bytes.len(), 1728);
        read(&bytes)?;
        assert!(read(&bytes[..BYTES - 1]).is_err());
        let mut extended = bytes.clone();
        extended.push(0);
        assert!(read(&extended).is_err());
        for i in 0..2 {
            let mut altered = bytes.clone();
            let part = &mut altered[i * 96..(i + 1) * 96];
            let point = G2::from_bytes(part)?;
            part.copy_from_slice(&(point + G2::generator()).bytes());
            assert!(read(&altered).is_err());
            altered[i * 96..(i + 1) * 96].copy_from_slice(&G2::identity().bytes());
            assert!(read(&altered).is_err());
        }
        for slot in 0..POSITIONS {
            let mut altered = bytes.clone();
            let offset = 2 * 96 + slot * 48;
            let point = G1::from_bytes(&bytes[offset..offset + 48])?;
            altered[offset..offset + 48].copy_from_slice(&(point + G1::generator()).bytes());
            assert!(read(&altered).is_err());
        }
        Ok(())
    }
}

use prepared::TABLE;

// The table supplies only H, K and the per-position divisors. Each
// payment sends a fresh A and both corresponding products.
impl Sender {
    pub(super) fn write(out: &mut Vec<u8>, rng: &mut impl CryptoRngCore) -> Self {
        let blind = Zeroizing::new([nonzero(rng), nonzero(rng)]);
        let [b, n] = *blind;
        let scalar = Zeroizing::new(nonzero(rng));
        let (g, p) = (G1::generator(), G2::generator());
        let a = g * *scalar;
        write(&[a, g * b + a * n, g * n], out);
        write(&[p * b, TABLE.h * *scalar, TABLE.k * *scalar, p * n], out);
        Self { a, blind }
    }

    pub(super) fn correction(&self, position: usize, numerator: Fr) -> Result<G1> {
        Ok(TABLE.divisors[position] * numerator)
    }
}

impl Header {
    pub(super) fn read(input: &mut Reader<'_>) -> Result<Self> {
        let left = read_array(input)?;
        let [b, ah, ak, copy] = read_array(input)?;
        Self::checked(left, [b, TABLE.h, TABLE.k, ah, ak, copy])
    }
}
