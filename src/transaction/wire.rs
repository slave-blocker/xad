//! Canonical v11 statements, embedded conservation evidence and authorizations.
//! Amount balance uniquely determines the last pseudo-output. Reconstruct
//! it before checking any signature, including for a completed batch.
use super::*;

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
    fn write(&self, out: &mut Vec<u8>, last: bool) {
        references::encode(&self.ids, out);
        self.action.encode(out);
        if let Some(serial) = self.serial {
            serial.encode(out);
        }
        self.image.encode(out);
        if !last {
            self.pseudo.encode(out);
        }
        if let Some(conversion) = self.conversion {
            conversion.encode(out);
        }
    }

    fn read(input: &mut Reader<'_>, scale: DecimalScale, last: bool) -> Result<Self> {
        let ids = references::decode(input)?;
        let action = Action::decode(input)?;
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
            pseudo: if last {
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

    fn read(input: &mut Reader<'_>) -> Result<Self> {
        let nonce = input.array()?;
        let range = RangeProof::decode(input)?;
        let len = usize::from(u16::decode(input)?);
        require(
            (1..=MAX_EMBEDDED_PROOF).contains(&len),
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
            auth.clsag.encode(out);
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
        let version = u8::decode(input)?;
        require(version == VERSION, "unknown transaction version")?;
        let strand = Strand::decode(input)?;
        let fee = u64::decode(input)?;
        let scale = DecimalScale::decode(input)?;
        let period = u64::decode(input)?;
        let stamp = Stamp::from_bits((period >> 32) as u32)?;
        let boundary = period & u64::from(u32::MAX);
        require(
            boundary < crate::protocol::MAX_HEIGHT
                && boundary.is_multiple_of(crate::protocol::RETAIN),
            "invalid payment period",
        )?;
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
        let mut inputs = (0..count)
            .map(|i| Input::read(input, scale, i + 1 == count))
            .collect::<Result<Vec<_>>>()?;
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
        // Conservation determines the final pseudo-output exactly.
        let (last, prefix) = inputs.split_last_mut().ok_or(Error("missing input"))?;
        last.pseudo = outputs
            .iter()
            .fold(*H * scalar(fee), |p, o| p + o.commitment())
            - prefix.iter().fold(Point::IDENTITY, |p, i| p + i.pseudo);
        require(!last.pseudo.is_identity(), "empty reconstructed pseudo")?;
        let n = usize::from(u8::decode(input)?);
        require(
            n == if batch { BATCH_SIZE } else { 1 },
            "invalid range proof count",
        )?;
        let proofs = (0..n)
            .map(|_| PaymentProof::read(input))
            .collect::<Result<_>>()?;
        let projection = Projection::decode(input)?;
        projection.check_counts(inputs.len(), outputs.len())?;
        projection.check_fee(fee)?;
        let mut auth = Vec::with_capacity(inputs.len());
        for item in &inputs {
            let clsag = Signature::decode(input)?;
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
            core: Core {
                strand,
                scale,
                fee,
                inputs,
                outputs,
                boundary,
                stamp,
                anchor,
                proofs,
            },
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

const _: () = assert!(crate::protocol::MAX_HEIGHT <= u32::MAX as u64);

impl Core {
    pub(super) fn write_with_stamp(&self, out: &mut Vec<u8>, stamp: Stamp) {
        VERSION.encode(out);
        self.strand.encode(out);
        self.fee.encode(out);
        self.scale.encode(out);
        (self.boundary | (u64::from(stamp.bits()) << 32)).encode(out);
        self.anchor.encode(out);
        (self.inputs.len() as u8).encode(out);
        for (i, input) in self.inputs.iter().enumerate() {
            input.write(out, i + 1 == self.inputs.len());
        }
        (self.outputs.len() as u8).encode(out);
        for output in &self.outputs {
            output.write_payment(out);
        }
        (self.proofs.len() as u8).encode(out);
        for proof in &self.proofs {
            proof.write(out);
        }
    }
}
