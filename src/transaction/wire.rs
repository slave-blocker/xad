//! Canonical statements. Plain payment sizes follow directly from the
//! fields, including fixed-width references and all mandatory evidence.
use super::*;
use crate::amount::{CAPACITY, RESERVE};
use crate::protocol::{MAX_HEIGHT, RETAIN};

const FEE_BYTES: usize = 5;
const _: () = assert!(CAPACITY < 1 << (8 * FEE_BYTES));
const _: () = assert!(RESERVE <= u32::MAX as u64);
const _: () = assert!(MAX_HEIGHT <= 16 * RETAIN && MAX_HEIGHT.is_multiple_of(RETAIN));

impl Core {
    fn check_plain_size(&self, projection: &Projection, used: usize) -> Result<()> {
        if !matches!(projection, Projection::Current)
            || self.inputs.iter().any(|i| i.action.lock().is_some())
            || self
                .outputs
                .iter()
                .any(|o| o.invoice.is_some() || o.terms().is_some())
        {
            return Ok(());
        }
        let statement = match (self.inputs.len(), self.outputs.len()) {
            (1, 1) => by_version(10_234, 9_424),
            (1, 2) => by_version(15_049, 13_668),
            (2, 1) => by_version(13_307, 12_497),
            (2, 2) => by_version(18_123, 16_740),
            _ => return Err(Error("invalid plain payment dimensions")),
        };
        require(used == statement, "wrong plain payment size")
    }

    // Work, signing and transmission use the same canonical statement.
    pub(super) fn write_statement(&self, out: &mut Vec<u8>, projection: &Projection, stamp: Stamp) {
        self.write_with_stamp(out, stamp);
        projection.encode(out);
    }
}

// A pruned record can outlive its ring and needs the complete lock ID.
impl Encode for Action {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Ordinary => 0u8.encode(out),
            Self::Claim(id, preimage) => {
                1u8.encode(out);
                id.encode(out);
                preimage.encode(out);
            }
            Self::Refund(id) => {
                2u8.encode(out);
                id.encode(out);
            }
        }
    }
}

impl Decode for Action {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        match u8::decode(input)? {
            0 => Ok(Self::Ordinary),
            1 => Ok(Self::Claim(OutputId::decode(input)?, input.array()?)),
            2 => Ok(Self::Refund(OutputId::decode(input)?)),
            _ => Err(Error("invalid spend action")),
        }
    }
}

impl Input {
    fn write(&self, out: &mut Vec<u8>, implicit_pseudo: bool) {
        // A claim or refund already names a public member of this ring.
        // Use the low nibble for its position instead of repeating the ID.
        if let Some(lock) = self.action.lock() {
            let slot = self.ids.iter().position(|id| *id == lock);
            let tag = if matches!(self.action, Action::Claim(..)) {
                0x10
            } else {
                0x20
            };
            out.push(slot.map_or(u8::MAX, |i| tag | i as u8));
            if let Action::Claim(_, preimage) = self.action {
                preimage.encode(out);
            }
        } else {
            out.push(0);
        }
        if let Some(serial) = self.serial {
            serial.encode(out);
        }
        self.image.encode(out);
        if !implicit_pseudo {
            self.pseudo.encode(out);
        }
        if let Some(conversion) = self.conversion {
            conversion.encode(out);
        }
    }

    fn read(
        input: &mut Reader<'_>,
        ids: References,
        scale: DecimalScale,
        implicit_pseudo: bool,
    ) -> Result<Self> {
        const _: () = assert!(RING_SIZE == 16);
        let tag = u8::decode(input)?;
        let id = ids[usize::from(tag & 15)];
        let action = match tag {
            0 => Action::Ordinary,
            0x10..=0x1f => Action::Claim(id, input.array()?),
            0x20..=0x2f => Action::Refund(id),
            _ => return Err(Error("invalid spend action")),
        };
        let serial = action
            .lock()
            .is_none()
            .then(|| Serial::decode(input))
            .transpose()?;
        Ok(Self {
            ids,
            action,
            serial,
            image: Point::decode(input)?,
            pseudo: if implicit_pseudo {
                Point::IDENTITY
            } else {
                Point::decode(input)?
            },
            conversion: if Conversion::required(ids[0], scale)? {
                Some(Conversion::decode(input)?)
            } else {
                None
            },
        })
    }
}

impl PaymentProof {
    fn write(&self, out: &mut Vec<u8>) {
        self.nonce.encode(out);
        self.range.encode(out);
        let wire = self.funding.as_bytes();
        u16::try_from(wire.len())
            .expect("bounded embedded proof")
            .encode(out);
        out.extend_from_slice(wire);
    }

    fn read(input: &mut Reader<'_>, outputs: usize) -> Result<Self> {
        let nonce = input.array()?;
        let range = RangeProof::decode(input)?;
        let len = usize::from(u16::decode(input)?);
        require(
            (outputs * references::MIN_CREDIT_BYTES..=MAX_EMBEDDED_PROOF).contains(&len),
            "invalid embedded proof length",
        )?;
        let funding = FundingProof::from_bytes(input.take(len)?)?;
        Ok(Self {
            range,
            nonce,
            funding,
        })
    }
}

impl Encode for Transaction {
    fn encode(&self, out: &mut Vec<u8>) {
        self.encode_statement(out);
        for auth in &self.auth {
            auth.clsag.write_payment(out);
            if let Some(proof) = &auth.possession {
                proof.encode(out);
            }
            if let Some(proof) = &auth.link {
                proof.encode(out);
            }
        }
    }
}

impl Decode for Transaction {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let start = input.remaining();
        let version = u8::decode(input)?;
        require(version == VERSION, "unknown transaction version")?;
        let strand = Strand::decode(input)?;
        let mut fee_bytes = [0; 8];
        fee_bytes[..FEE_BYTES].copy_from_slice(input.take(FEE_BYTES)?);
        let fee = u64::from_le_bytes(fee_bytes);
        let periods = u8::decode(input)?;
        let boundary = u64::from(periods & 15) * RETAIN;
        let source = u64::from(periods >> 4) * RETAIN;
        require(
            boundary < MAX_HEIGHT && source < MAX_HEIGHT,
            "invalid payment period",
        )?;
        let epoch = DecimalScale::at_height(boundary + 1);
        let shortfall = u64::from(u32::decode(input)?);
        require(
            shortfall <= RESERVE && (shortfall == 0 || epoch.epoch() != 0),
            "invalid cutoff reduction",
        )?;
        let scale = epoch.with_shortfall(shortfall);
        let stamp = Stamp::from_bits(u32::decode(input)?)?;
        let anchor = input.array()?;
        let count = usize::from(u8::decode(input)?);
        let batch = count == BATCH_SIZE;
        // The exact payment type and individual bids follow the proofs.
        check_fee_bounds(fee, if batch { MIN_BATCH_FEE } else { PAYMENT_FEE })?;
        require(!batch || stamp.bits() == 0, "unexpected aggregate work")?;
        require(
            batch || (1..=MAX_INPUTS).contains(&count),
            "invalid input count",
        )?;
        let directory = batch
            .then(|| references::decode_batch(input, source))
            .transpose()?;
        let mut inputs = Vec::with_capacity(count);
        for i in 0..count {
            let ids = match &directory {
                Some(rings) => rings[i],
                None => references::decode(input, source)?,
            };
            inputs.push(Input::read(input, ids, scale, batch || i + 1 == count)?);
        }
        let count = usize::from(u8::decode(input)?);
        require(
            if batch {
                count == BATCH_SIZE
            } else {
                (1..=PAYMENT_LIMIT).contains(&count)
            },
            "invalid output count",
        )?;
        let outputs = (0..count)
            .map(|_| Output::read_payment(input, scale))
            .collect::<Result<Vec<_>>>()?;
        Output::check_split_markers(&outputs)?;
        let n = if batch { BATCH_SIZE } else { 1 };
        let proofs = (0..n)
            .map(|_| PaymentProof::read(input, count / n))
            .collect::<Result<_>>()?;
        let projection = Projection::decode(input)?;
        projection.check_counts(inputs.len(), outputs.len())?;
        projection.check_fee(fee)?;

        // Each ferry member is a separate 1 -> 1 payment. Its own signed
        // bid and output determine its pseudo-output, in passenger order.
        if let Projection::Batch(seal) = &projection {
            for ((item, output), bid) in inputs.iter_mut().zip(&outputs).zip(seal.fees) {
                item.pseudo = output.commitment() + *H * scalar(bid);
                require(!item.pseudo.is_identity(), "empty reconstructed pseudo")?;
            }
        } else {
            let (last, prefix) = inputs.split_last_mut().ok_or(Error("missing input"))?;
            last.pseudo = outputs
                .iter()
                .fold(*H * scalar(fee), |p, o| p + o.commitment())
                - prefix.iter().fold(Point::IDENTITY, |p, i| p + i.pseudo);
            require(!last.pseudo.is_identity(), "empty reconstructed pseudo")?;
        }
        let core = Core {
            strand,
            scale,
            fee,
            inputs,
            outputs,
            boundary,
            stamp,
            anchor,
            proofs,
        };
        core.check_plain_size(&projection, start - input.remaining())?;
        let mut auth = Vec::with_capacity(core.inputs.len());
        for item in &core.inputs {
            let clsag = Signature::read_payment(input)?;
            let link = item
                .action
                .lock()
                .map(|_| Proof::decode(input))
                .transpose()?;
            let possession = item.serial.map(|_| Possession::decode(input)).transpose()?;
            auth.push(Authorization {
                clsag,
                link,
                possession,
            });
        }
        let tx = Self {
            core,
            projection,
            auth,
        };
        tx.check_period()?;
        Ok(tx)
    }
}

impl Encode for Core {
    fn encode(&self, out: &mut Vec<u8>) {
        self.write_with_stamp(out, self.stamp);
    }
}

impl Core {
    pub(super) fn write_with_stamp(&self, out: &mut Vec<u8>, stamp: Stamp) {
        VERSION.encode(out);
        self.strand.encode(out);
        // CAPACITY itself is invalid, so even an out-of-range fee cannot
        // wrap into a valid bid when narrowed to five bytes.
        out.extend_from_slice(&self.fee.min(CAPACITY).to_le_bytes()[..FEE_BYTES]);
        let source = previous_period(self.inputs[0].ids[0].height);
        let periods = (self.boundary / RETAIN) | ((source / RETAIN) << 4);
        (periods as u8).encode(out);
        (self.scale.shortfall() as u32).encode(out);
        stamp.bits().encode(out);
        self.anchor.encode(out);
        (self.inputs.len() as u8).encode(out);
        let batch = self.inputs.len() == BATCH_SIZE;
        if batch {
            references::encode_batch(&self.inputs, source, out);
        }
        for (i, input) in self.inputs.iter().enumerate() {
            if !batch {
                references::encode(&input.ids, source, out);
            }
            input.write(out, batch || i + 1 == self.inputs.len());
        }
        (self.outputs.len() as u8).encode(out);
        for output in &self.outputs {
            output.write_payment(out);
        }
        for proof in &self.proofs {
            proof.write(out);
        }
    }
}
