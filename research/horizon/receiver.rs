//! Independent receiver for the original-unit, one-input lab proposal.
use super::*;

pub(super) struct Proposal {
    pub candidate: settle::Candidate,
    pub ticket: BoundTicket,
    pub batch: Batch,
    pub mode: Release,
    pub ids: Vec<Hash>,
}

struct Prefix<'a> {
    mode: Release,
    roster: Hash,
    n: usize,
    start: Hash,
    links: &'a [u8],
    reward: u64,
    count: usize,
}

fn prefix<'a>(r: &mut Reader<'a>, header: &'a [u8], parent: Hash) -> Result<Prefix<'a>> {
    require(u8::decode(r)? == 0x21, "wrong lab format")?;
    let mode = match u8::decode(r)? {
        0 => Release::Complete,
        1 => Release::Reply,
        2 => Release::Portable,
        3 => Release::Directory,
        4 => Release::Separate,
        5 => Release::Overlap,
        _ => return Err(Error("unknown disclosure policy")),
    };
    require(
        Strand::decode(r)?.index() == 0 && u64::decode(r)? == FIRST && u64::decode(r)? == 0,
        "wrong fixture clock or strand",
    )?;
    let roster = r.array()?;
    let n = usize::from(u16::decode(r)?);
    let supported = match mode {
        Release::Directory => directory::supported(n),
        Release::Separate | Release::Overlap => n == 64,
        _ => SIZES.contains(&n),
    };
    require(supported, "unsupported cohort")?;
    let raw = &header[..header.len() - r.remaining()];
    let start = hash(b"lab/horizon/start/v1", &[raw, &parent]);
    let links = r.take(4 * n)?;
    let reward = u64::decode(r)?;
    let count = u32::decode(r)? as usize;
    require((2..=n + 1).contains(&count), "wrong slave count")?;
    Ok(Prefix {
        mode,
        roster,
        n,
        start,
        links,
        reward,
        count,
    })
}

fn check_summary(r: &mut Reader<'_>, raw: &[u8], n: usize) -> Result<Vec<Compressed>> {
    require(
        r.array::<32>()? == hash(b"slave", &[raw])
            && usize::from(u16::decode(r)?) == n
            && u32::decode(r)? as usize == n,
        "bad slave summary",
    )?;
    (0..n).map(|_| r.array()).collect()
}

struct Entry<'a> {
    slot: Enrollment,
    claim: Proof,
    payment: &'a [u8],
    proof: &'a [u8],
    image: Compressed,
}

impl<'a> Entry<'a> {
    fn parse(item: full::Item<'a>, image: Compressed) -> Result<Self> {
        require(item.kind == full::AUDIT_ATOMS, "wrong attachment type")?;
        let mut r = Reader::new(item.payment);
        let slot = Enrollment::decode(&mut r)?;
        let claim = Proof::decode(&mut r)?;
        let payment = r.take(r.remaining())?;
        Ok(Self {
            slot,
            claim,
            payment,
            proof: item.proof,
            image,
        })
    }

    fn validate(&self, ctx: &Context, n: usize) -> Result<(Row, Effects)> {
        let wire = [self.payment, self.proof].concat();
        let record = Record::read(ctx, &wire)?;
        require(
            record.request.min == n
                && record.request.bits == LINK_BITS
                && record.compact(ctx)?.1 == self.payment.len(),
            "wrong payment parameters",
        )?;
        let (row, changes, _) = ctx.check(&record)?;
        let packet = wire::decode_member(&record.signed)?;
        require(
            packet.body.inputs.len() == 1 && packet.body.inputs[0].image.compress() == self.image,
            "unexpected ordered image",
        )?;
        self.slot.check_claim(row.id, ctx.domain, self.claim)?;
        Ok((row, changes))
    }
}

fn reconstruct(ctx: &Context, fields: &Prefix, records: &[Entry]) -> Result<(Batch, Vec<Hash>)> {
    let domain = policy(ctx.domain, fields.mode);
    let members = records.iter().map(|e| e.slot).collect::<Vec<_>>();
    let roster = Roster::new(domain, &members)?;
    require(fields.roster == roster.id, "uncommitted roster")?;
    let mut scoped = Context::new(ctx.state, ctx.known)?;
    let mut rows = vec![];
    let mut changes = Effects::default();
    for record in records {
        scoped.domain = bench::payment_domain(domain, &record.slot, &roster, fields.mode);
        let (row, effects) = record.validate(&scoped, fields.n)?;
        changes.merge(effects)?;
        rows.push(row);
    }
    let batch = Batch::new(roster.id, &rows)?;
    require(changes.images == batch.markers, "unexpected marker set")?;
    Ok((batch, rows.iter().map(|r| r.id).collect()))
}

// A checked payment vector is scoped to the immutable state snapshot
// and one parent. This cache holds no wallet secrets or aggregate opening.
pub(super) struct Checked<'a> {
    ctx: &'a Context<'a>,
    parent: Hash,
    prefix: Vec<u8>,
    payments: Vec<Vec<u8>>,
    tip: Hash,
    peak: usize,
    batch: Batch,
    ids: Vec<Hash>,
    mode: Release,
    reward: u64,
    name: Hash,
}

// Fixed layout of this one-output experiment. The last summary is for
// the coinbase, which has no key images. Its recipient can change.
const SUMMARY: usize = 32 + 2 + 4;
const TICKET: usize = 8 * 32 + WIDTH + 8 + 3 * 32;
const REWARD: usize = 319;
const FINAL: usize = 144 + 52 + 104;

fn reward_summary(raw: &[u8]) -> Vec<u8> {
    let mut bytes = hash(b"slave", &[raw]).to_vec();
    0u16.encode(&mut bytes);
    0u32.encode(&mut bytes);
    bytes
}

impl<'a> Checked<'a> {
    pub fn read(
        ctx: &'a Context<'a>,
        parent: Hash,
        raw: &[u8],
        payments: &[Vec<u8>],
    ) -> Result<Self> {
        Self::read_with_workers(ctx, parent, raw, payments, 1)
    }

    fn read_with_workers(
        ctx: &'a Context<'a>,
        parent: Hash,
        raw: &[u8],
        payments: &[Vec<u8>],
        workers: usize,
    ) -> Result<Self> {
        let mut r = Reader::new(raw);
        let fields = prefix(&mut r, raw, parent)?;
        require(
            ctx.state.strand().index() == 0
                && ctx.state.view.at == FIRST
                && fields.count == payments.len() + 1,
            "wrong proposal context",
        )?;
        let mut items = vec![];
        let mut links = vec![];
        let mut peak = 0;
        let mut weight = raw.len() + SUMMARY + TICKET + REWARD + FINAL;
        for data in payments {
            require(
                data.len() <= crate::block::SLAVE_TARGET_BYTES,
                "oversized body",
            )?;
            weight += data.len();
            require(
                weight <= crate::difficulty::MAX_BLOCK_BYTES,
                "above hard limit",
            )?;
            let slave = full::Slave::read(data)?;
            require(
                slave.height == FIRST && slave.items.len() + items.len() <= fields.n,
                "bad payment slave",
            )?;
            let images = check_summary(&mut r, data, slave.items.len())?;
            peak = peak.max(data.len());
            for (item, image) in slave.items.into_iter().zip(images) {
                let row = [item.payment, item.proof].concat();
                links.push(hash(b"lab/horizon/row/v1", &[&row]));
                items.push((item, image));
            }
        }
        require(items.len() == fields.n, "missing row")?;
        let tip = chain::check_links(fields.start, &links, fields.links)?;
        require(r.remaining() == 0, "trailing template data")?;
        let (batch, ids) = if matches!(
            fields.mode,
            Release::Directory | Release::Separate | Release::Overlap
        ) {
            directory::reconstruct(ctx, fields.mode, fields.roster, items, workers)?
        } else {
            let records = items
                .into_iter()
                .map(|(item, image)| Entry::parse(item, image))
                .collect::<Result<Vec<_>>>()?;
            reconstruct(ctx, &fields, &records)?
        };
        require(
            subsidy(FIRST).checked_add(batch.fees) == Some(fields.reward),
            "wrong reward",
        )?;
        let name = hash(b"lab/horizon/template/v1", &[&parent, raw]);
        Ok(Self {
            ctx,
            parent,
            prefix: raw.to_vec(),
            payments: payments.to_vec(),
            tip,
            peak,
            batch,
            ids,
            mode: fields.mode,
            reward: fields.reward,
            name,
        })
    }

    fn finish(&self, ticket: BoundTicket, reward: &[u8]) -> Result<Proposal> {
        require(reward.len() == REWARD, "wrong fixture reward length")?;
        let miner = Slave::from_bytes(reward)?;
        miner.check_coinbase(self.ctx.state.strand(), self.reward)?;
        require(
            miner.coinbase().is_some_and(|cb| cb.height() == FIRST),
            "bad coinbase height",
        )?;
        let mut header = self.prefix.clone();
        header.extend(reward_summary(reward));
        let leaf = hash(
            b"lab/horizon/candidate/v1",
            &[&header, &self.parent, &self.tip, &self.batch.root],
        );
        let candidate = settle::Candidate {
            header,
            payments: self.payments.clone(),
            reward: reward.to_vec(),
            leaf,
            peak: self.peak,
            batch: self.batch.root,
        };
        Ok(Proposal {
            candidate,
            ticket,
            batch: self.batch.clone(),
            mode: self.mode,
            ids: self.ids.clone(),
        })
    }

    // Only the template reference, the solution and the chosen reward
    // are sent on the second path. The reconstructed proposal still
    // needs Candidate::check before the wallet can obtain a permit.
    pub fn resume(&self, active_parent: Hash, raw: &[u8]) -> Result<Proposal> {
        let mut r = Reader::new(raw);
        require(
            active_parent == self.parent && r.array::<32>()? == self.name,
            "different proposal or stale parent",
        )?;
        let ticket = BoundTicket::decode(&mut r)?;
        let reward = r.take(REWARD)?;
        require(r.remaining() == 0, "trailing request bytes")?;
        self.finish(ticket, reward)
    }
}

pub(super) fn payment_header(candidate: &settle::Candidate) -> &[u8] {
    &candidate.header[..candidate.header.len() - SUMMARY]
}

pub(super) fn request(
    parent: Hash,
    candidate: &settle::Candidate,
    ticket: &BoundTicket,
) -> Vec<u8> {
    let raw = payment_header(candidate);
    let mut bytes = hash(b"lab/horizon/template/v1", &[&parent, raw]).to_vec();
    ticket.encode(&mut bytes);
    bytes.extend(&candidate.reward);
    bytes
}

impl Proposal {
    pub fn parse(
        ctx: &Context,
        parent: Hash,
        raw: &[u8],
        payments: &[Vec<u8>],
        reward: &[u8],
    ) -> Result<Self> {
        Self::parse_with_workers(ctx, parent, raw, payments, reward, 1)
    }

    pub fn parse_with_workers(
        ctx: &Context,
        parent: Hash,
        raw: &[u8],
        payments: &[Vec<u8>],
        reward: &[u8],
        workers: usize,
    ) -> Result<Self> {
        let size = raw
            .len()
            .checked_sub(SUMMARY + TICKET)
            .ok_or(Error("short proposal"))?;
        let (header, end) = raw.split_at(size);
        let mut r = Reader::new(end);
        check_summary(&mut r, reward, 0)?;
        let ticket = BoundTicket::decode(&mut r)?;
        require(r.remaining() == 0, "trailing proposal data")?;
        Checked::read_with_workers(ctx, parent, header, payments, workers)?.finish(ticket, reward)
    }
}

impl Proposal {
    pub fn open(&self, permit: &settle::Permit, responses: &[Vec<u8>]) -> Result<masks::Amount> {
        permit.for_batch(&self.batch)?;
        require(
            self.mode == Release::Portable && self.ids.len() == responses.len(),
            "unexpected portable release",
        )?;
        let domain = hash(
            b"lab/horizon/portable/v1",
            &[&self.batch.epoch, &self.batch.root],
        );
        let mut shares = vec![];
        for data in &self.candidate.payments {
            for item in full::Slave::read(data)?.items {
                let i = shares.len();
                let slot = Enrollment::decode(&mut Reader::new(item.payment))?;
                let mut r = Reader::new(&responses[i]);
                let payload = r.take(8 + WIDTH + 32)?;
                let expected = hash(b"lab/horizon/share/v1", &[&self.ids[i], payload]);
                slot.check_claim(expected, domain, Proof::decode(&mut r)?)?;
                require(r.remaining() == 0, "trailing response bytes")?;
                shares.push(payload.to_vec());
            }
        }
        Masked::collect(self.batch.entries, &shares, self.batch.sum)
    }
}
