//! Public accounting projection of an independently validated proposal.
//! Recheck the bodies here. PoW, packing, freshness, history and fork
//! choice remain obligations of the enclosing block validator.
use super::*;
use crate::{node::Node, zerosync::Checkpoint};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Rewards {
    pub miner: u64,
    pub zerosync: u64,
}

impl Encode for Rewards {
    fn encode(&self, out: &mut Vec<u8>) {
        self.miner.encode(out);
        self.zerosync.encode(out);
    }
}

impl Decode for Rewards {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let miner = u64::decode(input)?;
        let zerosync = u64::decode(input)?;
        require(
            miner <= CAPACITY && valid_checkpoint_amount(zerosync),
            "invalid pay schedule",
        )?;
        Ok(Self { miner, zerosync })
    }
}

/// No arbitrary numeric input for a positive claim. Checkpoint is the
/// pinned crate's verified receipt type. Reuse its historical coverage.
#[derive(Clone, Copy)]
pub(super) enum Award<'a> {
    Empty,
    FromHistory(&'a Node, &'a Checkpoint),
}

impl Award<'_> {
    fn check(&self, parent: &PublicState, ticket: &Ticket, slave: &Slave) -> Result<u64> {
        let strand = parent.strand;
        match *self {
            Self::Empty => {
                require(
                    ticket.checkpoint == [0; 32] && ticket.covered == 0,
                    "missing receipt",
                )?;
                Ok(0)
            }
            Self::FromHistory(node, proof) => {
                let chain = node.ledger(strand);
                require(
                    chain.tip() == parent.id && chain.height() == parent.cal.tip,
                    "wrong award branch",
                )?;
                require(
                    ticket.checkpoint == proof.id() && ticket.checkpoint != [0; 32],
                    "receipt mismatch",
                )?;
                let tips = Strand::all().map(|s| ticket.parent(s));
                let covered = node.history.checkpoint_coverage(&tips, proof)?;
                require(
                    ticket.covered == covered && valid_checkpoint_amount(covered),
                    "coverage mismatch",
                )?;
                if let Some(old) = chain.settled() {
                    require(
                        old.id() == proof.id()
                            || (old.checkpoints() < proof.checkpoints()
                                && old.chainwork() < proof.chainwork()),
                        "superseded checkpoint",
                    )?;
                }
                let earned = chain.claim_amount(proof, covered);
                slave.check_prover(ticket, proof, parent.cal.scale(), earned)?;
                Ok(earned)
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Solo {
    pub tx_id: Hash,
    pub gross: Point,
    pub fee: u64,
    pub ceiling: u64,
}

pub(super) struct Prepared {
    pub parent: Hash,
    pub context: Hash,
    pub ticket: Ticket,
    pub entry: Entry,
    pub debit: Point,
    pub rows: Vec<Solo>,
    pub joint_ceiling: u64,
}

impl Prepared {
    pub fn check(
        parent: &PublicState,
        view: &impl View,
        ticket: &Ticket,
        txs: &[Transaction],
        coinbase: &Slave,
        claim: Award<'_>,
    ) -> Result<Self> {
        Self::with_catalog(
            parent,
            view,
            ticket,
            txs,
            coinbase,
            claim,
            &splits::Catalog::default(),
        )
    }

    pub fn with_catalog(
        parent: &PublicState,
        view: &impl View,
        ticket: &Ticket,
        txs: &[Transaction],
        coinbase: &Slave,
        claim: Award<'_>,
        catalog: &splits::Catalog,
    ) -> Result<Self> {
        let height = view.next_height();
        let strand = view.strand();
        require(
            strand == parent.strand
                && height == next_height(parent.cal.tip)
                && ticket.parent(strand) == parent.id
                && view.period_anchor() == parent.anchor
                && view.next_scale() == parent.cal.scale(),
            "proposal on wrong history",
        )?;
        let mut effects = Effects::default();
        let count = u32::try_from(txs.len()).map_err(|_| Error("too many transactions"))?;
        let mut ordered = count.bytes();
        let mut rows = Vec::new();
        let (mut ordinary_fees, mut solo_fees) = (0u64, 0u64);
        let mut debit = Point::IDENTITY;
        for tx in txs {
            // The old public reservation trail belongs to a different
            // accounting policy. Validate signed transaction effects here.
            effects.include(tx, view, || Ok(()))?;
            let tx_id = tx.id();
            tx_id.encode(&mut ordered);
            let sum = if tx.is_renewal() {
                let gross = tx.outputs()[0].commitment() + Point::public(tx.fee());
                require(gross == tx.core.inputs[0].pseudo, "unlinked solo")?;
                debit += gross;
                rows.push(Solo {
                    tx_id,
                    gross,
                    fee: tx.fee(),
                    ceiling: tx.private_reserve(view)?,
                });
                &mut solo_fees
            } else {
                &mut ordinary_fees
            };
            *sum = sum.checked_add(tx.fee()).ok_or(Error("fees overflow"))?;
        }

        let zerosync = claim.check(parent, ticket, coinbase)?;
        let miner = subsidy(height)
            .checked_add(ordinary_fees)
            .and_then(|v| v.checked_add(solo_fees))
            .ok_or(Error("reward overflow"))?;
        let rewards = Rewards { miner, zerosync };
        let reward = coinbase.coinbase().ok_or(Error("missing coinbase"))?;
        require(
            reward.height() == height && miner <= CAPACITY,
            "invalid coinbase",
        )?;
        coinbase.check_coinbase(strand, miner, MIN_BLOCK_OUTPUTS, zerosync)?;
        coinbase.add_coinbase_outputs(view, &mut effects)?;

        let ages = view.spend_ages();
        let entry = Entry {
            height,
            ages,
            ordinary_fees,
            solo_fees,
            solos: rows.len() as u32,
            rewards,
        };
        parent.cal.plan(&entry)?;
        let joint_ceiling = catalog.upper(view, txs)?;
        let mut ceilings = joint_ceiling.bytes();
        for row in &rows {
            row.ceiling.encode(&mut ceilings);
        }
        let parent = parent.digest();
        let context = hash(
            b"research/master/proposal/1",
            &[
                &parent,
                &strand.bytes(),
                &height.bytes(),
                &ages.payment.bytes(),
                &ages.reward.bytes(),
                &ticket.bytes(),
                &ordered,
                &reward.id(),
                &rewards.bytes(),
                &ceilings,
            ],
        );
        Ok(Self {
            parent,
            context,
            ticket: ticket.clone(),
            entry,
            debit,
            rows,
            joint_ceiling,
        })
    }

    pub fn sign(
        &self,
        message: &Hash,
        solution: Solution,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Proof> {
        require(
            solution.ticket().bytes() == self.ticket.bytes(),
            "wrong signing ticket",
        )?;
        Ok(solution.sign(message, rng))
    }
}
