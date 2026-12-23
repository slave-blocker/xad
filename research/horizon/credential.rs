//! Optional eligibility proof for an unrelated old receipt. No debit,
//! credit, spend image or claim to its value is created by this proof.
use super::*;
use crate::crypto::clsag::{
    self, Member, Ring, Statement,
    bundle::{Bundle, Witness},
};
use crate::crypto::curve;

pub(super) const BYTES: usize = 1 + WIDTH * 2 + 926;
pub(super) const SLOTS: usize = 4;
pub(super) const SPLITS: usize = 6;
const PER_MONTH: usize = SPLITS * 2;

pub(super) type Holder = (OutputId, Account);

fn offset(id: Hash, key: Point) -> Scalar {
    curve::challenge(b"lab/horizon/credential-key/v1", &[&id, &key.compress()])
}

fn eligibility_ring(ctx: &Context, group: &Directory, lane: usize) -> Result<Ring> {
    let ids = group
        .lanes
        .get(lane)
        .ok_or(Error("unknown credential ring"))?;
    let mut ring = vec![];
    for id in ids {
        let o = ctx
            .state
            .view
            .records
            .get(id)
            .ok_or(Error("absent credential"))?;
        let key = o.record().public(Role::Ordinary)?;
        ring.push(Member {
            destination: key + G * offset(group.id, key),
            commitment: o.commitment(),
        });
    }
    ring.try_into().map_err(|_| Error("wrong credential count"))
}

fn message(id: Hash, lane: usize, record: &[u8]) -> Hash {
    hash(b"lab/horizon/credential/v1", &[&id, &[lane as u8], record])
}

pub(super) fn prove(
    ctx: &Context,
    group: &Directory,
    position: usize,
    secret: Scalar,
    record: &[u8],
) -> Result<Vec<u8>> {
    let lane = position / RING_SIZE;
    let slot = position % RING_SIZE;
    let ring = eligibility_ring(ctx, group, lane)?;
    let derived = Zeroizing::new(secret + offset(group.id, group.keys[position]));
    let image = clsag::key_image(*derived);
    let delta = Zeroizing::new(random(&mut OsRng));
    let pseudo = ring[slot].commitment - G * *delta;
    let statement = Statement {
        message: message(group.id, lane, record),
        ring: &ring,
        pseudo,
        image,
    };
    let witness = Witness {
        slot,
        secret: *derived,
        difference: *delta,
    };
    let proof = Bundle::sign(&[statement], &[witness], false, &mut OsRng)?;
    let mut bytes = vec![lane as u8];
    image.encode(&mut bytes);
    pseudo.encode(&mut bytes);
    proof.write(false, &mut bytes);
    require(bytes.len() == BYTES, "wrong proof size")?;
    Ok(bytes)
}

pub(super) fn check(
    ctx: &Context,
    group: &Directory,
    proof: &[u8],
    record: &[u8],
) -> Result<(usize, Compressed)> {
    let mut r = Reader::new(proof);
    let lane = usize::from(u8::decode(&mut r)?);
    let ring = eligibility_ring(ctx, group, lane)?;
    let image = Point::decode(&mut r)?;
    let pseudo = Point::decode(&mut r)?;
    let bundle = Bundle::read(&mut r, 1, false)?;
    require(r.remaining() == 0, "trailing membership data")?;
    let statement = Statement {
        message: message(group.id, lane, record),
        ring: &ring,
        pseudo,
        image,
    };
    bundle.verify(&[statement], false)?;
    Ok((lane, image.compress()))
}

// The other eight columns are independent possible funding rings.
// A directory membership key never enters a renewal input in this test.
pub(super) fn funding_rings(ctx: &Context) -> Result<Vec<References>> {
    let ids = ctx.known.keys().copied().collect::<Vec<_>>();
    require(
        ids.len() == PER_MONTH * RING_SIZE,
        "wrong eligibility history",
    )?;
    let mut rings = vec![];
    for j in SLOTS..PER_MONTH {
        let ring = std::array::from_fn(|m| ids[m * PER_MONTH + j]);
        periods::previous_only(ctx.state.view.at, &[ring])?;
        rings.push(ring);
    }
    Ok(rings)
}

// Generate test holdings before anyone signs. Each simulated wallet
// controls a credential and an independently chosen spendable output.
fn holdings(group: &Directory, wallets: Vec<Holder>) -> Result<Vec<(Holder, Holder)>> {
    if group.mode == Release::Overlap {
        let (credentials, funding): (Vec<_>, Vec<_>) = wallets
            .into_iter()
            .partition(|(id, _)| group.position(*id).is_some());
        require(
            credentials.len() == 64 && funding.len() == 256,
            "wrong assignment pool",
        )?;
        // The archive is shuffled before assignment. No inspection of
        // earlier posts, ring occupancy or subsequent work is involved.
        return Ok(funding.into_iter().zip(credentials).collect());
    }
    let mut credentials = vec![];
    let mut funding = vec![];
    let mut used = [0usize; PER_MONTH - SLOTS];
    for note in wallets {
        if group.position(note.0).is_some() {
            credentials.push(note);
        } else {
            let at = group
                .funding
                .iter()
                .position(|ring| ring.contains(&note.0))
                .ok_or(Error("unassigned old output"))?;
            if used[at] < RING_SIZE / 2 {
                used[at] += 1;
                funding.push(note);
            }
        }
    }
    require(
        used.iter().all(|n| *n == RING_SIZE / 2) && credentials.len() == funding.len(),
        "unequal holding counts",
    )?;
    Ok(funding.into_iter().zip(credentials).collect())
}

#[test]
#[ignore = "one independent old eligibility receipt and one ordinary spend per wallet"]
fn benchmark_separate() -> Result<()> {
    run_case(Release::Separate, SPLITS)
}

#[test]
#[ignore = "independent variable rings with zero or one shared position"]
fn benchmark_lines() -> Result<()> {
    run_case(Release::Overlap, overlap::SPLITS)
}

fn run_case(mode: Release, splits: usize) -> Result<()> {
    let (state, known, wallets) = Archive::monthly_sources(splits, FIRST)?;
    let ctx = Context::new(&state, &known)?;
    let parent = Ledger::genesis(state.strand());
    let group = Directory::read(&ctx, mode)?;
    let mut inbox = vec![];
    let mut expected = 0u64;
    let mut post_us = 0u128;
    for ((id, owner), role) in holdings(&group, wallets)? {
        let start = Instant::now();
        let data = send(&ctx, id, &owner, Some((&role, mode)))?;
        post_us += start.elapsed().as_micros();
        let receipt = state.view.records[&id]
            .open_limited(&owner, state.strand(), Units::new(2, 32)?)
            .ok_or(Error("missing independent receipt"))?;
        expected = expected
            .checked_add(receipt.amount)
            .ok_or(Error("test overflow"))?;
        if inbox.is_empty() {
            let wire = challenge(&ctx).screen(None, &data)?;
            let (proof, payment) = wire.payment[SHARE..].split_at(BYTES);
            let mut record = [payment, wire.proof].concat();
            let (_, image) = check(&ctx, &group, proof, &record)?;
            let role = state.view.records[&role.0]
                .open_limited(&role.1, state.strand(), Units::new(2, 32)?)
                .ok_or(Error("bad test role"))?;
            assert_ne!(image, clsag::key_image(role.secret).compress());
            assert_ne!(image, clsag::key_image(receipt.secret).compress());
            record[0] ^= 1;
            assert!(check(&ctx, &group, proof, &record).is_err());
            assert!(check(&ctx, &group, &proof[1..], &record).is_err());
        }
        inbox.push(data);
        if inbox.len() % 16 == 0 {
            println!("AUXILIARY,{}", inbox.len());
        }
    }
    assert_eq!(inbox.len(), SLOTS * RING_SIZE);
    assert!(receive(&ctx, parent, &inbox[1..], mode).is_err());
    let sent = inbox.iter().map(Vec::len).sum();
    let ready = receive(&ctx, parent, &inbox, mode)?;
    assert_eq!(ready.opening.value, expected);
    if mode == Release::Overlap {
        overlap::report(&group, &inbox, &ctx)?;
    }
    drop(inbox);
    verify_block(&ctx, ready, sent, expected, post_us, mode)
}
