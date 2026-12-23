//! One work-linked chain per candidate strand. Its root is fixed before
//! the RandomX attempt, with a three-sibling proof for the chosen strand.
use super::*;

fn target(parent: Hash, row: Hash, nonce: u32) -> Hash {
    hash(
        b"lab/horizon/link/v1",
        &[&parent, &row, &nonce.to_le_bytes()],
    )
}

fn meets(value: Hash) -> bool {
    value[0].leading_zeros() >= u32::from(LINK_BITS)
}

pub(super) fn link(start: Hash, rows: &[Hash]) -> Result<(Vec<u8>, Hash)> {
    let mut parent = start;
    let mut bytes = vec![];
    for &row in rows {
        let nonce = (0..(128u32 << LINK_BITS))
            .find(|&n| meets(target(parent, row, n)))
            .ok_or(Error("bounded link work exhausted"))?;
        nonce.encode(&mut bytes);
        parent = target(parent, row, nonce);
    }
    Ok((bytes, parent))
}

pub(super) fn check_links(start: Hash, rows: &[Hash], bytes: &[u8]) -> Result<Hash> {
    let mut parent = start;
    let mut r = Reader::new(bytes);
    for &row in rows {
        parent = target(parent, row, u32::decode(&mut r)?);
        require(meets(parent), "bad link")?;
    }
    require(r.remaining() == 0, "extra links")?;
    Ok(parent)
}

fn join(left: Hash, right: Hash) -> Hash {
    hash(b"lab/horizon/node/v1", &[&left, &right])
}

fn path(mut leaves: [Hash; 8], mut position: usize) -> [Hash; 3] {
    let mut siblings = [[0; 32]; 3];
    for (level, sibling) in siblings.iter_mut().enumerate() {
        *sibling = leaves[position ^ 1];
        for i in 0..(4 >> level) {
            leaves[i] = join(leaves[2 * i], leaves[2 * i + 1]);
        }
        position >>= 1;
    }
    siblings
}

fn root(mut leaf: Hash, mut position: usize, siblings: &[Hash; 3]) -> Hash {
    for &sibling in siblings {
        leaf = if position & 1 == 0 {
            join(leaf, sibling)
        } else {
            join(sibling, leaf)
        };
        position >>= 1;
    }
    leaf
}

struct BoundWork<'a, W> {
    root: Hash,
    engine: &'a mut W,
}

impl<W: VerifyWork> VerifyWork for BoundWork<'_, W> {
    fn digest(&mut self, seed: Option<Hash>, ticket: &[u8]) -> Hash {
        let preimage = hash(b"lab/horizon/ticket/v1", &[ticket, &self.root]);
        self.engine.digest(seed, &preimage)
    }
}

#[derive(Clone)]
pub(super) struct BoundTicket {
    ticket: Ticket,
    siblings: [Hash; 3],
}

pub(super) struct Winner {
    pub ticket: BoundTicket,
    secret: Zeroizing<Scalar>,
}

impl Winner {
    pub fn sign(&self, message: Hash) -> Proof {
        Proof::sign_ticket(&message, *self.secret, &mut OsRng)
    }
}

impl BoundTicket {
    // All eight candidate leaves are fixed on entry. Only the selected
    // branch is retained. The test stops on the requested strand.
    pub fn sample(
        tips: Tips,
        leaves: [Hash; 8],
        strand: Strand,
        vm: &mut impl VerifyWork,
    ) -> Result<(Winner, u64)> {
        let siblings = path(leaves, strand.index());
        let secret = Zeroizing::new(random(&mut OsRng));
        let mut bytes = tips.concat();
        (G * *secret).encode(&mut bytes);
        for nonce in 0u64..512 {
            let mut raw = bytes.clone();
            nonce.encode(&mut raw);
            let ticket = Self {
                ticket: Ticket::from_bytes(&raw)?,
                siblings,
            };
            if ticket
                .check(strand, tips[strand.index()], leaves[strand.index()], vm)
                .is_ok()
            {
                return Ok((Winner { ticket, secret }, nonce + 1));
            }
        }
        Err(Error("bounded ticket sample exhausted"))
    }

    pub fn check(
        &self,
        strand: Strand,
        parent: Hash,
        leaf: Hash,
        vm: &mut impl VerifyWork,
    ) -> Result<Hash> {
        let root = root(leaf, strand.index(), &self.siblings);
        // Synthetic parents and difficulty one. A 3-bit selection is
        // still enforced. There is no network or production mining.
        self.ticket
            .verify(strand, parent, 1, None, &mut BoundWork { root, engine: vm })?;
        Ok(hash(b"lab/horizon/solved/v1", &[&self.bytes(), &root]))
    }

    pub fn verify(&self, message: Hash, proof: Proof) -> Result<()> {
        self.ticket.verify_signature(&message, &proof)
    }
}

impl Encode for BoundTicket {
    fn encode(&self, out: &mut Vec<u8>) {
        self.ticket.encode(out);
        for h in self.siblings {
            h.encode(out);
        }
    }
}

impl Decode for BoundTicket {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            ticket: Ticket::decode(r)?,
            siblings: [r.array()?, r.array()?, r.array()?],
        })
    }
}

#[test]
fn each_position_rebuilds_the_same_root() {
    let leaves = std::array::from_fn(|i| [i as u8; 32]);
    let expected = root(leaves[0], 0, &path(leaves, 0));
    for (i, &leaf) in leaves.iter().enumerate() {
        let proof = path(leaves, i);
        assert_eq!(root(leaf, i, &proof), expected);
        assert_ne!(root([99; 32], i, &proof), expected);
    }
}

#[test]
fn links_cover_the_order_and_all_nonces() -> Result<()> {
    let rows = [[1; 32], [2; 32], [3; 32]];
    let (bytes, tip) = link([0; 32], &rows)?;
    assert_eq!(check_links([0; 32], &rows, &bytes)?, tip);
    let mut changed = rows;
    changed.swap(0, 1);
    assert_ne!(check_links([0; 32], &changed, &bytes), Ok(tip));
    assert_ne!(check_links([9; 32], &rows, &bytes), Ok(tip));
    assert!(check_links([0; 32], &rows, &bytes[..11]).is_err());
    assert!(check_links([0; 32], &rows[..2], &bytes).is_err());
    Ok(())
}

#[test]
fn the_same_input_binds_work_to_all_eight_leaves() -> Result<()> {
    // Capture the engine input directly. Distinct challenges may both meet
    // a low target. Comparing pass/fail alone would be a flaky binding test.
    #[derive(Default)]
    struct Capture {
        seen: Vec<u8>,
    }
    impl VerifyWork for Capture {
        fn digest(&mut self, _: Option<Hash>, bytes: &[u8]) -> Hash {
            self.seen = bytes.to_vec();
            [0; 32]
        }
    }
    let tips = Strand::all().map(Ledger::genesis);
    let leaves = std::array::from_fn(|i| [i as u8; 32]);
    let strand = Strand::new(0)?;
    let mut vm = Capture::default();
    let (winner, _) = BoundTicket::sample(tips, leaves, strand, &mut vm)?;
    let initial = vm.seen.clone();
    let original = winner.ticket.check(strand, tips[0], leaves[0], &mut vm)?;
    for at in 0..8 {
        let mut updated = leaves;
        updated[at][0] ^= 1;
        let mut ticket = winner.ticket.clone();
        ticket.siblings = path(updated, 0);
        let fresh = ticket.check(strand, tips[0], updated[0], &mut vm)?;
        assert_ne!(vm.seen, initial);
        assert_ne!(fresh, original);
    }
    let raw = winner.ticket.bytes();
    assert_eq!(raw.len(), 412);
    assert!(BoundTicket::from_bytes(&raw[..411]).is_err());
    assert!(
        winner
            .ticket
            .check(Strand::new(1)?, tips[1], leaves[1], &mut vm)
            .is_err()
    );
    Ok(())
}
