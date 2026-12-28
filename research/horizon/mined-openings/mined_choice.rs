// A reviewed choice names the plan and the actual ring layout. A slot
// number on its own can refer to a different group after a branch change.
#[derive(Clone)]
pub struct MinedChoice {
    slot: u32,
    normal: u8,
    plan: Hash,
    roster: FerryRoster,
}

impl MinedChoice {
    pub fn review(chain: &Ledger, slot: u32, normal: u8, id: OutputId) -> Result<Self> {
        let group = chain.mined_opening(slot)?;
        let label = group
            .seats
            .iter()
            .position(|seat| seat.output() == id)
            .ok_or(Error("receipt outside mined opening"))? as u8;
        let side = ((normal & label).count_ones() & 1) as u8;
        let roster = group.roster(chain, normal, side)?;
        Ok(Self {
            slot,
            normal,
            plan: group.plan,
            roster,
        })
    }

    pub fn roster(&self) -> &FerryRoster {
        &self.roster
    }

    fn checked(&self, chain: &Ledger, id: OutputId) -> Result<Directory> {
        let active = Self::review(chain, self.slot, self.normal, id)?;
        require(
            self.plan == active.plan && self.roster.directory() == active.roster.directory(),
            "mined choice changed since review",
        )?;
        active.roster.checked_with(chain, self.plan)
    }
}

impl RenewalSubmission {
    pub(crate) fn for_opening(
        chain: &Ledger,
        choice: &MinedChoice,
        spend: Spend,
        to: Address,
        fee: u64,
        level: WorkLevel,
    ) -> Result<Self> {
        let directory = choice.checked(chain, spend.id)?;
        Self::make(chain, &directory, spend, to, fee, level)
    }
}
