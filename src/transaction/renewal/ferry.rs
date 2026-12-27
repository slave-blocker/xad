//! Off-chain requests for a temporary renewal directory. A seat names a
//! public output. Only a signed renewal can authorize spending that output.
use super::*;
use crate::protocol::linear_height;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FerrySeat {
    strand: Strand,
    output: OutputId,
    group: Hash,
    receipt: Hash,
}

impl FerrySeat {
    pub fn for_output(chain: &Ledger, id: OutputId) -> Result<Self> {
        Self::new(chain, id)
    }

    pub(super) fn new(view: &impl View, id: OutputId) -> Result<Self> {
        let at = view.next_height();
        let boundary = previous_period(at);
        let start = previous_period(id.height);
        require(
            id.eligible_with(at, view.spend_ages())
                && linear_height(start + 1, at) + RETAIN - 1 == boundary,
            "ferry needs a mature output from the previous period",
        )?;
        let record = view.record(id).ok_or(Error("missing ferry output"))?;
        record.public(Role::Ordinary)?;
        let credit = record.credit.ok_or(Error("missing renewal credit"))?;
        let category = match Source::new(id, credit.first_split()) {
            Source::Reward => 0,
            Source::First => 1,
            Source::Other => 2,
        };
        // A new tip in the same period leaves a reservation intact. A cut,
        // a different sealed parent or a different receipt invalidates it.
        let group = hash(
            b"ferry/group/v1",
            &[
                &view.strand().bytes(),
                &boundary.to_le_bytes(),
                &view.period_anchor(),
                &view.next_scale().bytes(),
                &[category],
            ],
        );
        Ok(Self {
            strand: view.strand(),
            output: id,
            group,
            receipt: hash(b"ferry/receipt/v1", &[&group, &id.bytes(), &record.bytes()]),
        })
    }

    pub fn output(&self) -> OutputId {
        self.output
    }

    pub fn strand(&self) -> Strand {
        self.strand
    }

    pub fn group(&self) -> Hash {
        self.group
    }

    pub fn check(&self, chain: &Ledger) -> Result<()> {
        self.check_with(chain)
    }

    fn check_with(&self, view: &impl View) -> Result<()> {
        require(
            *self == Self::new(view, self.output)?,
            "ferry seat differs from local history",
        )
    }
}

impl Encode for FerrySeat {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        self.output.encode(out);
        self.group.encode(out);
        self.receipt.encode(out);
    }
}

impl Decode for FerrySeat {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            strand: Strand::decode(input)?,
            output: OutputId::decode(input)?,
            group: input.array()?,
            receipt: input.array()?,
        })
    }
}

/// Canonical source list for all wallets. The collector separately orders
/// the signed payments, whose order need not match this public list.
#[derive(Clone)]
pub struct FerryRoster {
    seats: Vec<FerrySeat>,
    directory: Hash,
}

impl FerryRoster {
    pub fn assemble(chain: &Ledger, seats: Vec<FerrySeat>) -> Result<Self> {
        Self::assemble_with(chain, seats)
    }

    pub(super) fn assemble_with(view: &impl View, mut seats: Vec<FerrySeat>) -> Result<Self> {
        require(seats.len() == BATCH_SIZE, "expected 64 ferry seats")?;
        seats.sort_unstable_by_key(FerrySeat::output);
        let directory = Self::derive(view, &seats)?.id;
        Ok(Self { seats, directory })
    }

    pub fn directory(&self) -> Hash {
        self.directory
    }

    pub fn seats(&self) -> &[FerrySeat] {
        &self.seats
    }

    pub fn check(&self, chain: &Ledger) -> Result<()> {
        self.checked(chain).map(|_| ())
    }

    pub(super) fn checked(&self, view: &impl View) -> Result<Directory> {
        let directory = Self::derive(view, &self.seats)?;
        require(directory.id == self.directory, "wrong ferry directory")?;
        Ok(directory)
    }

    fn derive(view: &impl View, seats: &[FerrySeat]) -> Result<Directory> {
        Self::check_order(seats)?;
        for seat in seats {
            seat.check_with(view)?;
        }
        // Sort each month's four seats. Place the first of each month in
        // ring one, the second in ring two and so on.
        let rings = (0..LANES)
            .map(|lane| std::array::from_fn(|month| seats[month * LANES + lane].output))
            .collect();
        let directory = Directory::checked(view, rings)?;
        directory.check_registered(view)?;
        Ok(directory)
    }

    fn check_order(seats: &[FerrySeat]) -> Result<()> {
        require(seats.len() == BATCH_SIZE, "expected 64 ferry seats")?;
        require(
            seats.windows(2).all(|pair| pair[0].output < pair[1].output),
            "unordered or duplicate ferry seat",
        )?;
        let first = seats[0];
        let first_month = previous_period(first.output.height) / BLOCKS_PER_MONTH;
        for (i, seat) in seats.iter().enumerate() {
            require(
                seat.strand == first.strand && seat.group == first.group,
                "incompatible ferry seats",
            )?;
            require(
                seat.output.month() == first_month + (i / LANES) as u64,
                "expected four ferry seats per month",
            )?;
        }
        Ok(())
    }
}

impl Encode for FerryRoster {
    fn encode(&self, out: &mut Vec<u8>) {
        self.directory.encode(out);
        for seat in &self.seats {
            seat.encode(out);
        }
    }
}

impl Decode for FerryRoster {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let directory = input.array()?;
        let seats = (0..BATCH_SIZE)
            .map(|_| FerrySeat::decode(input))
            .collect::<Result<Vec<_>>>()?;
        Self::check_order(&seats)?;
        Ok(Self { seats, directory })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::parents;
    use super::*;
    use crate::protocol::MAX_HEIGHT;

    #[test]
    fn ferry_accepts_willing_replacements_before_signing() -> Result<()> {
        let (mut chain, fixed, people) = parents(0, false)?;
        let mut seats = people
            .iter()
            .map(|(spend, _)| FerrySeat::new(&chain, spend.id))
            .collect::<Result<Vec<_>>>()?;
        // A fifth eligible receipt in the first month can replace an
        // absentee even though the old wallet policy selects only four.
        let old = seats[0].output();
        let replacement = OutputId {
            index: old.index + 10,
            ..old
        };
        let (other, _, _) = parents(0, false)?;
        chain
            .outputs
            .insert(replacement, other.outputs[&old].clone());
        seats[0] = FerrySeat::new(&chain, replacement)?;
        assert!(FerryRoster::assemble_with(&chain, seats.clone()).is_err());
        chain.seats.insert(replacement, FerryState::Registered);
        let roster = FerryRoster::assemble_with(&chain, seats.clone())?;
        assert_ne!(roster.directory(), fixed.id);
        seats.reverse();
        let bytes = roster.bytes();
        assert_eq!(FerryRoster::assemble_with(&chain, seats)?.bytes(), bytes);
        let copy = FerryRoster::from_bytes(&bytes)?;
        assert_eq!(copy.checked(&chain)?.id, roster.directory());
        assert!(FerryRoster::from_bytes(&bytes[1..]).is_err());
        let mut changed = copy.clone();
        changed.directory[0] ^= 1;
        assert!(changed.checked(&chain).is_err());
        let mut invalid = copy.seats().to_vec();
        invalid[0] = invalid[1];
        assert!(FerryRoster::assemble_with(&chain, invalid).is_err());
        let mut wrong_month = copy.seats().to_vec();
        wrong_month[LANES] = FerrySeat::new(&chain, old)?;
        assert!(FerryRoster::assemble_with(&chain, wrong_month).is_err());
        chain.ages.payment = 2;
        assert!(copy.checked(&chain).is_err());
        chain.ages.payment = 1;
        chain.parent[0] ^= 1;
        copy.checked(&chain)?;
        chain.anchor[0] ^= 1;
        assert!(copy.checked(&chain).is_err());
        Ok(())
    }

    #[test]
    fn ferry_seats_recheck_receipts_and_expiry_across_wrap() -> Result<()> {
        let (mut chain, fixed, people) = parents(MAX_HEIGHT - RETAIN, false)?;
        let seats = people
            .iter()
            .map(|(spend, _)| FerrySeat::new(&chain, spend.id))
            .collect::<Result<Vec<_>>>()?;
        let roster = FerryRoster::assemble_with(&chain, seats)?;
        assert_eq!(roster.checked(&chain)?.id, fixed.id);
        let seat = roster.seats()[0];
        assert_eq!(FerrySeat::from_bytes(&seat.bytes())?, seat);
        let mut changed = seat;
        changed.receipt[0] ^= 1;
        assert!(changed.check_with(&chain).is_err());
        let other = chain.outputs[&people[1].0.id].clone();
        let original = chain.outputs.insert(seat.output(), other).unwrap();
        assert!(roster.checked(&chain).is_err());
        chain.outputs.insert(seat.output(), original);
        chain.height += RETAIN;
        assert!(roster.checked(&chain).is_err());
        Ok(())
    }
}
