// Explicit one-byte strand mask. Each set bit adds a 32-bit slot and
// 32-bit work nonce in strand order. Only the selected strand pays.
use crate::ledger::opening::{Claim, qualifies};

impl Ticket {
    fn write_openings(&self, out: &mut Vec<u8>) {
        let mut mask = 0u8;
        for (i, claim) in self.openings.iter().enumerate() {
            if claim.is_some() {
                mask |= 1 << i;
            }
        }
        mask.encode(out);
        for claim in self.openings.iter().flatten() {
            claim.slot.encode(out);
            claim.nonce.encode(out);
        }
    }

    fn read_openings(input: &mut Reader<'_>) -> Result<[Option<Claim>; STRANDS]> {
        let mask = u8::decode(input)?;
        let mut result = [None; STRANDS];
        for (i, claim) in result.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                *claim = Some(Claim {
                    slot: u32::decode(input)?,
                    nonce: u32::decode(input)?,
                });
            }
        }
        Ok(result)
    }

    pub(crate) fn opening(&self, strand: Strand) -> Option<Claim> {
        self.openings[strand.index()]
    }

    pub(crate) fn issue_key(&self) -> crate::crypto::curve::Compressed {
        self.owner.compress()
    }
}

impl Candidate {
    /// Add work for the next eligible group on this strand before attempting
    /// RandomX. The returned slot names the group in this spending period.
    pub fn prepare_opening(&mut self, chain: &crate::ledger::Ledger) -> Result<u32> {
        Ok(self.bind_opening(chain)?.slot)
    }

    pub(crate) fn bind_opening(&mut self, chain: &crate::ledger::Ledger) -> Result<Claim> {
        let strand = chain.strand();
        require(
            self.ticket.parent(strand) == chain.tip(),
            "stale opening parent",
        )?;
        let next = chain
            .next_opening()?
            .ok_or(crate::Error("no new ferry coverage"))?;
        let job = next.job(chain, &self.ticket.issue_key());
        let nonce = (0..=u32::MAX)
            .find(|&n| qualifies(job, n))
            .ok_or(crate::Error("opening nonce exhausted"))?;
        let claim = Claim {
            slot: next.slot,
            nonce,
        };
        self.ticket.openings[strand.index()] = Some(claim);
        Ok(claim)
    }

    #[cfg(test)]
    pub(crate) fn set_test_claim(&mut self, strand: Strand, claim: Claim) {
        self.ticket.openings[strand.index()] = Some(claim);
    }

    #[cfg(test)]
    pub(crate) fn test_key(&self) -> crate::crypto::curve::Compressed {
        self.ticket.issue_key()
    }
}

// The simulated work engines store their desired strand in the mining
// nonce. Read the ticket prefix so optional fields cannot shift the nonce.
#[cfg(test)]
pub(crate) fn simulated_strand(bytes: &[u8]) -> u8 {
    let prefix = Ticket::read(&mut Reader::new(bytes), false).expect("encoded test ticket");
    (prefix.nonce & 7) as u8
}

#[test]
fn mined_opening_ticket_lengths() -> Result<()> {
    let mut candidate = Candidate::new([[0; 32]; STRANDS], &mut rand_core::OsRng);
    let baseline = candidate.ticket.bytes().len() - 1;
    for mask in 0u8..=255 {
        let mut ticket = candidate.ticket.clone();
        ticket.nonce = u64::from(mask & 7);
        for i in 0..STRANDS {
            if mask & (1 << i) != 0 {
                ticket.openings[i] = Some(Claim {
                    slot: 51 + i as u32,
                    nonce: 0x11223344 + i as u32,
                });
            }
        }
        let bytes = ticket.bytes();
        assert_eq!(simulated_strand(&bytes), mask & 7);
        assert_eq!(bytes[baseline], mask);
        assert_eq!(bytes.len(), baseline + 1 + 8 * mask.count_ones() as usize);
        assert_eq!(ticket.extra_bytes(), bytes.len() - baseline);
        let decoded = Ticket::read(&mut Reader::new(&bytes), false)?;
        assert_eq!(decoded.openings, ticket.openings);
        assert_eq!(decoded.bytes(), bytes);
        assert!(Ticket::read(&mut Reader::new(&bytes[..bytes.len() - 1]), false).is_err());
    }
    candidate.bind_renewals(vec![[0x72; 32]])?;
    candidate.set_test_claim(Strand::new(0)?, Claim { slot: 2, nonce: 3 });
    let bytes = candidate.ticket.bytes();
    let both = Ticket::read(&mut Reader::new(&bytes), true)?;
    assert_eq!(both.bytes(), bytes);
    assert_eq!(both.extra_bytes(), 9 + 4 + 32);
    println!("All 256 strand masks round-trip. Truncation rejected for each mask.");
    Ok(())
}
