//! One independent post per prior output in a fixed, complete cohort.
//! No separately enrolled keys, explicit real positions or later replies.
//! The miner learns the total as soon as the last submission is available.
use super::*;
#[path = "credential.rs"]
mod credential;
#[path = "overlap.rs"]
mod overlap;

pub(super) fn supported(n: usize) -> bool {
    n % RING_SIZE == 0 && (4..=60).contains(&(n / RING_SIZE))
}
const SHARE: usize = 8 + WIDTH + 32;

struct Directory {
    id: Hash,
    keys: Vec<Point>,
    lanes: Vec<References>,
    funding: Vec<References>,
    mode: Release,
}

impl Directory {
    // The signed archive has an equal number of two-output splits per month.
    // Take the first output of each split. A lane spans all 16 months.
    fn read(ctx: &Context, mode: Release) -> Result<Self> {
        let width = ctx.known.len() / (2 * RING_SIZE);
        require(
            ctx.known.len() == 2 * width * RING_SIZE && supported(width * RING_SIZE),
            "wrong source count",
        )?;
        let separate = matches!(mode, Release::Separate | Release::Overlap);
        let (slots, stride, funding) = if mode == Release::Overlap {
            (credential::SLOTS, 1, overlap::funding_rings(ctx)?)
        } else if separate {
            (credential::SLOTS, 1, credential::funding_rings(ctx)?)
        } else {
            require(mode == Release::Directory, "wrong directory policy")?;
            (width, 2, vec![])
        };
        let ids = ctx.known.keys().copied().collect::<Vec<_>>();
        let mut keys = vec![];
        let mut lanes = vec![];
        let mut seen = BTreeSet::new();
        let mut raw = vec![width as u8, LINK_BITS];
        for lane in 0..slots {
            let ring: References = std::array::from_fn(|m| ids[2 * width * m + stride * lane]);
            periods::previous_only(ctx.state.view.at, &[ring])?;
            for (m, id) in ring.iter().enumerate() {
                let partner = ids[2 * width * m + ((stride * lane) ^ 1)];
                require(
                    id.index == FIRST_PAYMENT_INDEX + (stride * lane) as u32
                        && id.height == partner.height
                        && partner.index == FIRST_PAYMENT_INDEX + ((stride * lane) ^ 1) as u32
                        && id.height <= RETAIN
                        && id.eligible(ctx.state.view.at),
                    "wrong source layout",
                )?;
                let output = ctx
                    .state
                    .view
                    .records
                    .get(id)
                    .ok_or(Error("unknown source"))?;
                let key = output.record().public(Role::Ordinary)?;
                require(seen.insert(key.compress()), "reused destination")?;
                id.height.encode(&mut raw);
                id.index.encode(&mut raw);
                hash(b"lab/horizon/source/v1", &[&output.bytes()]).encode(&mut raw);
                keys.push(key);
            }
            lanes.push(ring);
        }
        let id = if mode == Release::Overlap {
            // The first sixteen lines are the constant columns. These
            // cover every funding candidate exactly once.
            for ring in &funding[..RING_SIZE] {
                for id in ring {
                    id.height.encode(&mut raw);
                    id.index.encode(&mut raw);
                    hash(
                        b"lab/horizon/source/v1",
                        &[&ctx.state.view.records[id].bytes()],
                    )
                    .encode(&mut raw);
                }
            }
            hash(b"lab/horizon/overlap/v1", &[&ctx.domain, &raw])
        } else if separate {
            for ring in &funding {
                for id in ring {
                    id.height.encode(&mut raw);
                    id.index.encode(&mut raw);
                    hash(
                        b"lab/horizon/source/v1",
                        &[&ctx.state.view.records[id].bytes()],
                    )
                    .encode(&mut raw);
                }
            }
            hash(b"lab/horizon/separate/v1", &[&ctx.domain, &raw])
        } else {
            hash(b"lab/horizon/directory/v1", &[&ctx.domain, &raw])
        };
        Ok(Self {
            id,
            keys,
            lanes,
            funding,
            mode,
        })
    }

    fn position(&self, id: OutputId) -> Option<(usize, usize)> {
        self.lanes.iter().enumerate().find_map(|(lane, ring)| {
            ring.binary_search(&id)
                .ok()
                .map(|j| (lane, lane * RING_SIZE + j))
        })
    }

    fn scope(&self, tag: Hash) -> Hash {
        hash(b"lab/horizon/receipt/v1", &[&self.id, &tag])
    }
}

fn tag(share: &[u8]) -> Hash {
    hash(b"lab/horizon/contribution/v1", &[share])
}

fn challenge(ctx: &Context) -> adaptive::stamp::Challenge {
    let strand = ctx.state.strand();
    adaptive::stamp::Challenge {
        strand,
        anchor: Ledger::genesis(strand),
    }
}

// No list of other submissions or other wallet data is available here.
// The one-input, one-output, unchanged-scale experiment sets the pseudo
// mask equal to the single new output mask, so it is known before signing.
fn post(ctx: &Context, source: OutputId, owner: &Account) -> Result<Vec<u8>> {
    send(ctx, source, owner, None)
}

fn send(
    ctx: &Context,
    source: OutputId,
    owner: &Account,
    auxiliary: Option<(&credential::Holder, Release)>,
) -> Result<Vec<u8>> {
    let (membership, holder, mode) = match auxiliary {
        Some(((id, holder), policy)) => (*id, holder, policy),
        None => (source, owner, Release::Directory),
    };
    let directory = Directory::read(ctx, mode)?;
    let (lane, at) = directory
        .position(membership)
        .ok_or(Error("unassigned output"))?;
    let mut scoped = Context::new(ctx.state, ctx.known)?;
    let mut plan = super::super::plan(&scoped, source, owner)?;
    plan.rings[0] = match mode {
        Release::Overlap => overlap::choose(&directory, source)?,
        Release::Separate => *directory
            .funding
            .iter()
            .find(|r| r.contains(&source))
            .ok_or(Error("unassigned funding output"))?,
        _ => directory.lanes[lane],
    };
    periods::previous_only(ctx.state.view.at, &plan.rings)?;
    let role = ctx.state.view.records[&membership]
        .open_limited(holder, ctx.state.strand(), Units::new(2, 32)?)
        .ok_or(Error("missing role key"))?;
    let mask = plan.openings[0].1;
    let input = &plan.spends[0].opening;
    let hidden = masks::Amount {
        value: input.amount,
        ordinary: mask,
        audit: mask_of(mask)[1],
    };
    let share = Masked::all_peers(directory.id, &directory.keys, at, role.secret, hidden)?.bytes();
    scoped.domain = directory.scope(tag(&share));
    // The imported request code encodes a lower bound. The signed
    // directory policy independently requires all its full rings.
    let request = Request {
        min: SIZES[0],
        bits: LINK_BITS,
    };
    let (record, opening) = scoped.authorize(request, &plan)?;
    require(
        opening.value == input.amount
            && opening.ordinary == mask
            && opening.audit == mask_of(mask)[1],
        "unexpected contribution",
    )?;
    let note = plan.outputs[0]
        .open(owner, ctx.state.strand(), Role::Ordinary)
        .ok_or(Error("bad new receipt"))?;
    require(
        note.amount.checked_add(TICK) == Some(input.amount),
        "wrong credit",
    )?;
    let (wire, split) = record.compact(&scoped)?;
    let mut payment = share;
    if matches!(mode, Release::Separate | Release::Overlap) {
        payment.extend(credential::prove(ctx, &directory, at, role.secret, &wire)?);
    }
    payment.extend(&wire[..split]);
    Ok(challenge(ctx).stamp(&payment, &wire[split..])?.0)
}

struct Accepted {
    public: Row,
    image: Compressed,
    lane: usize,
    eligibility: Option<(usize, Compressed)>,
    expanded: usize,
}

// All ordinary and monetary checks are repeated on receipt of a block.
// A validator needs only the public contribution digest stored in it.
fn validate(
    ctx: &mut Context,
    directory: &Directory,
    item: full::Item<'_>,
    effects: &mut Effects,
) -> Result<Accepted> {
    require(
        item.kind == full::AUDIT_ATOMS && item.payment.len() > 32,
        "wrong directory record",
    )?;
    let (digest, payment) = item.payment.split_at(32);
    ctx.domain = directory.scope(digest.try_into().unwrap());
    let separate = matches!(directory.mode, Release::Separate | Release::Overlap);
    let extra = if separate { credential::BYTES } else { 0 };
    require(payment.len() > extra, "short credential record")?;
    let (proof, payment) = payment.split_at(extra);
    let bytes = [payment, item.proof].concat();
    let record = Record::read(ctx, &bytes)?;
    require(
        record.request.min == SIZES[0]
            && record.request.bits == LINK_BITS
            && record.compact(ctx)?.1 == payment.len(),
        "wrong directory request",
    )?;
    let packet = wire::decode_member(&record.signed)?;
    periods::previous_only(ctx.state.view.at, &packet.body.rings())?;
    require(packet.body.inputs.len() == 1, "wrong input count")?;
    let input = &packet.body.inputs[0];
    let (lane, eligibility) = if separate {
        let funding = directory
            .funding
            .iter()
            .position(|ring| ring == &input.ids)
            .ok_or(Error("unassigned funding ring"))?;
        let (lane, image) = credential::check(ctx, directory, proof, &bytes)?;
        (lane, Some((funding, image)))
    } else {
        let lane = directory
            .lanes
            .iter()
            .position(|ring| ring == &input.ids)
            .ok_or(Error("unassigned ring"))?;
        (lane, None)
    };
    let (public, changes, _) = ctx.check(&record)?;
    effects.merge(changes)?;
    Ok(Accepted {
        public,
        image: input.image.compress(),
        lane,
        eligibility,
        expanded: 32 + extra + record.signed.len() + record.proof.as_bytes().len() + 5,
    })
}

// A separate fixed-size batch policy. No changes to the earlier list
// of admissible request codes or to the imported Batch constructor.
fn complete(directory: &Directory, rows: &[Accepted], effects: &Effects) -> Result<Batch> {
    require(rows.len() == directory.keys.len(), "incomplete directory")?;
    let mut counts = vec![0usize; directory.lanes.len()];
    let mut markers = BTreeSet::new();
    let mut roles = BTreeSet::new();
    let mut funded = vec![0usize; directory.funding.len()];
    let mut ids = BTreeSet::new();
    let mut sum = Hidden::zero();
    let mut fees = 0u64;
    let mut root = directory.id;
    for row in rows {
        let r = &row.public;
        require(
            ids.insert(r.id)
                && r.keys.len() == 2
                && r.keys.contains(&row.image)
                && r.keys.iter().all(|key| markers.insert(*key)),
            "duplicate directory payment",
        )?;
        counts[row.lane] += 1;
        if let Some((funding, image)) = row.eligibility {
            require(roles.insert(image), "repeated eligibility image")?;
            funded[funding] += 1;
        }
        fees = fees.checked_add(r.fee).ok_or(Error("fee overflow"))?;
        sum.add(r.values);
        root = hash(b"lab/horizon/directory-row/v1", &[&root, &r.id]);
    }
    require(
        counts.iter().all(|n| *n == RING_SIZE) && markers == effects.images,
        "wrong ring multiplicities or markers",
    )?;
    if directory.mode == Release::Overlap {
        require(roles.len() == rows.len(), "missing eligibility image")?;
        overlap::check_counts(&funded)?;
    } else if directory.mode == Release::Separate {
        require(
            roles.len() == rows.len() && funded.iter().all(|n| *n == RING_SIZE / 2),
            "incorrect eligibility or spend count",
        )?;
    }
    Ok(Batch {
        epoch: directory.id,
        root,
        bits: LINK_BITS,
        entries: rows.len(),
        fees,
        markers,
        sum,
    })
}

fn check_partition(
    ctx: &Context,
    directory: &Directory,
    items: &[(full::Item<'_>, Compressed)],
) -> Result<(Vec<Accepted>, Effects)> {
    let mut scoped = Context::new(ctx.state, ctx.known)?;
    let mut effects = Effects::default();
    let mut rows = vec![];
    for &(item, image) in items {
        let row = validate(&mut scoped, directory, item, &mut effects)?;
        require(row.image == image, "incorrect ordered image")?;
        rows.push(row);
    }
    Ok((rows, effects))
}

pub(super) fn reconstruct(
    ctx: &Context,
    mode: Release,
    roster: Hash,
    items: Vec<(full::Item<'_>, Compressed)>,
    workers: usize,
) -> Result<(Batch, Vec<Hash>)> {
    let directory = Directory::read(ctx, mode)?;
    require(roster == directory.id, "wrong directory")?;
    let (rows, effects) = match workers {
        1 => check_partition(ctx, &directory, &items)?,
        2 => std::thread::scope(|scope| -> Result<_> {
            let (left, right) = items.split_at(items.len() / 2);
            let worker = scope.spawn(|| check_partition(ctx, &directory, right));
            let (mut front, mut effects) = check_partition(ctx, &directory, left)?;
            let (back, changes) = worker
                .join()
                .map_err(|_| Error("payment worker stopped"))??;
            effects.merge(changes)?;
            front.extend(back);
            Ok((front, effects))
        })?,
        _ => return Err(Error("unsupported worker count")),
    };
    let batch = complete(&directory, &rows, &effects)?;
    Ok((batch, rows.iter().map(|row| row.public.id).collect()))
}

struct Post {
    share: Vec<u8>,
    payment: Vec<u8>,
    proof: Vec<u8>,
}

impl Post {
    fn decode(ctx: &Context, bytes: &[u8]) -> Result<Self> {
        let wire = challenge(ctx).screen(None, bytes)?;
        require(wire.payment.len() > SHARE, "short directory message")?;
        let (share, payment) = wire.payment.split_at(SHARE);
        Masked::from_bytes(share)?;
        let payment = [tag(share).as_slice(), payment].concat();
        Ok(Self {
            share: share.to_vec(),
            payment,
            proof: wire.proof.to_vec(),
        })
    }

    fn item(&self) -> full::Item<'_> {
        full::Item {
            kind: full::AUDIT_ATOMS,
            payment: &self.payment,
            proof: &self.proof,
        }
    }
}

struct Ready {
    batch: Batch,
    opening: masks::Amount,
    candidate: settle::Candidate,
    expanded: usize,
    compact: usize,
    check_us: u128,
    open_us: u128,
    build_us: u128,
}

// The collector sees only the same public ledger and one wire message
// per wallet. It has no access to the prior accounts or the new receipts.
fn collect(ctx: &Context, parent: Hash, inbox: &[Vec<u8>]) -> Result<Ready> {
    receive(ctx, parent, inbox, Release::Directory)
}

fn receive(ctx: &Context, parent: Hash, inbox: &[Vec<u8>], mode: Release) -> Result<Ready> {
    let start = Instant::now();
    let directory = Directory::read(ctx, mode)?;
    let mut scoped = Context::new(ctx.state, ctx.known)?;
    require(inbox.len() == directory.keys.len(), "incomplete inbox")?;
    let mut effects = Effects::default();
    let posts = inbox
        .iter()
        .map(|b| Post::decode(ctx, b))
        .collect::<Result<Vec<_>>>()?;
    let items = posts.iter().map(Post::item).collect::<Vec<_>>();
    let mut rows = vec![];
    for item in &items {
        rows.push(validate(&mut scoped, &directory, *item, &mut effects)?);
    }
    let batch = complete(&directory, &rows, &effects)?;
    let check_us = start.elapsed().as_micros();
    let start = Instant::now();
    let shares = posts
        .iter()
        .map(|post| post.share.clone())
        .collect::<Vec<_>>();
    let opening = Masked::collect(batch.entries, &shares, batch.sum)?;
    let open_us = start.elapsed().as_micros();
    let start = Instant::now();
    let hashes = items
        .iter()
        .map(|item| {
            let raw = [item.payment, item.proof].concat();
            hash(b"lab/horizon/row/v1", &[&raw])
        })
        .collect::<Vec<_>>();
    let images = rows.iter().map(|r| r.image).collect::<Vec<_>>();
    let candidate = settle::Candidate::assemble(&batch, &hashes, &items, &images, mode, parent)?;
    let build_us = start.elapsed().as_micros();
    let expanded = rows.iter().map(|r| r.expanded).sum();
    let compact = items.iter().map(|item| item.len()).sum();
    Ok(Ready {
        batch,
        opening,
        candidate,
        expanded,
        compact,
        check_us,
        open_us,
        build_us,
    })
}

fn controls(ctx: &Context, parent: Hash, inbox: &[Vec<u8>]) -> Result<()> {
    assert!(collect(ctx, parent, &inbox[1..]).is_err());
    let mut duplicate = inbox.to_vec();
    duplicate[1] = duplicate[0].clone();
    assert!(collect(ctx, parent, &duplicate).is_err());
    let mut changed = inbox.to_vec();
    let wire = challenge(ctx).screen(None, &inbox[0])?;
    let mut payment = wire.payment.to_vec();
    payment[0] ^= 1;
    changed[0] = challenge(ctx).stamp(&payment, wire.proof)?.0;
    assert!(collect(ctx, parent, &changed).is_err());
    Ok(())
}

#[test]
#[ignore = "one post per selected old output using a public directory"]
fn benchmark_directory() -> Result<()> {
    let lanes = std::env::var("HORIZON_LANES")
        .unwrap_or_else(|_| "4".into())
        .parse::<usize>()
        .map_err(|_| Error("unsupported ring count"))?;
    require((4..=60).contains(&lanes), "unsupported ring count")?;
    let count = lanes * RING_SIZE;
    let (state, known, wallets) = Archive::monthly_sources(lanes, FIRST)?;
    let ctx = Context::new(&state, &known)?;
    let tips = Strand::all().map(Ledger::genesis);
    let source = Directory::read(&ctx, Release::Directory)?;
    let mut inbox = vec![];
    let mut expected = 0u64; // Independent test oracle, never passed to the collector.
    let mut post_us = 0u128;
    let excluded = wallets
        .iter()
        .find(|(id, _)| source.position(*id).is_none())
        .unwrap();
    assert!(post(&ctx, excluded.0, &excluded.1).is_err());
    for (id, owner) in &wallets {
        if source.position(*id).is_some() {
            let start = Instant::now();
            inbox.push(post(&ctx, *id, owner)?);
            post_us += start.elapsed().as_micros();
            let receipt = state.view.records[id]
                .open_limited(owner, state.strand(), Units::new(2, 32)?)
                .ok_or(Error("bad test receipt"))?;
            expected = expected
                .checked_add(receipt.amount)
                .ok_or(Error("test overflow"))?;
            if inbox.len() % 16 == 0 {
                println!("POSTS,{count},{}", inbox.len());
            }
        }
    }
    assert_eq!(inbox.len(), count);
    drop(wallets);
    controls(&ctx, tips[0], &inbox)?;
    let sent = inbox.iter().map(Vec::len).sum::<usize>();
    let ready = collect(&ctx, tips[0], &inbox)?;
    assert_eq!(ready.opening.value, expected);
    let c = &ready.candidate;
    if count == 64 {
        // A competing miner reverses exactly the same submissions.
        inbox.reverse();
        let other = collect(&ctx, tips[0], &inbox)?;
        assert_eq!(other.opening.value, expected);
        assert!(other.opening.ordinary == ready.opening.ordinary);
        assert!(other.opening.audit == ready.opening.audit);
        assert_ne!(other.batch.root, ready.batch.root);
        assert_ne!(other.candidate.leaf, c.leaf);
        assert_eq!(other.batch.markers, ready.batch.markers);
        assert_eq!(other.candidate.body_bytes(), c.body_bytes());
        println!("REORDER,{count},{}", other.check_us);
    }
    drop(inbox);
    verify_block(&ctx, ready, sent, expected, post_us, Release::Directory)
}

fn verify_block(
    ctx: &Context,
    ready: Ready,
    sent: usize,
    expected: u64,
    post_us: u128,
    mode: Release,
) -> Result<()> {
    let c = &ready.candidate;
    let count = ready.batch.entries;
    let tips = Strand::all().map(Ledger::genesis);
    let mut leaves = Strand::all().map(|s| hash(b"lab/horizon/empty/v1", &[&tips[s.index()]]));
    leaves[0] = c.leaf;
    let mut vm = RandomX::new()?;
    let start = Instant::now();
    let (winner, tries) = BoundTicket::sample(tips, leaves, ctx.state.strand(), &mut vm)?;
    let work_us = start.elapsed().as_micros();
    let permit = c.check(&winner.ticket, tips[0], &mut vm)?;
    let ledger = settle::initial(FIRST)?;
    let master = settle::signed(&permit, &winner, &ready.batch, ready.opening, &ledger)?;
    let mut pre = c.header.clone();
    winner.ticket.encode(&mut pre);
    let body = c.body_bytes();
    let total = master.len() + body + c.reward.len();
    let weight = total.max(total + ready.expanded - ready.compact);
    let (grew, limit) = bench::capacity(weight)?;
    assert!(weight <= limit);
    println!("CAPACITY,{count},{grew},{limit}");
    let mut times = vec![];
    let mut reference = None;
    let schedule: &[usize] = if std::env::var("HORIZON_COMPARE").as_deref() == Ok("1") {
        &[1, 2, 2, 1]
    } else {
        &[1]
    };
    for &workers in schedule {
        let mut copy = ledger.clone();
        let start = Instant::now();
        let public = receiver::Proposal::parse_with_workers(
            ctx,
            tips[0],
            &pre,
            &c.payments,
            &c.reward,
            workers,
        )?;
        let checked = public.candidate.check(&public.ticket, tips[0], &mut vm)?;
        require(public.mode == mode, "different directory policy")?;
        assert_eq!(public.candidate.leaf, c.leaf);
        let moved = settle::accept(&master, &checked, &public.batch, &mut copy)?;
        let us = start.elapsed().as_micros();
        times.push(us);
        assert_eq!(expected, moved);
        if let Some(after) = &reference {
            assert!(after == &copy);
        } else {
            reference = Some(copy.clone());
        }
        let after = copy.clone();
        assert!(settle::accept(&master, &checked, &public.batch, &mut copy).is_err());
        assert!(copy == after);
        println!("VERIFY,{count},{workers},{us}");
    }
    let verify_us = times[0];
    let label = if mode == Release::Overlap {
        "LINES"
    } else if mode == Release::Directory {
        "DIRECTORY"
    } else {
        "SEPARATE"
    };
    println!(
        "{label},{count},{sent},{},{body},{},{},{},{total},{weight},{post_us},{},{},{},{tries},{work_us},{verify_us}",
        c.payments.len(),
        c.peak,
        master.len(),
        c.reward.len(),
        ready.check_us,
        ready.open_us,
        ready.build_us
    );
    Ok(())
}
