//! Only the last sender answers a winning ticket. The wallet receives no
//! earlier shares and the collector receives no opening with the lid.
use super::*;
use crate::node::Node;
use crate::ticket::{RandomX, Solution, Ticket, VerifyWork, monero::ParentProof};

#[derive(Clone)]
pub struct RenewalLid {
    pub(super) directory: Hash,
    pub(super) parent: Hash,
    pub(super) member: Transaction,
}

impl RenewalLid {
    pub fn directory(&self) -> Hash {
        self.directory
    }
    pub fn strand(&self) -> Strand {
        self.member.strand()
    }
    pub fn id(&self) -> Hash {
        self.member.id()
    }
}

impl Encode for RenewalLid {
    fn encode(&self, out: &mut Vec<u8>) {
        self.directory.encode(out);
        self.parent.encode(out);
        self.member.encode(out);
    }
}

impl Decode for RenewalLid {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let directory = r.array()?;
        let parent = r.array()?;
        let member = Transaction::decode(r)?;
        member.member_directory()?;
        member.check_sender_work()?;
        Ok(Self {
            directory,
            parent,
            member,
        })
    }
}

/// Only the public lid has a wire encoding. Keep this object at the sender.
pub struct PendingLid {
    lid: RenewalLid,
    youngest: OutputId,
    prefix: Hash,
    share: Share,
}

impl PendingLid {
    pub(crate) fn for_coin(
        chain: &Ledger,
        spend: Spend,
        to: Address,
        fee: u64,
        level: WorkLevel,
        prefix: Hash,
    ) -> Result<Self> {
        let directory = Directory::for_coin(chain, spend.id)?;
        Self::make(chain, &directory, spend, to, fee, level, prefix)
    }

    pub(super) fn make(
        view: &impl View,
        directory: &Directory,
        spend: Spend,
        to: Address,
        fee: u64,
        level: WorkLevel,
        prefix: Hash,
    ) -> Result<Self> {
        let RenewalSubmission { member, share } =
            RenewalSubmission::make(view, directory, spend, to, fee, level, Some(prefix))?;
        let lid = RenewalLid {
            directory: directory.id,
            parent: view.tip(),
            member,
        };
        // A checked directory has a single source period and maturity class.
        let youngest = *directory
            .rings
            .iter()
            .flatten()
            .max()
            .expect("checked directory");
        Ok(Self {
            lid,
            youngest,
            prefix,
            share,
        })
    }

    pub fn lid(&self) -> &RenewalLid {
        &self.lid
    }

    pub fn release(
        &self,
        request: &RenewalRequest,
        node: &Node,
        engine: &mut RandomX,
    ) -> Result<RenewalReply> {
        node.ensure_running()?;
        require(
            Strand::all()
                .into_iter()
                .all(|s| node.history.knows(s, &request.ticket.parent(s))),
            "unknown renewal ticket reference",
        )?;
        let strand = self.lid.strand();
        let view = node.ledger(strand);
        let tips = Strand::all().map(|s| request.ticket.parent(s));
        let ages = node.history.ticket_ages(strand, view.next_height(), tips);
        require(
            self.youngest.eligible_with(view.next_height(), ages),
            "insufficient renewal ticket confirmations",
        )?;
        // Work binds the exact ticket bytes. Receipt selection is local to
        // miners. Nodes validate the proof and its payment with the block.
        self.release_with(request, view, engine)
    }

    pub(super) fn release_with(
        &self,
        request: &RenewalRequest,
        view: &impl View,
        engine: &mut impl VerifyWork,
    ) -> Result<RenewalReply> {
        require(
            self.lid.strand() == view.strand()
                && self.lid.parent == view.tip()
                && self.lid.member.member_directory()?
                    == lid_statement(view, self.lid.directory, self.prefix)?,
            "stale renewal lid",
        )?;
        let batch = FerryWork::Close.check(&self.lid.id(), request.closing_nonce)?;
        require(
            request.ticket.renewals().binary_search(&batch).is_ok(),
            "wrong renewal commitment",
        )?;
        request.ticket.verify(
            view.strand(),
            view.tip(),
            view.difficulty()?,
            request.merged.as_deref(),
            engine,
        )?;
        Ok(RenewalReply {
            batch,
            share: self.share.clone(),
        })
    }
}

pub struct RenewalRequest {
    ticket: Ticket,
    merged: Option<Box<ParentProof>>,
    closing_nonce: u32,
}

impl Encode for RenewalRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        self.ticket.encode(out);
        out.push(u8::from(self.merged.is_some()));
        if let Some(proof) = &self.merged {
            proof.encode(out);
        }
        self.closing_nonce.encode(out);
    }
}

impl Decode for RenewalRequest {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let ticket = Ticket::read(r, true)?;
        let merged = match u8::decode(r)? {
            0 => None,
            1 => Some(Box::new(ParentProof::decode(r)?)),
            _ => return Err(Error("invalid renewal work mode")),
        };
        let closing_nonce = u32::decode(r)?;
        Ok(Self {
            ticket,
            merged,
            closing_nonce,
        })
    }
}

pub struct RenewalReply {
    batch: Hash,
    share: Share,
}

impl Encode for RenewalReply {
    fn encode(&self, out: &mut Vec<u8>) {
        self.batch.encode(out);
        self.share.encode(out);
    }
}

impl Decode for RenewalReply {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            batch: r.array()?,
            share: Share::decode(r)?,
        })
    }
}

impl RenewalBatch {
    pub fn covers(&self, solution: &Solution) -> bool {
        let Some(closed) = &self.closed else {
            return false;
        };
        let lid = &closed.lid;
        let ticket = solution.ticket();
        solution.strand() == lid.strand()
            && lid.parent == ticket.parent(lid.strand())
            && ticket.renewals().binary_search(&closed.commitment).is_ok()
    }

    pub fn request(&self, solution: &Solution) -> Result<RenewalRequest> {
        require(self.covers(solution), "wrong renewal solution")?;
        Ok(RenewalRequest {
            ticket: solution.ticket().clone(),
            merged: solution.merged.clone(),
            closing_nonce: self.closed()?.nonce,
        })
    }

    pub fn add_reply(&mut self, reply: RenewalReply) -> Result<()> {
        let closed = self.closed()?;
        require(reply.batch == closed.commitment, "wrong renewal batch")?;
        require(self.reply.is_none(), "duplicate lid reply")?;
        require(
            closed.lid.member.core.proofs[0].nonce == reply.share.commitment(),
            "wrong lid contribution",
        )?;
        self.reply = Some(reply.share);
        Ok(())
    }
}
