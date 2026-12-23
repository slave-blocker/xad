//! Mask all three components of a settlement opening over their own
//! additive groups. No shared spend keys or coordinator-held pad table.
use super::*;
use sha3::digest::XofReader;

pub(super) struct Participant {
    secret: Zeroizing<Scalar>,
    public: Point,
}

#[derive(Clone, Copy)]
pub(super) struct Enrollment {
    pub key: Point,
    pub possession: Proof,
}

fn purpose(domain: Hash, key: Point) -> Hash {
    hash(b"lab/horizon/enroll/v1", &[&domain, &key.compress()])
}

impl Participant {
    pub fn fresh() -> Self {
        let secret = Zeroizing::new(random(&mut OsRng));
        Self {
            public: G * *secret,
            secret,
        }
    }

    pub fn enroll(&self, domain: Hash) -> Enrollment {
        Enrollment {
            key: self.public,
            possession: Proof::sign_template(
                &purpose(domain, self.public),
                *self.secret,
                &mut OsRng,
            ),
        }
    }

    pub fn claim(&self, id: Hash, domain: Hash) -> Proof {
        Proof::sign_template(&claim_message(id, domain), *self.secret, &mut OsRng)
    }

    // Consume this key once. Retrying the identical batch reuses the message.
    pub fn mask(&self, roster: &Roster, at: usize, hidden: masks::Amount) -> Result<Masked> {
        let n = roster.keys.len();
        require(
            roster.keys.get(at) == Some(&self.public),
            "wrong roster slot",
        )?;
        let mut share = Masked(hidden);
        for distance in 1..=RADIUS {
            let prev = (at + n - distance) % n;
            let next = (at + distance) % n;
            for peer in [prev, next] {
                let shared = Zeroizing::new((roster.keys[peer] * *self.secret).compress());
                let pad = pad(roster.id, at.min(peer), at.max(peer), &shared)?;
                share.combine(&pad, peer > at);
            }
        }
        Ok(share)
    }
}

fn claim_message(id: Hash, domain: Hash) -> Hash {
    hash(b"lab/horizon/slot/v1", &[&domain, &id])
}

impl Enrollment {
    pub fn verify(&self, domain: Hash) -> Result<()> {
        self.possession
            .verify_template(&purpose(domain, self.key), self.key)
    }

    pub fn check_claim(&self, id: Hash, domain: Hash, proof: Proof) -> Result<()> {
        proof.verify_template(&claim_message(id, domain), self.key)
    }
}

impl Encode for Enrollment {
    fn encode(&self, out: &mut Vec<u8>) {
        self.key.encode(out);
        self.possession.encode(out);
    }
}

impl Decode for Enrollment {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            key: Point::decode(r)?,
            possession: Proof::decode(r)?,
        })
    }
}

pub(super) struct Roster {
    pub id: Hash,
    keys: Vec<Point>,
}

impl Roster {
    pub fn new(domain: Hash, members: &[Enrollment]) -> Result<Self> {
        let n = members.len();
        require(SIZES.contains(&n) && n > 2 * RADIUS, "unsupported roster")?;
        let mut seen = BTreeSet::new();
        let mut bytes = vec![];
        let mut keys = vec![];
        for member in members {
            member.verify(domain)?;
            let key = member.key.compress();
            require(seen.insert(key), "duplicate enrollment")?;
            key.encode(&mut bytes);
            keys.push(member.key);
        }
        let id = hash(b"lab/horizon/roster/v1", &[&domain, &bytes]);
        Ok(Self { id, keys })
    }
}

// Rejection sampling. Ordinary pads include zero. Public keys do not.
fn pad(id: Hash, a: usize, b: usize, point: &Compressed) -> Result<Masked> {
    let edge = [(a as u16).to_le_bytes(), (b as u16).to_le_bytes()].concat();
    let fields: [&[u8]; 3] = [&id, &edge, point];
    let mut stream = crate::crypto::stream(b"lab/horizon/pad/v1", &fields);
    let mut buf = Zeroizing::new([0u8; WIDTH]);
    stream.read(&mut buf[..8]);
    let value = u64::from_le_bytes(buf[..8].try_into().unwrap());
    let ordinary = loop {
        stream.read(&mut *buf);
        buf[WIDTH - 1] &= 7;
        if let Ok(v) = Scalar::from_bytes(&*buf) {
            break v;
        }
    };
    let audit = loop {
        stream.read(&mut buf[..32]);
        buf[31] &= 127;
        if let Ok(v) = <Fr as Decode>::from_bytes(&buf[..32]) {
            break v;
        }
    };
    Ok(Masked(masks::Amount {
        value,
        ordinary,
        audit,
    }))
}

pub(super) struct Masked(masks::Amount);

impl Masked {
    // Test only. The relation between the one-time output key, CLSAG
    // image and these shared points needs a joint security argument.
    pub fn all_peers(
        source: Hash,
        keys: &[Point],
        at: usize,
        secret: Scalar,
        hidden: masks::Amount,
    ) -> Result<Self> {
        require(
            directory::supported(keys.len()) && keys.get(at) == Some(&(G * secret)),
            "wrong source key",
        )?;
        let mut share = Self(hidden);
        for (peer, key) in keys.iter().enumerate() {
            if peer == at {
                continue;
            }
            let shared = Zeroizing::new((*key * secret).compress());
            let offset = pad(source, at.min(peer), at.max(peer), &shared)?;
            share.combine(&offset, peer > at);
        }
        Ok(share)
    }

    fn combine(&mut self, other: &Self, positive: bool) {
        let (x, y) = (&mut self.0, &other.0);
        if positive {
            x.value = x.value.wrapping_add(y.value);
            x.ordinary += y.ordinary;
            x.audit += y.audit;
        } else {
            x.value = x.value.wrapping_sub(y.value);
            x.ordinary -= y.ordinary;
            x.audit -= y.audit;
        }
    }

    // The shares use modular addition. A public bound plus both checks
    // on actual signed commitments are mandatory before any pool debit.
    pub fn collect(count: usize, shares: &[Vec<u8>], sum: Hidden) -> Result<masks::Amount> {
        require(
            (SIZES.contains(&count) || directory::supported(count)) && shares.len() == count,
            "incomplete opening",
        )?;
        let mut total = Self(masks::Amount {
            value: 0,
            ordinary: Scalar::ZERO,
            audit: Fr::zero(),
        });
        for bytes in shares {
            total.combine(&Self::from_bytes(bytes)?, true);
        }
        let n = count as u64;
        require(
            (n * CENT..=n * (MINER_SHARE - CENT)).contains(&total.0.value),
            "sum outside certified interval",
        )?;
        require(
            Part::from(&total.0).public().equal(sum),
            "inconsistent masked aggregate",
        )?;
        Ok(total.0)
    }
}

impl Encode for Masked {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.value.encode(out);
        self.0.ordinary.encode(out);
        self.0.audit.encode(out);
    }
}

impl Decode for Masked {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(masks::Amount {
            value: u64::decode(r)?,
            ordinary: Scalar::decode(r)?,
            audit: Fr::decode(r)?,
        }))
    }
}

#[test]
fn sum_requires_all_shares_and_matches_both_commitments() -> Result<()> {
    let domain = [8; 32];
    let people: Vec<_> = (0..50).map(|_| Participant::fresh()).collect();
    let mut enrolled: Vec<_> = people.iter().map(|p| p.enroll(domain)).collect();
    let roster = Roster::new(domain, &enrolled)?;
    assert!(Roster::new([9; 32], &enrolled).is_err());
    enrolled[0] = enrolled[1];
    assert!(Roster::new(domain, &enrolled).is_err());
    let mut sum = Hidden::zero();
    let mut shares = vec![];
    for (i, p) in people.into_iter().enumerate() {
        let x = masks::Amount {
            value: CENT + (i as u64),
            ordinary: random(&mut OsRng),
            audit: scalar(&mut OsRng),
        };
        sum.add(Part::from(&x).public());
        shares.push(p.mask(&roster, i, x)?.bytes());
    }
    assert!(Masked::collect(50, &shares[..49], sum).is_err());
    let total = Masked::collect(50, &shares, sum)?;
    assert_eq!(total.value, 50 * CENT + 1225);
    for at in [0, 8, 60] {
        shares[12][at] ^= 1;
        assert!(Masked::collect(50, &shares, sum).is_err());
        shares[12][at] ^= 1;
    }
    shares[0].push(0);
    assert!(Masked::collect(50, &shares, sum).is_err());
    Ok(())
}
