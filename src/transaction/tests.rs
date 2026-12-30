use super::*;
use crate::output::{Account, Terms};
use crate::protocol::{BLOCKS_PER_MONTH, FIRST_PAYMENT_INDEX, HISTORY_LIMIT, RETAIN};
use rand_core::OsRng;
use std::collections::BTreeMap;

mod privacy;

pub(super) struct Chain {
    pub(super) ages: crate::protocol::SpendAges,
    pub(super) height: u64,
    pub(super) anchor: Hash,
    pub(super) parent: Hash,
    pub(super) difficulty: u64,
    pub(super) scale: DecimalScale,
    pub(super) outputs: BTreeMap<OutputId, Output>,
    pub(super) seats: BTreeMap<OutputId, FerryState>,
    // A sparse test parent has no historical masters. Pin the exact
    // construction and directory instead of accepting arbitrary groups.
    pub(super) construction: Option<(crate::ledger::FerryCertificate, Hash)>,
}

impl View for Chain {
    fn check_construction(
        &self,
        proof: crate::ledger::FerryCertificate,
        _: OutputId,
        directory: Hash,
    ) -> Result<()> {
        require(
            self.construction == Some((proof, directory)),
            "incorrect test construction",
        )
    }

    fn ferry_state(&self, id: OutputId) -> Option<FerryState> {
        self.seats.get(&id).copied()
    }
    fn spend_ages(&self) -> crate::protocol::SpendAges {
        self.ages
    }
    fn strand(&self) -> Strand {
        Strand::new(0).unwrap()
    }
    fn tip(&self) -> Hash {
        self.parent
    }
    fn difficulty(&self) -> Result<u64> {
        Ok(self.difficulty)
    }
    fn period_anchor(&self) -> Hash {
        self.anchor
    }
    fn next_height(&self) -> u64 {
        self.height
    }
    fn next_scale(&self) -> DecimalScale {
        self.scale
    }
    fn record(&self, id: OutputId) -> Option<RingRecord> {
        let output = self.outputs.get(&id)?;
        let mut record = output.record();
        if id.index < FIRST_PAYMENT_INDEX {
            record.credit = Credit::reward(output, 1000);
        }
        Some(record)
    }
    fn retained_output(&self, id: OutputId) -> Option<&Output> {
        self.outputs.get(&id)
    }
    fn spent(&self, _: &Compressed) -> bool {
        false
    }
    fn consumed(&self, _: OutputId) -> bool {
        false
    }
    fn used(&self, _: &Compressed) -> bool {
        false
    }
}

impl Chain {
    pub(super) fn new(height: u64, shortfall: u64, owner: &Account) -> Self {
        let scale = DecimalScale::at_height(height).with_shortfall(shortfall);
        let mut chain = Self {
            ages: Default::default(),
            height,
            anchor: [0; 32],
            parent: [0; 32],
            difficulty: 1,
            scale,
            outputs: BTreeMap::new(),
            seats: BTreeMap::new(),
            construction: None,
        };
        for i in 0..RING_SIZE {
            let at = if height <= RETAIN {
                1
            } else {
                previous_period(height - 1) + 1 + i as u64 * BLOCKS_PER_MONTH
            };
            let id = OutputId {
                height: at,
                index: if height <= RETAIN { i as u32 } else { 0 },
            };
            let reward = Output::reward(
                owner.address(),
                chain.strand(),
                1000,
                DecimalScale::at_height(at),
                &mut OsRng,
            )
            .unwrap();
            reward.check_reward(1000).unwrap();
            chain.outputs.insert(id, reward);
        }
        chain
    }

    pub(super) fn spend(&self, owner: &Account, id: OutputId, action: Action, role: Role) -> Spend {
        let opening = self.outputs[&id].open(owner, self.strand(), role).unwrap();
        Spend {
            id,
            action,
            opening,
        }
    }

    pub(super) fn pay(&self, spends: &[Spend], mut payments: Vec<Payment>) -> Transaction {
        let index: Vec<_> = self
            .outputs
            .keys()
            .filter(|id| self.outputs[id].terms().is_none())
            .copied()
            .collect();
        let tx = build(self, &index, spends, &mut payments, 1, &mut OsRng).unwrap();
        let wire = tx.bytes();
        let tx = Transaction::from_bytes(&wire).unwrap();
        assert_eq!(wire, tx.bytes());
        tx.verify(self).unwrap();
        tx
    }
}

pub(crate) fn closing_payment() -> Transaction {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(crate::protocol::MAX_HEIGHT, 0, &owner);
    let id = *chain.outputs.keys().next().unwrap();
    let spend = chain.spend(&owner, id, Action::Ordinary, Role::Ordinary);
    chain.pay(&[spend], vec![Payment::ordinary(owner.address(), 999)])
}

fn check_unpadded(tx: &Transaction) {
    let mut statement = Vec::new();
    tx.encode_statement(&mut statement);
    assert_eq!(
        statement.len(),
        tx.core.bytes().len() + tx.projection.bytes().len()
    );
}

#[test]
fn sender_work_is_signed_and_cannot_be_upgraded() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(61, 0, &owner);
    let index: Vec<_> = chain.outputs.keys().copied().collect();
    let spend = chain.spend(&owner, index[0], Action::Ordinary, Role::Ordinary);
    let level = WorkLevel::new(2)?;
    let tx = build_with_work(
        &chain,
        &index,
        &[spend],
        &mut [Payment::ordinary(owner.address(), 975)],
        25,
        level,
        &mut OsRng,
    )?;
    let tx = Transaction::from_bytes(&tx.bytes())?;
    assert_eq!(tx.work_level(), level);
    assert_eq!(tx.fee(), 25);
    tx.verify(&chain)?;

    for version in (11..=15).filter(|v| *v != VERSION) {
        let mut legacy = tx.bytes();
        legacy[0] = version;
        assert!(Transaction::from_bytes(&legacy).is_err());
    }
    for fee in [0, crate::amount::CAPACITY, u64::MAX] {
        let mut wrong = tx.clone();
        wrong.core.fee = fee;
        assert!(Transaction::from_bytes(&wrong.bytes()).is_err());
        assert!(wrong.verify(&chain).is_err());
    }
    let mut invalid = tx.clone();
    for counter in 0..=u8::MAX {
        invalid.core.stamp = Stamp::from_bits((1 << 28) | u32::from(counter))?;
        if invalid.check_sender_work().is_err() {
            break;
        }
    }
    assert_eq!(
        invalid.verify(&chain).err(),
        Some(Error("invalid sender work"))
    );

    // Even a freshly solved, valid higher level changes the CLSAG message.
    let mut upgraded = tx.clone();
    upgraded.core.stamp = Stamp::solve(&tx.core, &tx.projection, WorkLevel::new(3)?)?;
    upgraded.check_sender_work()?;
    assert!(upgraded.verify(&chain).is_err());
    Ok(())
}

#[test]
fn payment_and_swap_settlement() {
    let owner = Account::generate(&mut OsRng);
    let buyer = Account::generate(&mut OsRng);
    let mut chain = Chain::new(61, 0, &owner);
    let id = *chain.outputs.keys().next().unwrap();
    let preimage = [7; 32];
    let terms = Terms {
        condition: hash(b"swap/condition", &[&preimage]),
        refund_at: 100,
    };
    let spend = chain.spend(&owner, id, Action::Ordinary, Role::Ordinary);
    let tx = chain.pay(
        &[spend],
        vec![
            Payment::ordinary(owner.address(), 599),
            Payment {
                recipient: buyer.address(),
                amount: 400,
                swap: Some((terms, owner.address())),
            },
        ],
    );
    assert_eq!(tx.migration(), 0);
    assert_eq!(tx.core.stamp.bits(), 0);
    check_unpadded(&tx);
    let mut rebid = tx.clone();
    rebid.core.fee = 10;
    assert!(rebid.verify(&chain).is_err());
    let mut wire = tx.bytes();
    assert_eq!(wire[0], VERSION);
    wire[0] = 6;
    assert!(Transaction::from_bytes(&wire).is_err());
    let mut bad = tx.clone();
    bad.core.inputs[0].pseudo += *H;
    assert!(bad.verify(&chain).is_err());
    let mut bad = tx.clone();
    bad.auth.clear();
    assert_eq!(
        bad.verify(&chain).err(),
        Some(Error("wrong signature count"))
    );
    let output = tx.outputs().iter().find(|o| o.terms().is_some()).unwrap();
    let lock = OutputId {
        height: 61,
        index: FIRST_PAYMENT_INDEX,
    };
    chain.outputs.insert(lock, output.clone());
    for (at, account, action, role) in [
        (71, &buyer, Action::Claim(lock, preimage), Role::Claim),
        (terms.refund_at, &owner, Action::Refund(lock), Role::Refund),
    ] {
        chain.height = at;
        let spend = chain.spend(account, lock, action, role);
        let mask = spend.opening.mask;
        let tx = chain.pay(&[spend], vec![Payment::ordinary(account.address(), 399)]);
        check_unpadded(&tx);
        assert_eq!(tx.core.inputs[0].action.lock(), Some(lock));
        assert_eq!(tx.possible_sources(0), &[lock]);
        assert_eq!(tx.conservation_bytes(), by_version(4_960, 4_580));
        assert_eq!(
            tx.bytes().len(),
            if role == Role::Claim {
                by_version(7_480, 7_100)
            } else {
                by_version(7_448, 7_068)
            }
        );
        let mut unknown = tx.bytes();
        // Header, then the complete ranked ring, then the action.
        unknown[49 + references::BYTES] = 0x30;
        assert_eq!(
            Transaction::from_bytes(&unknown).err(),
            Some(Error("invalid spend action"))
        );
        let received = tx.outputs()[0]
            .open(account, chain.strand(), Role::Ordinary)
            .unwrap();
        assert_eq!(received.amount, 399);
        check_swap_balance(&mut chain, lock, mask, &tx);
    }
}

fn check_swap_balance(chain: &mut Chain, lock: OutputId, mask: Scalar, tx: &Transaction) {
    use bls12_381::G2Projective;
    use fail_stop::funding::Binding;
    // Keep the signed transaction, Curve41417 commitment and range proof
    // intact. Only the independent amount in the parent changes.
    for amount in [399, 401] {
        let binding = Binding::normalized(amount, mask);
        chain.outputs.get_mut(&lock).unwrap().binding = Some(Box::new(binding));
        assert_eq!(
            tx.verify(chain).err(),
            Some(Error("invalid proof equation"))
        );
    }
    chain.outputs.get_mut(&lock).unwrap().binding = Some(Box::new(Binding::normalized(400, mask)));
    let proof = &tx.core.proofs[0].funding;
    let bytes = compact::packed::unpack(tx).unwrap();
    let range = &bytes[..bytes.len() - 96];
    let incomplete = compact::packed::pack(range).unwrap();
    assert!(compact::verify(chain, tx, &incomplete).is_err());
    let point = G2Projective::from_bytes(&bytes[range.len()..]).unwrap();
    let mut altered = range.to_vec();
    (point + G2Projective::generator()).encode(&mut altered);
    let altered = compact::packed::pack(&altered).unwrap();
    assert!(compact::verify(chain, tx, &altered).is_err());
    let mut extra = bytes;
    point.encode(&mut extra);
    let extra = compact::packed::pack(&extra).unwrap();
    assert_eq!(
        compact::verify(chain, tx, &extra).err(),
        Some(Error("wrong packed proof length"))
    );
    let mut changed_fee = tx.clone();
    changed_fee.core.fee += 1;
    assert!(compact::verify(chain, &changed_fee, proof).is_err());
    tx.verify(chain).unwrap();
}

#[test]
fn swaps_cannot_move_a_lock_across_the_horizon() {
    let seller = Account::generate(&mut OsRng);
    let buyer = Account::generate(&mut OsRng);
    let mut chain = Chain::new(HISTORY_LIMIT + 1, 0, &seller);
    let lock = OutputId {
        height: HISTORY_LIMIT - 20,
        index: FIRST_PAYMENT_INDEX,
    };
    let preimage = [4; 32];
    let terms = Terms {
        condition: hash(b"swap/condition", &[&preimage]),
        refund_at: HISTORY_LIMIT + 50,
    };
    let (deposit, _) = Payment {
        recipient: buyer.address(),
        amount: 400,
        swap: Some((terms, seller.address())),
    }
    .seal(
        chain.strand(),
        DecimalScale::at_height(lock.height),
        &mut OsRng,
    )
    .unwrap();
    assert!(deposit.check_window(lock.height).is_err());
    chain.outputs.insert(lock, deposit);
    for (account, action, role) in [
        (&buyer, Action::Claim(lock, preimage), Role::Claim),
        (&seller, Action::Refund(lock), Role::Refund),
    ] {
        if role == Role::Refund {
            chain.height = terms.refund_at;
        }
        let spend = chain.spend(account, lock, action, role);
        let mut payments = [Payment::ordinary(account.address(), 399)];
        assert_eq!(
            build(&chain, &[], &[spend], &mut payments, 1, &mut OsRng).err(),
            Some(Error("older inputs require a renewal"))
        );
    }
}

#[test]
fn payment_rules_stay_separate_from_one_month_renewal_rings() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let mut chain = Chain::new(61, 0, &owner);
    let ring: References = std::array::from_fn(|i| OutputId {
        height: 1,
        index: i as u32,
    });
    let member = Projection::Member([3; 32]);
    chain.height = RETAIN;
    for payment in [Projection::Current, Projection::Registration(Vec::new())] {
        assert_eq!(
            payment.check_rings(&chain, [&ring]),
            Err(Error("two ring members in one month"))
        );
    }
    assert!(member.check_rings(&chain, [&ring]).is_err());
    chain.height = RETAIN + 1;
    chain.scale = DecimalScale::at_height(chain.height);
    member.check_rings(&chain, [&ring])?;
    let mut mixed = ring;
    mixed[RING_SIZE - 1].height = RETAIN + 1;
    chain.height += crate::protocol::REWARD_AGE;
    assert_eq!(
        member.check_rings(&chain, [&mixed]),
        Err(Error("ring crosses an expiry period"))
    );
    chain
        .seats
        .extend(ring.map(|id| (id, FerryState::Registered)));
    let spend = chain.spend(&owner, ring[0], Action::Ordinary, Role::Ordinary);
    let net = spend.units(chain.scale)? - RENEWAL_FEE;
    let (output, mask) =
        Payment::ordinary(owner.address(), net).seal(chain.strand(), chain.scale, &mut OsRng)?;
    let tx = finish(
        &chain,
        &[spend],
        &[ring],
        vec![output],
        Zeroizing::new(vec![(net, mask)]),
        Mode::Member {
            directory: [3; 32],
            commitment: [4; 32],
        },
        RENEWAL_FEE,
        WorkLevel::default(),
        &mut OsRng,
    )?;
    let tx = Transaction::from_bytes(&tx.bytes())?;
    tx.verify_payment(&chain)?;
    check_unpadded(&tx);
    assert_eq!(tx.verify(&chain).err(), Some(Error("incomplete renewal")));
    Ok(())
}

#[test]
fn old_reward_requires_an_explicit_renewal_even_after_a_reduction() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let mut chain = Chain::new(HISTORY_LIMIT + 1, 100, &owner);
    let id = *chain.outputs.keys().next().unwrap();
    let old = chain.spend(&owner, id, Action::Ordinary, Role::Ordinary);
    let ring: References = chain
        .outputs
        .keys()
        .copied()
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let net = old.units(chain.scale)? - RENEWAL_FEE;
    let payment = Payment::ordinary(owner.address(), net);
    assert_eq!(
        build(
            &chain,
            &ring,
            std::slice::from_ref(&old),
            &mut [payment],
            RENEWAL_FEE,
            &mut OsRng
        )
        .err(),
        Some(Error("older inputs require a renewal"))
    );
    assert_eq!(old.units(chain.scale)?, 999);
    // A confirmed ring still cannot be settled as an individual member.
    chain
        .seats
        .extend(ring.map(|id| (id, FerryState::Registered)));
    let (output, mask) = payment.seal(chain.strand(), chain.scale, &mut OsRng)?;
    let tx = finish(
        &chain,
        &[old],
        &[ring],
        vec![output],
        Zeroizing::new(vec![(net, mask)]),
        Mode::Member {
            directory: [7; 32],
            commitment: [3; 32],
        },
        RENEWAL_FEE,
        WorkLevel::default(),
        &mut OsRng,
    )?;
    let tx = Transaction::from_bytes(&tx.bytes())?;
    tx.verify_payment(&chain)?;
    assert_eq!(tx.verify(&chain).err(), Some(Error("incomplete renewal")));
    assert!(Projection::from_bytes(&[1]).is_err());
    // Simulate inclusion as one member of a verified batch.
    let current_id = OutputId {
        height: chain.height,
        index: FIRST_PAYMENT_INDEX,
    };
    chain.outputs.insert(current_id, tx.outputs()[0].clone());
    chain.height += 10;
    // The old ring is still eligible. Its members cannot fill a new ring.
    let index = chain.outputs.keys().copied().collect::<Vec<_>>();
    assert!(select::rings(&index, &[current_id], chain.height, &mut OsRng).is_err());
    for i in 1..RING_SIZE {
        let (decoy, _) = Payment::ordinary(owner.address(), net).seal(
            chain.strand(),
            chain.scale,
            &mut OsRng,
        )?;
        chain.outputs.insert(
            OutputId {
                index: FIRST_PAYMENT_INDEX + i as u32,
                ..current_id
            },
            decoy,
        );
    }
    let current = chain.spend(&owner, current_id, Action::Ordinary, Role::Ordinary);
    let second = chain.pay(
        &[current],
        vec![Payment::ordinary(owner.address(), net - PAYMENT_FEE)],
    );
    assert_eq!(second.migration(), 0);
    assert!(
        second
            .references()
            .all(|member| member.height > HISTORY_LIMIT)
    );
    let mut mixed = tx.clone();
    mixed.projection = Projection::Current;
    mixed.core.inputs.push(second.core.inputs[0].clone());
    mixed.auth.push(second.auth[0].clone());
    assert_eq!(
        mixed.effects(&chain).err(),
        Some(Error("transaction crosses expiry periods"))
    );
    Ok(())
}

#[test]
fn multi_input_payment_and_change() {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(61, 0, &owner);
    let spends: Vec<_> = chain
        .outputs
        .keys()
        .take(2)
        .map(|&id| chain.spend(&owner, id, Action::Ordinary, Role::Ordinary))
        .collect();
    let tx = chain.pay(
        &spends,
        vec![
            Payment::ordinary(owner.address(), 700),
            Payment::ordinary(owner.address(), 1299),
        ],
    );
    assert!(tx.outputs().iter().all(|o| o.binding.is_some()));
    assert!(tx.outputs()[0].first_split);
    assert!(!tx.outputs()[1].first_split);
    for i in 0..2 {
        let mut bad = tx.clone();
        bad.core.outputs[i].first_split = !bad.core.outputs[i].first_split;
        assert_eq!(
            Transaction::from_bytes(&bad.bytes()).err(),
            Some(Error("wrong credit split marker"))
        );
        assert_eq!(
            compact::verify(&chain, &bad, &tx.core.proofs[0].funding),
            Err(Error("wrong credit split marker"))
        );
    }
    let mut broken = tx.clone();
    broken.core.proofs[0].funding = FundingProof::from_bytes(&[1]).unwrap();
    assert!(broken.verify(&chain).is_err());
    let mut wrong = tx.clone();
    wrong.core.outputs[0].binding = tx.core.outputs[1].binding.clone();
    assert!(compact::verify(&chain, &wrong, &tx.core.proofs[0].funding).is_err());
    let mut bad = tx.clone();
    bad.core.inputs[1].serial = tx.core.inputs[0].serial;
    assert_eq!(bad.effects(&chain).err(), Some(Error("spent debit serial")));
    let mut bad = tx.clone();
    bad.core.inputs[1].image = tx.core.inputs[0].image;
    assert_eq!(bad.verify(&chain).err(), Some(Error("spent key image")));
    let mut bad = tx.clone();
    bad.core.fee += 1;
    assert!(bad.verify(&chain).is_err());
}

#[test]
fn explicit_payment_dimensions_and_single_period() {
    for n in 0..=MAX_INPUTS + 1 {
        for m in 0..=MAX_OUTPUTS + 1 {
            let payment = (1..=2).contains(&n) && (1..=2).contains(&m);
            assert_eq!(Projection::Current.check_counts(n, m).is_ok(), payment);
            assert_eq!(
                Projection::Member([0; 32]).check_counts(n, m).is_ok(),
                (n, m) == (1, 1)
            );
        }
    }
}

#[test]
fn a_new_period_cannot_reclassify_a_pending_payment() {
    let owner = Account::generate(&mut OsRng);
    let mut chain = Chain::new(61, 0, &owner);
    let source = *chain.outputs.keys().next().unwrap();
    let spend = chain.spend(&owner, source, Action::Ordinary, Role::Ordinary);
    let tx = chain.pay(&[spend], vec![Payment::ordinary(owner.address(), 999)]);
    chain.height = RETAIN + 1;
    assert!(tx.verify(&chain).is_err());
    let mut relabeled = tx;
    relabeled.core.boundary = RETAIN;
    assert!(relabeled.check_period().is_err());
    assert!(Transaction::from_bytes(&relabeled.bytes()).is_err());
    assert!(relabeled.verify(&chain).is_err());
}
