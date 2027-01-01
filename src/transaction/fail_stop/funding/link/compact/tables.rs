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

#[cfg(all(test, xad_local_tests))]
include!("../../../../../../tests/unit/transaction/fail_stop/funding/link/compact/tables.rs");
