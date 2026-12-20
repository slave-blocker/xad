//! A one-use receiving invoice. The receiver chooses the destination and
//! masks the complete 52-byte image plus two response points. The sender
//! can rerandomize the five points without learning the image or openings.
use super::*;
use crate::crypto::{curve::pack, stream};
use crate::output::{Account, Address};
use evidence::{Response, Secrets};
use sha3::digest::XofReader;
use std::sync::LazyLock;

pub(super) type Tag = [G2; 5];
pub(super) type Amount = [G2; 2];
pub(super) type Rows = [[G2; 6]; RING_SIZE];
pub(super) type Equation = linear::Matrix<6, 3>;

static BASES: LazyLock<Tag> = LazyLock::new(|| {
    [
        G2::generator(),
        fixed(b"image/low"),
        fixed(b"image/high"),
        fixed(b"response/intercept"),
        fixed(b"response/slope"),
    ]
});

fn limbs(image: Point) -> [G2; 2] {
    let bytes = image.compress();
    // Two 208-bit integers fit injectively in the scalar field.
    std::array::from_fn(|i| {
        let mut limb = [0; 32];
        limb[..26].copy_from_slice(&bytes[i * 26..(i + 1) * 26]);
        G2::generator() * Fr::from_bytes(&limb).expect("208-bit integer")
    })
}

pub(super) fn masks(mask: Scalar) -> Zeroizing<[Fr; 3]> {
    // Bootstrap reward masks are public zeros. Invoice secrets still hide
    // the associated key image and response points.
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

#[derive(Clone)]
pub struct Invoice {
    address: Address,
    tag: Tag,
}

impl Encode for Invoice {
    fn encode(&self, out: &mut Vec<u8>) {
        self.address.encode(out);
        write(&self.tag, out);
    }
}

impl Decode for Invoice {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let address = Address::decode(input)?;
        let tag: Tag = read_array(input)?;
        require(tag[0] != G2::identity(), "empty invoice mask")?;
        Ok(Self { address, tag })
    }
}

impl Invoice {
    pub(super) fn output(
        &self,
        strand: Strand,
        amount: u64,
        reward: bool,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(InvoiceOutput, Scalar)> {
        InvoiceOutput::create(self.address, strand, amount, reward, rng)
    }

    pub(super) fn rerandomize(&self, tweak: Fr) -> Tag {
        std::array::from_fn(|i| self.tag[i] + BASES[i] * tweak)
    }
}

/// Keep this non-cloneable key local. A one-use response is consumed on
/// signing, including transactions that never make it into a block.
pub struct Receiver {
    account: Account,
    blind: Zeroizing<Fr>,
    secrets: Secrets,
    pub(super) signed: Option<Vec<u8>>,
}

impl Receiver {
    pub fn new(rng: &mut impl CryptoRngCore) -> Self {
        Self {
            account: Account::generate(rng),
            blind: Zeroizing::new(nonzero(rng)),
            secrets: Secrets::generate(rng),
            signed: None,
        }
    }

    pub fn invoice(&self) -> Invoice {
        let [lo, hi] = limbs(self.image());
        let [a, b] = self.secrets.public();
        let data = [G2::identity(), lo, hi, a, b];
        let tag = std::array::from_fn(|i| data[i] + BASES[i] * *self.blind);
        Invoice {
            address: self.account.address(),
            tag,
        }
    }

    pub(super) fn image(&self) -> Point {
        key_image(self.account.spend)
    }

    pub(super) fn open(&self, book: &Book, id: OutputId) -> Result<Opening> {
        let record = book.record_at(id)?;
        let opening = record
            .output
            .open(&self.account, book.strand, id.height == 1)?;
        let [tag, x, y] = *masks(opening.mask);
        require(
            self.invoice().rerandomize(tag) == record.tag,
            "wrong invoice tag",
        )?;
        let expected = book.parameters.range.amount(opening.amount, &[x, y]);
        require(expected == record.amount, "wrong invoice amount")?;
        Ok(opening)
    }

    /// Check both the ordinary commitment and the experimental amount.
    /// This reports a receipt even if its key image has since been used.
    pub fn received(&self, book: &Book, id: OutputId) -> Result<u64> {
        Ok(self.open(book, id)?.amount)
    }

    pub(super) fn blind(&self, mask: Scalar) -> Fr {
        *self.blind + masks(mask)[0]
    }

    pub(super) fn respond(&self, intent: &[u8]) -> Response {
        self.secrets.respond(evidence::challenge(intent))
    }

    /// Examine a payment with the matching image. Only return independently
    /// verifiable evidence. A copied key or a matching response proves nothing.
    pub fn inspect(&self, payment: &Envelope) -> Option<Certificate> {
        if payment.body.image != self.image() {
            return None;
        }
        let intent = payment.body.bytes();
        self.secrets
            .compare(&intent, payment.response)
            .or_else(|| Certificate::collision(self.signed.as_deref()?, &intent))
    }
}

// One common matrix for all 16 branches. Its first column handles image
// and fail-stop data. The other columns rerandomize the selected amount.
pub(super) fn equations(
    book: &Book,
    input: &Body,
    challenge: Fr,
    response: Response,
) -> Result<(Equation, Rows)> {
    let total = input.total();
    let [lo, hi] = limbs(input.image);
    let response = response.point();
    let mut matrix = [[G2::identity(); 3]; 6];
    for i in 0..3 {
        matrix[i][0] = BASES[i];
    }
    matrix[3][0] = BASES[3] + BASES[4] * challenge;
    let value = book.parameters.range.value_matrix();
    for i in 0..2 {
        matrix[4 + i][1..].copy_from_slice(&value[i]);
    }
    let mut rows = [[G2::identity(); 6]; RING_SIZE];
    for (row, id) in rows.iter_mut().zip(input.ids) {
        let source = book.record_at(id)?;
        let t = source.tag;
        *row = [
            t[0],
            t[1] - lo,
            t[2] - hi,
            t[3] + t[4] * challenge - response,
            total[0] - source.amount[0],
            total[1] - source.amount[1],
        ];
    }
    Ok((matrix, rows))
}
