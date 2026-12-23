//! An ordinary, single-input, first-period statement. Its pseudo-output
//! is exactly the sum of its outputs and the fee. Neither rounding nor
//! movement between expiry periods can occur in the experiment.
use super::*;
use crate::protocol::RETAIN;
use crate::protocol::validate_references;

// The only initial amounts are MINER_SHARE, and each spend has one
// input. By induction no descendant can exceed that public upper bound.
// A mixed ring still needs an independent bound on each new amount.
pub(super) fn intervals(ids: &References, count: usize, fee: u64) -> Result<[Option<Domain>; 2]> {
    let limit = MINER_SHARE
        .checked_sub(fee)
        .ok_or(Error("invoice fee exceeds reward"))?;
    if ids
        .iter()
        .all(|id| id.height == 1 && id.index < RING_SIZE as u32)
    {
        return Ok([(count == 2).then(|| Domain::new(limit)), None]);
    }
    if count == 1 && fee == 0 {
        return Ok([None, None]);
    }
    Ok([Some(Domain::new(limit)); 2])
}

fn gap(previous: OutputId, id: OutputId) -> Option<u8> {
    if previous.height != id.height {
        return None;
    }
    let delta = u8::try_from(id.index.checked_sub(previous.index)?).ok()?;
    (delta != 0).then_some(delta)
}

const START: OutputId = OutputId {
    height: 0,
    index: 0,
};

fn encode_ring(ids: &References, out: &mut Vec<u8>) {
    let mut previous = START;
    for &id in ids {
        if let Some(delta) = gap(previous, id) {
            delta.encode(out);
        } else {
            0u8.encode(out);
            (id.height as u32).encode(out);
            id.index.encode(out);
        }
        previous = id;
    }
}

fn decode_ring(input: &mut Reader<'_>) -> Result<References> {
    let mut ids = [START; RING_SIZE];
    let mut previous = START;
    for item in &mut ids {
        let delta = u8::decode(input)?;
        let id = if delta == 0 {
            let height = u64::from(u32::decode(input)?);
            let id = OutputId {
                height,
                index: u32::decode(input)?,
            };
            require(
                gap(previous, id).is_none(),
                "non-canonical invoice reference",
            )?;
            id
        } else {
            let index = previous
                .index
                .checked_add(u32::from(delta))
                .ok_or(Error("invoice reference overflow"))?;
            OutputId {
                height: previous.height,
                index,
            }
        };
        require(
            id > previous && (1..=RETAIN).contains(&id.height),
            "invalid invoice reference",
        )?;
        *item = id;
        previous = id;
    }
    Ok(ids)
}

#[derive(Clone)]
pub(super) struct Body {
    pub strand: Strand,
    pub ids: References,
    pub image: Point,
    pub fee: u64,
    pub outputs: Vec<Supplement>,
    pub range: RangeProof,
}

impl Body {
    pub fn total(&self) -> Amount {
        let mut amount = [G2::identity(), G2::generator() * Fr::from(self.fee)];
        for output in &self.outputs {
            let [a, b] = output.amount();
            amount[0] += a;
            amount[1] += b;
        }
        amount
    }

    pub fn statement<'a>(&self, ring: &'a Ring, message: Hash) -> Statement<'a> {
        let pseudo = self
            .outputs
            .iter()
            .fold(*H * crate::crypto::curve::scalar(self.fee), |sum, out| {
                sum + out.delivery.value
            });
        Statement {
            message,
            ring,
            pseudo,
            image: self.image,
        }
    }

    pub fn ring(&self, book: &Book) -> Result<Ring> {
        require(self.strand == book.strand, "wrong invoice strand")?;
        require(!book.spent(&self.image.compress()), "spent invoice image")?;
        validate_references(&self.ids, book.height)?;
        let mut ring = Vec::with_capacity(RING_SIZE);
        for id in self.ids {
            let source = &book.record_at(id)?.output;
            ring.push(Member {
                destination: source.destination,
                commitment: source.value,
            });
        }
        ring.try_into()
            .map_err(|_| Error("wrong invoice ring size"))
    }

    pub fn check_outputs(&self, book: &Book) -> Result<()> {
        require(
            (1..=2).contains(&self.outputs.len()),
            "expected one or two invoices",
        )?;
        let mut destinations = BTreeSet::new();
        for output in &self.outputs {
            let key = output.delivery.destination.compress();
            require(
                !book.destinations.contains(&key) && destinations.insert(key),
                "duplicate invoice destination",
            )?;
            require(
                output.tag[0] != G2::identity(),
                "empty rerandomized invoice",
            )?;
        }
        Ok(())
    }

    pub fn check_ranges(&self, book: &Book) -> Result<()> {
        let layout = intervals(&self.ids, self.outputs.len(), self.fee)?;
        let commitments = self
            .outputs
            .iter()
            .map(|o| o.delivery.value)
            .collect::<Vec<_>>();
        self.range.verify(&commitments)?;
        for (supplement, interval) in self.outputs.iter().zip(layout) {
            supplement.verify(&book.parameters.range, interval)?;
        }
        Ok(())
    }
}

impl Encode for Body {
    fn encode(&self, out: &mut Vec<u8>) {
        FORMAT.encode(out);
        self.strand.encode(out);
        encode_ring(&self.ids, out);
        self.image.encode(out);
        self.fee.encode(out);
        (self.outputs.len() as u8).encode(out);
        write(&self.outputs, out);
        self.range.encode(out);
    }
}

impl Decode for Body {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        require(input.array()? == FORMAT, "unknown invoice format")?;
        let strand = Strand::decode(input)?;
        let ids = decode_ring(input)?;
        let image = Point::decode(input)?;
        let fee = u64::decode(input)?;
        let count = u8::decode(input)? as usize;
        require((1..=2).contains(&count), "expected one or two invoices")?;
        let mut outputs = Vec::with_capacity(count);
        for interval in intervals(&ids, count, fee)?.into_iter().take(count) {
            let delivery = InvoiceOutput::decode(input)?;
            let tag = read_array(input)?;
            let bound = match interval {
                None => Bound::Direct(Box::new(read_array(input)?)),
                Some(domain) => Bound::Range(Box::new(PackedRange::read(input, domain)?)),
            };
            outputs.push(Supplement {
                delivery,
                tag,
                bound,
            });
        }
        let range = RangeProof::decode(input)?;
        Ok(Self {
            strand,
            ids,
            image,
            fee,
            outputs,
            range,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_encoding_is_canonical_and_bounded() {
        let ids = std::array::from_fn(|i| OutputId {
            height: 1,
            index: i as u32,
        });
        let mut bytes = Vec::new();
        encode_ring(&ids, &mut bytes);
        assert_eq!(bytes.len(), 24);
        assert_eq!(decode_ring(&mut Reader::new(&bytes)).unwrap(), ids);
        let mut redundant = bytes[..9].to_vec();
        0u8.encode(&mut redundant);
        1u32.encode(&mut redundant);
        1u32.encode(&mut redundant);
        redundant.extend_from_slice(&bytes[10..]);
        assert!(decode_ring(&mut Reader::new(&redundant)).is_err());
        bytes[5..9].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_ring(&mut Reader::new(&bytes)).is_err());
        assert!(decode_ring(&mut Reader::new(&[1; 16])).is_err());
    }
}
