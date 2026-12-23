//! The lab Envelope remains isolated. The node embeds compact credit
//! proofs and optionally relays the older detached funding checks.
use super::*;
use crate::output::invoice::InvoiceOutput;
use crate::protocol::MINER_SHARE;
use algebra::{Bases, check, fixed, nonzero, read_array, scalar, write};
use bls12_381::{G1Projective as G1, G2Projective as G2, Scalar as Fr};
use body::Body;
use evidence::Response;
use factors::Domain;
use invoice::{Amount, Tag, masks};
use range::PackedRange;
use selector::Selection;
use setup::RangeSetup;

mod algebra;
mod body;
mod book;
mod evidence;
mod factors;
pub mod funding;
mod invoice;
mod linear;
mod range;
mod selector;
mod setup;

pub use book::Book;
pub use evidence::Certificate;
pub use invoice::{Invoice, Receiver};
pub use setup::Parameters;

const FORMAT: [u8; 4] = *b"XFS\x01";

#[derive(Clone)]
enum Bound {
    // Conservation already bounds a transfer or the change from an
    // input whose amount is public for every possible source.
    Direct(Box<Amount>),
    Range(Box<PackedRange>),
}

#[derive(Clone)]
struct Supplement {
    delivery: InvoiceOutput,
    tag: Tag,
    bound: Bound,
}

impl Supplement {
    fn amount(&self) -> Amount {
        match &self.bound {
            Bound::Direct(value) => **value,
            Bound::Range(proof) => proof.amount(),
        }
    }

    fn verify(&self, setup: &RangeSetup, interval: Option<Domain>) -> Result<()> {
        match (&self.bound, interval) {
            (Bound::Direct(_), None) => Ok(()),
            (Bound::Range(proof), Some(domain)) => proof.verify(setup, domain),
            _ => Err(Error("wrong invoice range mode")),
        }
    }
}

impl Encode for Supplement {
    fn encode(&self, out: &mut Vec<u8>) {
        self.delivery.encode(out);
        write(&self.tag, out);
        match &self.bound {
            Bound::Direct(value) => write(&**value, out),
            Bound::Range(proof) => proof.encode(out),
        }
    }
}

/// An experimental payment. The normal node rejects this distinct format.
/// Both the signature and the funding proof refer to the same ring and image.
#[derive(Clone)]
pub struct Envelope {
    body: Body,
    response: Response,
    selection: Selection<6, 3>,
    signature: Signature,
}

impl Encode for Envelope {
    fn encode(&self, out: &mut Vec<u8>) {
        self.body.encode(out);
        self.response.encode(out);
        self.selection.encode(out);
        self.signature.encode(out);
    }
}

impl Decode for Envelope {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            body: Body::decode(input)?,
            response: Response::decode(input)?,
            selection: Selection::decode(input)?,
            signature: Signature::decode(input)?,
        })
    }
}

fn signed_message(statement: &[u8], response: Response, selection: &Selection<6, 3>) -> Hash {
    hash(
        b"fail-stop/clsag/v1",
        &[statement, &response.bytes(), &selection.bytes()],
    )
}

impl Envelope {
    pub fn verify(&self, book: &Book) -> Result<()> {
        book.running()?;
        let body = &self.body;
        body.check_outputs(book)?;
        let ring = body.ring(book)?;
        let intent = body.bytes();
        let message = signed_message(&intent, self.response, &self.selection);
        body.statement(&ring, message).verify(&self.signature)?;
        let c = evidence::challenge(&intent);
        let (matrix, rows) = invoice::equations(book, body, c, self.response)?;
        self.selection
            .verify(&book.parameters.selection, &matrix, &rows)?;
        body.check_ranges(book)
    }
}

struct Prepared {
    body: Body,
    difference: Zeroizing<Scalar>,
    witness: Zeroizing<[Fr; 3]>,
}

fn prepare(
    book: &Book,
    id: OutputId,
    opening: &Opening,
    blind: Fr,
    targets: &[(Invoice, u64)],
    fee: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Prepared> {
    require(
        (1..=2).contains(&targets.len()),
        "expected one or two invoices",
    )?;
    let paid = u128::from(opening.amount);
    let received = targets
        .iter()
        .map(|(_, amount)| u128::from(*amount))
        .sum::<u128>();
    require(
        paid == received + u128::from(fee),
        "unbalanced invoice payment",
    )?;
    let ids = select::rings(&book.index(), &[id], book.height, rng)?[0];
    let mut targets = targets.to_vec();
    targets.shuffle(rng);
    let mut outputs = Vec::new();
    let mut openings = Zeroizing::new(Vec::new());
    let mut difference = Zeroizing::new(opening.mask);
    let [_, x, y] = *masks(opening.mask);
    let mut witness = Zeroizing::new([blind, -x, -y]);
    let setup = &book.parameters.range;
    let layout = body::intervals(&ids, targets.len(), fee)?;
    for ((invoice, amount), interval) in targets.iter().zip(layout) {
        let (delivery, mask) = invoice.output(book.strand, *amount, false, rng)?;
        openings.push((*amount, mask));
        *difference -= mask;
        let [tweak, a, b] = *masks(mask);
        witness[1] += a;
        witness[2] += b;
        let tag = invoice.rerandomize(tweak);
        let bound = match interval {
            None => Bound::Direct(Box::new(setup.amount(*amount, &[a, b]))),
            Some(domain) => Bound::Range(Box::new(PackedRange::prove(
                setup,
                domain,
                *amount,
                [a, b],
                rng,
            ))),
        };
        outputs.push(Supplement {
            delivery,
            tag,
            bound,
        });
    }
    let body = Body {
        strand: book.strand,
        fee,
        ids,
        image: key_image(opening.secret),
        outputs,
        range: RangeProof::prove(&openings, rng)?,
    };
    body.check_outputs(book)?;
    Ok(Prepared {
        body,
        difference,
        witness,
    })
}

impl Receiver {
    /// Return the signed payment once. Store its bytes for exact rebroadcast.
    /// Calling this again fails even if the first payment was never mined.
    pub fn pay(
        &mut self,
        book: &Book,
        id: OutputId,
        targets: &[(Invoice, u64)],
        fee: u64,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Envelope> {
        book.running()?;
        require(self.signed.is_none(), "invoice response already used")?;
        require(!book.spent(&self.image().compress()), "spent invoice image")?;
        let opening = self.open(book, id)?;
        let blind = self.blind(opening.mask);
        let Prepared {
            body,
            difference,
            witness,
        } = prepare(book, id, &opening, blind, targets, fee, rng)?;
        let ring = body.ring(book)?;
        let statement = body.bytes();
        let response = self.respond(&statement);
        let c = evidence::challenge(&statement);
        let (matrix, rows) = invoice::equations(book, &body, c, response)?;
        let slot = body
            .ids
            .binary_search(&id)
            .map_err(|_| Error("missing invoice"))?;
        let selection = Selection::prove(
            &book.parameters.selection,
            &matrix,
            &rows,
            slot,
            &witness,
            rng,
        )?;
        let message = signed_message(&statement, response, &selection);
        let signature =
            body.statement(&ring, message)
                .sign(slot, opening.secret, *difference, rng)?;
        self.signed = Some(statement);
        Ok(Envelope {
            body,
            response,
            selection,
            signature,
        })
    }
}

#[cfg(test)]
mod tests;
