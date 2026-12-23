//! Candidate sender / verifier round trips. The fixture owns all the
//! independent wallets, but the settlement code takes only public data.
use super::*;

struct Mail {
    signer: Participant,
    opening: masks::Amount,
    id: Hash,
}

const MASKED: usize = 8 + WIDTH + 32;
const RESPONSE: usize = MASKED + 2 * WIDTH;

impl Mail {
    fn send(self, roster: &Roster, at: usize, context: Hash) -> Result<Vec<u8>> {
        let mut bytes = self.signer.mask(roster, at, self.opening)?.bytes();
        let id = hash(b"lab/horizon/share/v1", &[&self.id, &bytes]);
        self.signer.claim(id, context).encode(&mut bytes);
        require(bytes.len() == RESPONSE, "wrong response size")?;
        Ok(bytes)
    }
}

// One transport datagram per payment. Mode 0 has a fixed-size signed
// suffix. Its individual signature is independent of the admission stamp.
fn read_post<'a>(
    mode: Release,
    stamp: adaptive::stamp::Challenge,
    packet: &'a [u8],
    expected: &[u8],
    split: usize,
) -> Result<&'a [u8]> {
    let extra = if mode == Release::Complete {
        RESPONSE
    } else {
        0
    };
    let size = packet
        .len()
        .checked_sub(extra)
        .ok_or(Error("short packet"))?;
    let (main, suffix) = packet.split_at(size);
    let screened = stamp.screen(None, main)?;
    require(
        split <= expected.len()
            && screened.payment == &expected[..split]
            && screened.proof == &expected[split..],
        "changed payment",
    )?;
    Ok(suffix)
}

struct Posted {
    public: Row,
    body: Vec<u8>,
    split: usize,
    image: Compressed,
    relay: usize,
    expanded: usize,
}

struct Group {
    roster: Roster,
    enrollments: Vec<Enrollment>,
    posts: Vec<Posted>,
    mail: Vec<Mail>,
    early: Vec<Vec<u8>>,
    batch: Batch,
    mode: Release,
}

pub(super) fn payment_domain(
    base: Hash,
    slot: &Enrollment,
    roster: &Roster,
    mode: Release,
) -> Hash {
    let scope = if mode == Release::Complete {
        roster.id
    } else {
        base
    };
    hash(b"lab/horizon/wallet/v1", &[&scope, &slot.key.compress()])
}

fn prepare(ctx: &Context, wallets: &[(OutputId, Account)], mode: Release) -> Result<Group> {
    let n = wallets.len();
    let base = policy(ctx.domain, mode);
    let senders: Vec<_> = (0..n).map(|_| Participant::fresh()).collect();
    let enrollments = senders
        .iter()
        .map(|p| Enrollment::from_bytes(&p.enroll(base).bytes()))
        .collect::<Result<Vec<_>>>()?;
    let roster = Roster::new(base, &enrollments)?;
    let mut effects = Effects::default();
    let mut posts = vec![];
    let mut mail = vec![];
    let mut early = vec![];
    let mut scoped = Context::new(ctx.state, ctx.known)?;
    for (index, (signer, (id, owner))) in senders.into_iter().zip(wallets).enumerate() {
        let slot = &enrollments[index];
        scoped.domain = payment_domain(base, slot, &roster, mode);
        let plan = super::super::plan(&scoped, *id, owner)?;
        let request = Request {
            min: n,
            bits: LINK_BITS,
        };
        let (record, opening) = scoped.authorize(request, &plan)?;
        let (bytes, at) = record.compact(&scoped)?;
        let decoded = Record::read(&scoped, &bytes)?;
        let (public, changes, output) = scoped.check(&decoded)?;
        effects.merge(changes)?;
        let packet = wire::decode_member(&decoded.signed)?;
        let image = packet.body.inputs[0].image.compress();
        require(
            packet.body.inputs.len() == 1 && public.keys.contains(&image),
            "not one input",
        )?;
        let note = output
            .open(owner, ctx.state.strand(), Role::Ordinary)
            .ok_or(Error("bad receipt"))?;
        require(
            note.amount.checked_add(TICK) == Some(opening.value),
            "wrong renewal credit",
        )?;
        if index == 0 {
            let domain = scoped.domain;
            scoped.domain = base;
            assert!(scoped.check(&decoded).is_err());
            scoped.domain = domain;
        }
        let claim = signer.claim(public.id, scoped.domain);
        let mut body = slot.bytes();
        claim.encode(&mut body);
        let extra = body.len();
        body.extend_from_slice(&bytes);
        let mut r = Reader::new(&body);
        let enrolled = Enrollment::decode(&mut r)?;
        enrolled.verify(base)?;
        enrolled.check_claim(public.id, scoped.domain, Proof::decode(&mut r)?)?;
        require(
            enrolled.key == slot.key && r.take(r.remaining())? == bytes,
            "changed envelope",
        )?;
        let stamp = adaptive::stamp::Challenge {
            strand: ctx.state.strand(),
            anchor: Ledger::genesis(ctx.state.strand()),
        };
        let split = at + extra;
        let (mut msg, _) = stamp.stamp(&body[..split], &body[split..])?;
        let relay = msg.len();
        let wallet = Mail {
            signer,
            opening,
            id: public.id,
        };
        if mode == Release::Complete {
            msg.extend(wallet.send(&roster, index, roster.id)?);
        } else {
            mail.push(wallet);
        }
        let suffix = read_post(mode, stamp, &msg, &body, split)?;
        if mode == Release::Complete {
            early.push(suffix.to_vec());
        }
        if index == 0 {
            assert!(read_post(mode, stamp, &msg[..msg.len() - 1], &body, split).is_err());
        }
        let expanded = record.signed.len() + record.proof.as_bytes().len() + 5 + extra;
        posts.push(Posted {
            public,
            body,
            split,
            image,
            relay,
            expanded,
        });
        if (index + 1) % 50 == 0 {
            println!("VALIDATED,{},{}", mode as u8, index + 1);
        }
    }
    let rows = posts.iter().map(|p| p.public.clone()).collect::<Vec<_>>();
    let batch = Batch::new(roster.id, &rows)?;
    require(effects.images == batch.markers, "unexpected images")?;
    Ok(Group {
        roster,
        enrollments,
        posts,
        mail,
        early,
        batch,
        mode,
    })
}

impl Group {
    fn build(&self, parent: Hash) -> Result<settle::Candidate> {
        let mut items = vec![];
        let mut rows = vec![];
        let mut images = vec![];
        for p in &self.posts {
            items.push(full::Item {
                kind: full::AUDIT_ATOMS,
                payment: &p.body[..p.split],
                proof: &p.body[p.split..],
            });
            rows.push(hash(b"lab/horizon/row/v1", &[&p.body]));
            images.push(p.image);
        }
        settle::Candidate::assemble(&self.batch, &rows, &items, &images, self.mode, parent)
    }

    fn context(&self, permit: Option<&settle::Permit>) -> Result<Hash> {
        if self.mode == Release::Complete {
            return Ok(self.roster.id);
        }
        let solved = permit
            .ok_or(Error("waiting for ticket"))?
            .for_batch(&self.batch)?;
        Ok(if self.mode == Release::Portable {
            hash(
                b"lab/horizon/portable/v1",
                &[&self.roster.id, &self.batch.root],
            )
        } else {
            solved
        })
    }

    fn send(&mut self, permit: Option<&settle::Permit>) -> Result<Vec<Vec<u8>>> {
        let context = self.context(permit)?;
        if self.mode == Release::Complete {
            return Ok(std::mem::take(&mut self.early));
        }
        self.mail
            .drain(..)
            .enumerate()
            .map(|(i, wallet)| wallet.send(&self.roster, i, context))
            .collect()
    }

    fn collect(
        &self,
        permit: Option<&settle::Permit>,
        replies: &[Vec<u8>],
    ) -> Result<(masks::Amount, usize)> {
        let context = self.context(permit)?;
        require(replies.len() == self.posts.len(), "wrong reply count")?;
        let mut shares = vec![];
        for (i, response) in replies.iter().enumerate() {
            require(response.len() == RESPONSE, "wrong reply length")?;
            let (payload, signature) = response.split_at(MASKED);
            let expected = hash(
                b"lab/horizon/share/v1",
                &[&self.posts[i].public.id, payload],
            );
            self.enrollments[i].check_claim(expected, context, Proof::from_bytes(signature)?)?;
            shares.push(payload.to_vec());
        }
        let total = Masked::collect(self.batch.entries, &shares, self.batch.sum)?;
        Ok((total, RESPONSE * replies.len()))
    }

    fn release(&mut self, permit: Option<&settle::Permit>) -> Result<(masks::Amount, usize)> {
        let replies = self.send(permit)?;
        self.collect(permit, &replies)
    }
}

pub(super) fn capacity(weight: usize) -> Result<(u64, usize)> {
    let strand = Strand::new(0)?;
    let mut c = adaptive::Controller::new(strand);
    for h in 0..=2000 {
        let limit = c.limits().total;
        if weight <= limit {
            return Ok((h, limit));
        }
        c.record(strand, h + 1, if h < 100 { 180000 } else { limit })?;
    }
    Err(Error("weight never fit"))
}

fn exercise(mut group: Group, vm: &mut RandomX, build_us: u128, kind: &str) -> Result<()> {
    let strand = Strand::new(0)?;
    let tips = Strand::all().map(Ledger::genesis);
    let parent = tips[0];
    let n = group.posts.len();
    let start = Instant::now();
    let early = if group.mode == Release::Complete {
        Some(group.release(None)?)
    } else {
        assert!(group.release(None).is_err());
        None
    };
    let early_us = start.elapsed().as_micros();
    let start = Instant::now();
    let candidate = group.build(parent)?;
    let link_us = start.elapsed().as_micros();
    let mut leaves = Strand::all().map(|s| hash(b"lab/horizon/empty/v1", &[&tips[s.index()]]));
    leaves[0] = candidate.leaf;
    let start = Instant::now();
    let (winner, tries) = BoundTicket::sample(tips, leaves, strand, vm)?;
    let work_us = start.elapsed().as_micros();
    let ticket = BoundTicket::from_bytes(&winner.ticket.bytes())?;
    let start = Instant::now();
    let permit = candidate.check(&ticket, parent, vm)?;
    permit.for_batch(&group.batch)?;
    let mut wrong = group.batch.clone();
    wrong.root[0] ^= 1;
    assert!(permit.for_batch(&wrong).is_err());
    let verify_us = start.elapsed().as_micros();
    assert!(ticket.check(strand, [7; 32], candidate.leaf, vm).is_err());
    let start = Instant::now();
    let (aggregate, responses) = match early {
        Some(pair) => pair,
        None => group.release(Some(&permit))?,
    };
    let opening_us = early_us + start.elapsed().as_micros();
    assert!(group.release(Some(&permit)).is_err());
    let batch = &group.batch;
    assert!(Masked::collect(n, &[], batch.sum).is_err());
    let mut ledger = settle::initial(FIRST)?;
    let expected = aggregate.value;
    let before = ledger.clone();
    let raw = settle::signed(&permit, &winner, batch, aggregate, &ledger)?;
    assert!(settle::accept(&raw, &permit, &wrong, &mut ledger).is_err());
    let mut bad = raw.clone();
    bad[candidate.header.len() + ticket.bytes().len()] ^= 1;
    assert!(settle::accept(&bad, &permit, batch, &mut ledger).is_err());
    assert!(ledger == before);
    // Check an invalid aggregate signed by the actual winning key as well.
    let mut wrong = batch.clone();
    wrong.sum.audit = wrong.sum.audit + Binding::public(1);
    assert!(settle::accept(&raw, &permit, &wrong, &mut ledger).is_err());
    let mut wrong = batch.clone();
    wrong.sum.ordinary += G;
    assert!(settle::accept(&raw, &permit, &wrong, &mut ledger).is_err());
    assert!(ledger == before);
    let moved = settle::accept(&raw, &permit, batch, &mut ledger)?;
    assert_eq!(moved, expected);
    assert_eq!(
        ledger.pool_balance(RETAIN).unwrap() + moved,
        before.pool_balance(RETAIN).unwrap()
    );
    assert_eq!(
        ledger.supply().remaining,
        before.supply().remaining + subsidy(FIRST)
    );
    let after = ledger.clone();
    assert!(settle::accept(&raw, &permit, batch, &mut ledger).is_err());
    assert!(ledger == after);
    let body = candidate.body_bytes();
    let miner = candidate.reward.len();
    let total = raw.len() + body + miner;
    let payments: usize = group.posts.iter().map(|p| p.split).sum();
    let proofs: usize = group.posts.iter().map(|p| p.body.len() - p.split).sum();
    let expanded: usize = group.posts.iter().map(|p| p.expanded).sum();
    let relay: usize = group.posts.iter().map(|p| p.relay).sum();
    let weight = total.max(total + expanded - (payments + proofs + 4 * n));
    let (grew, limit) = capacity(weight)?;
    assert_eq!(
        body,
        payments + proofs + 4 * n + 12 * candidate.payments.len()
    );
    println!(
        "{kind},{},{n},{payments},{proofs},{},{},{body},{miner},{},{total},{weight},{grew},{limit},{relay},{responses},{tries},{build_us},{link_us},{work_us},{verify_us},{opening_us}",
        group.mode as u8,
        candidate.payments.len(),
        candidate.peak,
        raw.len()
    );
    Ok(())
}

#[test]
#[ignore = "real monthly receipts, signed payments, aggregate verification and RandomX"]
fn benchmark_horizon() -> Result<()> {
    let max = std::env::var("HORIZON_MAX")
        .unwrap_or_else(|_| "50".into())
        .parse::<usize>()
        .unwrap();
    require(SIZES.contains(&max), "unknown benchmark size")?;
    let (state, known, wallets) = Archive::monthly_sources(max.div_ceil(32), FIRST)?;
    let ctx = Context::new(&state, &known)?;
    let mut vm = RandomX::new()?;
    // Mutually exclusive local histories, never broadcast or combined.
    for n in SIZES.into_iter().filter(|n| *n <= max) {
        for mode in [Release::Complete, Release::Reply] {
            let start = Instant::now();
            let group = prepare(&ctx, &wallets[..n], mode)?;
            exercise(group, &mut vm, start.elapsed().as_micros(), "HORIZON")?;
        }
    }
    Ok(())
}

// A scale test of the new protocol independent of signed receipt generation.
// Charge a complete payment and proof buffer per slot. Never use opaque
// payloads as evidence that the underlying wallet or payment auditor passed.
fn scale_group(n: usize) -> Result<Group> {
    let mode = Release::Reply;
    let base = policy([17; 32], mode);
    let senders: Vec<_> = (0..n).map(|_| Participant::fresh()).collect();
    let enrollments = senders
        .iter()
        .map(|p| Enrollment::from_bytes(&p.enroll(base).bytes()))
        .collect::<Result<Vec<_>>>()?;
    let roster = Roster::new(base, &enrollments)?;
    let mut posts = vec![];
    let mut mail = vec![];
    for (index, signer) in senders.into_iter().enumerate() {
        let slot = &enrollments[index];
        let domain = payment_domain(base, slot, &roster, mode);
        let opening = masks::Amount {
            value: (1 + index as u64 % 164) * CENT,
            ordinary: random(&mut OsRng),
            audit: scalar(&mut OsRng),
        };
        let values = Part::from(&opening).public();
        // The reference 50-row trial has four receipts per month and
        // four bytes per ring. 64 per month need 16*6/8 = 12 bytes.
        let mut opaque = vec![0; 2389 - 4 + 12 + 3897];
        OsRng.fill_bytes(&mut opaque);
        let id = hash(
            b"lab/horizon/scale-only/v1",
            &[&domain, &values.id(), &opaque],
        );
        let claim = signer.claim(id, domain);
        let mut body = slot.bytes();
        claim.encode(&mut body);
        let split = body.len() + 2389 - 4 + 12;
        body.extend_from_slice(&opaque);
        slot.check_claim(id, domain, claim)?;
        let stamp = adaptive::stamp::Challenge {
            strand: Strand::new(0)?,
            anchor: [0; 32],
        };
        let (msg, _) = stamp.stamp(&body[..split], &body[split..])?;
        stamp.screen(None, &msg)?;
        let image = slot.key.compress();
        let public = Row {
            id,
            values,
            keys: vec![image, values.ordinary.compress()],
            fee: TICK,
            request: Request {
                min: n,
                bits: LINK_BITS,
            },
        };
        mail.push(Mail {
            signer,
            opening,
            id,
        });
        // Only a size model for the expanded article. Use the same
        // 6,326-byte old record plus enrollment and claim as the small run.
        posts.push(Posted {
            public,
            body,
            split,
            image,
            relay: msg.len(),
            expanded: 6326 + 260,
        });
    }
    let rows = posts.iter().map(|p| p.public.clone()).collect::<Vec<_>>();
    let batch = Batch::new(roster.id, &rows)?;
    Ok(Group {
        roster,
        enrollments,
        posts,
        mail,
        early: vec![],
        batch,
        mode,
    })
}

#[test]
#[ignore = "real aggregate and ticket work with size-only payment and proof buffers"]
fn benchmark_scale_only() -> Result<()> {
    let mut vm = RandomX::new()?;
    for n in SIZES {
        let start = Instant::now();
        let group = scale_group(n)?;
        exercise(group, &mut vm, start.elapsed().as_micros(), "SCALE")?;
    }
    Ok(())
}

fn proposed(
    ctx: &Context,
    parent: Hash,
    c: &settle::Candidate,
    ticket: &BoundTicket,
) -> Result<receiver::Proposal> {
    let mut raw = c.header.clone();
    ticket.encode(&mut raw);
    let read = |bytes: &[u8], payments: &[Vec<u8>]| {
        receiver::Proposal::parse(ctx, parent, bytes, payments, &c.reward)
    };
    assert!(read(&raw[..raw.len() - 1], &c.payments).is_err());
    let mut swapped = c.payments.clone();
    swapped.swap(0, 1);
    assert!(read(&raw, &swapped).is_err());
    for i in [0, 1, 2, 3, 51, 53, c.header.len() - 38] {
        let mut bad = raw.clone();
        bad[i] ^= 0x80;
        assert!(read(&bad, &c.payments).is_err());
    }
    read(&raw, &c.payments)
}

fn retry_winner(vm: &mut RandomX, tips: Tips, leaf: Hash) -> Result<chain::Winner> {
    let mut leaves = Strand::all().map(|s| hash(b"lab/horizon/empty/v1", &[&tips[s.index()]]));
    leaves[0] = leaf;
    Ok(BoundTicket::sample(tips, leaves, Strand::new(0)?, vm)?.0)
}

#[test]
#[ignore = "independent public receiver with two different winners and the same payment vector"]
fn benchmark_portable() -> Result<()> {
    let (state, known, wallets) = Archive::monthly_sources(2, FIRST)?;
    let ctx = Context::new(&state, &known)?;
    let tips = Strand::all().map(Ledger::genesis);
    let mut vm = RandomX::new()?;
    let mut group = prepare(&ctx, &wallets[..50], Release::Portable)?;
    let first = group.build(tips[0])?;
    let other = group.build(tips[0])?;
    assert_ne!(first.leaf, other.leaf);
    let prefix = receiver::payment_header(&first);
    assert_eq!(prefix, receiver::payment_header(&other));
    let before_bytes = prefix.len() + first.body_bytes();
    let start = Instant::now();
    let checked = receiver::Checked::read(&ctx, tips[0], prefix, &first.payments)?;
    let pre_us = start.elapsed().as_micros();
    let mut short = first.payments.clone();
    short.pop();
    assert!(receiver::Checked::read(&ctx, tips[0], prefix, &short).is_err());
    let mut changed = first.payments.clone();
    changed[0][15] ^= 1;
    assert!(receiver::Checked::read(&ctx, tips[0], prefix, &changed).is_err());
    let first_key = retry_winner(&mut vm, tips, first.leaf)?;
    let start = Instant::now();
    let request = receiver::request(tips[0], &first, &first_key.ticket);
    let a = checked.resume(tips[0], &request)?;
    let restore_us = start.elapsed().as_micros();
    let start = Instant::now();
    let first_work = a.candidate.check(&a.ticket, tips[0], &mut vm)?;
    let verify_us = start.elapsed().as_micros();
    assert_eq!(a.candidate.leaf, first.leaf);
    assert_eq!(a.candidate.header, first.header);
    assert!(checked.resume([7; 32], &request).is_err());
    assert!(checked.resume(tips[0], &request[1..]).is_err());
    assert!(
        checked
            .resume(tips[0], &request[..request.len() - 1])
            .is_err()
    );
    let mut trailing = request.clone();
    trailing.push(0);
    assert!(checked.resume(tips[0], &trailing).is_err());
    let mut wrong = request.clone();
    wrong[0] ^= 1;
    assert!(checked.resume(tips[0], &wrong).is_err());
    let other_key = retry_winner(&mut vm, tips, other.leaf)?;
    let next_request = receiver::request(tips[0], &other, &other_key.ticket);
    let cached = checked.resume(tips[0], &next_request)?;
    assert_eq!(cached.candidate.leaf, other.leaf);
    assert_eq!(cached.candidate.header, other.header);
    let start = Instant::now();
    let independent = proposed(&ctx, tips[0], &first, &first_key.ticket)?;
    let b = proposed(&ctx, tips[0], &other, &other_key.ticket)?;
    let check_us = start.elapsed().as_micros();
    assert_eq!(independent.candidate.leaf, a.candidate.leaf);
    assert_eq!(independent.ids, a.ids);
    assert_eq!(cached.ids, b.ids);
    assert_eq!(cached.candidate.leaf, b.candidate.leaf);
    assert!(a.mode == Release::Portable && b.mode == a.mode);
    assert_eq!(a.ids, b.ids);
    assert!(group.mail.iter().map(|m| m.id).eq(a.ids.iter().copied()));
    let next_work = b.candidate.check(&b.ticket, tips[0], &mut vm)?;
    assert_ne!(
        first_work.for_batch(&a.batch)?,
        next_work.for_batch(&b.batch)?
    );
    assert!(group.send(None).is_err());
    let start = Instant::now();
    let mut messages = group.send(Some(&first_work))?;
    let send_us = start.elapsed().as_micros();
    assert!(group.mail.is_empty());
    assert!(group.collect(Some(&first_work), &messages[..49]).is_err());
    messages.swap(0, 1);
    assert!(group.collect(Some(&first_work), &messages).is_err());
    messages.swap(0, 1);
    let start = Instant::now();
    let (total, bytes) = group.collect(Some(&first_work), &messages)?;
    let collect_us = start.elapsed().as_micros();
    // The second collector sees only the proposal and those same signed responses.
    let reused = b.open(&next_work, &messages)?;
    assert_eq!(total.value, reused.value);
    let mut ledger = settle::initial(FIRST)?;
    let first_master = settle::signed(&first_work, &first_key, &a.batch, total, &ledger)?;
    let other_master = settle::signed(&next_work, &other_key, &b.batch, reused, &ledger)?;
    let mut fork = ledger.clone();
    assert!(settle::accept(&first_master, &next_work, &b.batch, &mut ledger).is_err());
    assert!(ledger == fork);
    let one = settle::accept(&first_master, &first_work, &a.batch, &mut fork)?;
    let two = settle::accept(&other_master, &next_work, &b.batch, &mut ledger)?;
    assert_eq!(one, two);
    assert!(ledger == fork);
    let proposal = other.header.len()
        + other_key.ticket.bytes().len()
        + other.body_bytes()
        + other.reward.len();
    let block = other_master.len() + other.body_bytes() + other.reward.len();
    assert_eq!(before_bytes + request.len(), proposal + 32 - 38);
    println!(
        "PREFETCH,50,{before_bytes},{},{pre_us},{restore_us},{verify_us},{send_us},{collect_us}",
        request.len()
    );
    println!("PORTABLE,50,{proposal},{block},{bytes},{check_us}");
    Ok(())
}
