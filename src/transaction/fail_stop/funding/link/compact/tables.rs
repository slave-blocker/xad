//! Experimental v15 selector parameters. All stored entries are public
//! group elements. Check each equation separately, including on import.
use super::*;

const POSITIONS: usize = 2 * RING_SIZE;
const BASES: usize = 1 + 256;
pub(super) const BYTES: usize = 2 * 96 + POSITIONS * 48 + BASES * (48 + 2 * 96);

#[derive(Clone, Copy)]
struct Basis {
    a: G1,
    ah: G2,
    ak: G2,
}

struct Table {
    h: G2,
    k: G2,
    divisors: [G1; POSITIONS],
    bases: Vec<Basis>,
}

#[cfg(test)]
fn generate(rng: &mut impl CryptoRngCore) -> Result<Vec<u8>> {
    let seed = Zeroizing::new([nonzero(rng), nonzero(rng)]);
    let mut bytes = Vec::with_capacity(BYTES);
    let [h, k] = seed.map(|s| G2::generator() * s);
    write(&[h, k], &mut bytes);
    for z in 1..=POSITIONS {
        let inverse = Zeroizing::new(invert(seed[0] + fr(z) * seed[1])?);
        (G1::generator() * *inverse).encode(&mut bytes);
    }
    for _ in 0..BASES {
        let a = Zeroizing::new(nonzero(rng));
        (G1::generator() * *a).encode(&mut bytes);
        (h * *a).encode(&mut bytes);
        (k * *a).encode(&mut bytes);
    }
    Ok(bytes)
}

impl Table {
    fn read(bytes: &[u8]) -> Result<Self> {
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
        let mut seen = BTreeSet::new();
        let mut bases = Vec::with_capacity(BASES);
        for _ in 0..BASES {
            let a = G1::decode(&mut input)?;
            let [ah, ak] = read_array::<G2, 2>(&mut input)?;
            require(
                a != G1::identity() && seen.insert(a.bytes()),
                "invalid selector basis",
            )?;
            check(&[(a, h), (-G1::generator(), ah)])?;
            check(&[(a, k), (-G1::generator(), ak)])?;
            bases.push(Basis { a, ah, ak });
        }
        require(input.remaining() == 0, "trailing selector data")?;
        Ok(Self {
            h,
            k,
            divisors,
            bases,
        })
    }

    // Only the two fresh public points determine this sum. No private
    // input or amount chooses a table entry. The sum needs no wire tag.
    // Header::checked independently checks the resulting two products.
    fn basis(&self, b: G2, copy: G2) -> Basis {
        let bits = hash(b"funding/selector/v15", &[&b.bytes(), &copy.bytes()]);
        let mut sum = self.bases[0];
        for (i, entry) in self.bases[1..].iter().enumerate() {
            if bits[i / 8] >> (i % 8) & 1 != 0 {
                sum.a += entry.a;
                sum.ah += entry.ah;
                sum.ak += entry.ak;
            }
        }
        sum
    }
}

const RAW: &[u8; BYTES] = parameters::SELECTOR;
static TABLE: LazyLock<Table> =
    LazyLock::new(|| Table::read(RAW).expect("checked v15 selector parameters"));

impl Sender {
    pub(super) fn write(out: &mut Vec<u8>, rng: &mut impl CryptoRngCore) -> Self {
        let blind = Zeroizing::new([nonzero(rng), nonzero(rng)]);
        let [b, n] = *blind;
        let points = [G2::generator() * b, G2::generator() * n];
        let a = TABLE.basis(points[0], points[1]).a;
        let g = G1::generator();
        write(&[g * b + a * n, g * n], out);
        write(&points, out);
        Self { a, blind }
    }

    pub(super) fn correction(&self, position: usize, numerator: Fr) -> Result<G1> {
        Ok(TABLE.divisors[position] * numerator)
    }
}

impl Header {
    pub(super) fn read(input: &mut Reader<'_>) -> Result<Self> {
        let [m, n] = read_array(input)?;
        let [b, copy] = read_array(input)?;
        let Basis { a, ah, ak } = TABLE.basis(b, copy);
        Self::checked([a, m, n], [b, TABLE.h, TABLE.k, ah, ak, copy])
    }
}

#[test]
#[ignore = "generate local candidate public parameters for review"]
fn generate_radix_parameters_selector() -> Result<()> {
    use std::io::Write;
    let data = generate(&mut rand_core::OsRng)?;
    Table::read(&data)?;
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/selector-candidate.bin");
    std::fs::File::create_new(file)
        .and_then(|mut file| file.write_all(&data))
        .map_err(|_| Error("cannot create new selector candidate"))
}

#[test]
fn public_table_checks_every_divisor_and_basis_products() -> Result<()> {
    assert_eq!(RAW.len(), 63_408);
    assert!(Table::read(&RAW[..BYTES - 1]).is_err());
    let mut extended = RAW.to_vec();
    extended.push(0);
    assert!(Table::read(&extended).is_err());
    for i in 0..2 {
        let mut altered = RAW.to_vec();
        let part = &mut altered[i * 96..(i + 1) * 96];
        let point = G2::from_bytes(part)?;
        part.copy_from_slice(&(point + G2::generator()).bytes());
        assert!(Table::read(&altered).is_err());
        altered[i * 96..(i + 1) * 96].copy_from_slice(&G2::identity().bytes());
        assert!(Table::read(&altered).is_err());
    }
    for i in 0..POSITIONS {
        let mut altered = RAW.to_vec();
        let offset = 2 * 96 + i * 48;
        let point = G1::from_bytes(&RAW[offset..offset + 48])?;
        altered[offset..offset + 48].copy_from_slice(&(point + G1::generator()).bytes());
        assert!(Table::read(&altered).is_err());
    }
    let start = 2 * 96 + POSITIONS * 48;
    let mut duplicate = RAW.to_vec();
    duplicate.copy_within(start..start + 240, start + 240);
    assert!(Table::read(&duplicate).is_err());
    for offset in [start + 48, BYTES - 96] {
        let mut altered = RAW.to_vec();
        let point = G2::from_bytes(&RAW[offset..offset + 96])?;
        altered[offset..offset + 96].copy_from_slice(&(point + G2::generator()).bytes());
        assert!(Table::read(&altered).is_err());
    }
    Ok(())
}

#[test]
fn every_position_retains_its_independent_projection() -> Result<()> {
    let mut rng = rand_core::OsRng;
    for ring in 0..2 {
        for slot in 0..RING_SIZE {
            let mut proof = Vec::new();
            let sender = Sender::write(&mut proof, &mut rng);
            let masks = total::write_local(&sender, ring, slot, &mut proof, &mut rng)?;
            let mut b = Reader::new(&proof);
            let header = Header::read(&mut b)?;
            assert!(header.left[0] == sender.a);
            let w = total::read_local(header, ring, &mut b)?;
            assert_eq!(b.remaining(), 0);
            for (i, &mask) in masks.iter().enumerate() {
                assert!(w.masks[i] == G2::generator() * mask);
                let expected = G2::generator() * fr(usize::from(i == slot));
                assert!(w.values[i] - w.masks[i] * sender.blind[0] == expected);
            }
        }
    }
    Ok(())
}
