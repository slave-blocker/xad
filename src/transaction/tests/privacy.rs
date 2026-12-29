use super::*;
use crate::amount::CAPACITY;
use crate::protocol::ATOMS_PER_XAD;

// Assemble the expected statement independently of the padding encoder.
// The signed prefix ends immediately before the first CLSAG.
fn check_padding(tx: &Transaction, total: usize, padding: usize) {
    let mut statement = tx.core.bytes();
    tx.projection.encode(&mut statement);
    statement.resize(statement.len() + padding, 0);
    let wire = tx.bytes();
    assert_eq!(wire.len(), total);
    assert!(wire.starts_with(&statement));
    assert_eq!(wire.len() - statement.len(), 1_000 * tx.core.inputs.len());
    assert_eq!(tx.message(), hash(b"transaction/statement", &[&statement]));
}

#[test]
fn ordinary_padding_is_mandatory_zero_and_signed() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(61, 0, &owner);
    let id = *chain.outputs.keys().next().unwrap();
    let spend = chain.spend(&owner, id, Action::Ordinary, Role::Ordinary);
    let tx = chain.pay(&[spend], vec![Payment::ordinary(owner.address(), 999)]);
    check_padding(&tx, 11_395, 120);
    let wire = tx.bytes();
    let start = tx.core.bytes().len() + tx.projection.bytes().len();
    let end = start + 120;
    for offset in [start, end - 1] {
        let mut changed = wire.clone();
        changed[offset] = 1;
        assert_eq!(
            Transaction::from_bytes(&changed).err(),
            Some(Error("nonzero payment padding"))
        );
    }
    let mut short = wire.clone();
    short.remove(start);
    assert!(Transaction::from_bytes(&short).is_err());
    let mut long = wire.clone();
    long.insert(start, 0);
    assert!(Transaction::from_bytes(&long).is_err());

    let input = &tx.core.inputs[0];
    let ring = input.ring(&chain)?;
    let unpadded = hash(b"transaction/statement", &[&wire[..start]]);
    assert!(
        input
            .statement(&ring, unpadded)
            .verify(&tx.auth[0].clsag)
            .is_err()
    );

    // Two payments can be adjacent in a slave, without length prefixes.
    let mut stream = wire.clone();
    tx.encode(&mut stream);
    let mut reader = Reader::new(&stream);
    for _ in 0..2 {
        assert_eq!(Transaction::decode(&mut reader)?.bytes(), wire);
    }
    assert_eq!(reader.remaining(), 0);

    // At height 61 all 120 spare bytes are already zero. A shorter proof
    // cannot expand that allowance, and an oversized proof cannot spill
    // into the authorizations.
    let proof = tx.core.proofs[0].funding.as_bytes();
    for (length, error) in [
        (proof.len() - 1, "undersized payment statement"),
        (proof.len() + 121, "oversized payment statement"),
    ] {
        let mut malformed = tx.clone();
        let mut bytes = proof.to_vec();
        bytes.resize(length, 0);
        malformed.core.proofs[0].funding = FundingProof::from_bytes(&bytes)?;
        assert_eq!(
            Transaction::from_bytes(&malformed.bytes()).err(),
            Some(Error(error))
        );
    }
    Ok(())
}

#[test]
fn all_plain_sizes_survive_longer_rings_and_a_scale_reduction() {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(crate::protocol::MAX_HEIGHT, 100, &owner);
    let spends: Vec<_> = chain
        .outputs
        .keys()
        .take(2)
        .map(|&id| chain.spend(&owner, id, Action::Ordinary, Role::Ordinary))
        .collect();
    // Each of the 16 monthly heights uses three bytes and each index one.
    // Compared with height 61, that spends 32 more bytes per ring and
    // another eight for the strand-wide reduction.
    for (inputs, outputs, total, padding) in [
        (1, 1, 11_395, 80),
        (1, 2, 16_240, 80),
        (2, 1, 15_572, 160),
        (2, 2, 20_417, 160),
    ] {
        let value = inputs as u64 * 1_000 - PAYMENT_FEE;
        let pay = |amount| Payment::ordinary(owner.address(), amount);
        let payments = if outputs == 1 {
            vec![pay(value)]
        } else {
            vec![pay(value - 1), pay(1)]
        };
        let tx = chain.pay(&spends[..inputs], payments);
        check_padding(&tx, total, padding);
    }
}

#[test]
fn split_marker_round_trips_without_amount_fields() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let strand = Strand::new(0)?;
    let scale = DecimalScale::default();
    let (mut output, _) =
        Payment::ordinary(owner.address(), CAPACITY).seal(strand, scale, &mut OsRng)?;
    let mut plain = Vec::new();
    output.write_payment(&mut plain);
    output.first_split = true;
    let mut marked = Vec::new();
    output.write_payment(&mut marked);
    assert_eq!(marked.len(), 325);
    assert_eq!(marked.len(), plain.len());
    // The single position bit is part of the existing type byte.
    plain[3 * WIDTH + 24] |= 0x80;
    assert_eq!(plain, marked);
    let copy = Output::read_payment(&mut Reader::new(&marked), scale)?;
    assert!(copy.first_split);
    assert_eq!(
        copy.open(&owner, strand, Role::Ordinary).unwrap().amount,
        CAPACITY
    );
    let stored = Output::from_bytes(&output.bytes())?;
    assert!(stored.first_split);
    let record = stored.record();
    let mut wire = record.bytes();
    // Two Curve41417 points, record tag, debit key, binding and marker.
    assert_eq!(wire.len(), 2 * WIDTH + 1 + 48 + 96 + 1);
    assert!(RingRecord::from_bytes(&wire)? == record);
    assert!(record.credit.unwrap().first_split());
    *wire.last_mut().unwrap() = 2;
    assert!(RingRecord::from_bytes(&wire).is_err());
    wire[2 * WIDTH] = 2;
    *wire.last_mut().unwrap() = 1;
    assert!(RingRecord::from_bytes(&wire).is_err());
    Ok(())
}

// Use a sparse month-eight parent with two different, equally encoded
// rings. The example amounts require different funding even at the same fee.
#[test]
fn private_splits_use_the_same_proof_size_across_rings() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let recipient = Account::generate(&mut OsRng);
    let height = 7 * BLOCKS_PER_MONTH + 100;
    let mut chain = Chain::new(height, 0, &owner);
    let fee = 2;
    for (at, amount, change) in [
        (height - 90, 1_000 * ATOMS_PER_XAD, ATOMS_PER_XAD),
        (height - 70, ATOMS_PER_XAD, 1),
    ] {
        let total = amount + change + fee;
        let index: References = std::array::from_fn(|i| OutputId {
            height: at,
            index: FIRST_PAYMENT_INDEX + i as u32,
        });
        for (i, &id) in index.iter().enumerate() {
            let value = match i {
                0 => total / 2,
                1 => total - total / 2,
                _ => 100 + i as u64,
            };
            let (output, _) = Payment::ordinary(owner.address(), value).seal(
                chain.strand(),
                chain.scale,
                &mut OsRng,
            )?;
            chain.outputs.insert(id, output);
        }
        let spends = [index[0], index[1]]
            .map(|id| chain.spend(&owner, id, Action::Ordinary, Role::Ordinary));
        let tx = build(
            &chain,
            &index,
            &spends,
            &mut [
                Payment::ordinary(recipient.address(), amount),
                Payment::ordinary(owner.address(), change),
            ],
            fee,
            &mut OsRng,
        )?;
        let wire = tx.bytes();
        let decoded = Transaction::from_bytes(&wire)?;
        decoded.verify(&chain)?;
        assert_eq!(decoded.bytes(), wire);
        assert_eq!(decoded.conservation_bytes(), 16_080);
        // The extra 18 bytes per ring reduce the padding by 36 bytes.
        check_padding(&decoded, 20_417, 196);
        assert!(decoded.rings().all(|ring| ring == &index));
        for (account, expected) in [(&recipient, amount), (&owner, change)] {
            let received: Vec<_> = decoded
                .outputs()
                .iter()
                .filter_map(|o| o.open(account, chain.strand(), Role::Ordinary))
                .map(|opening| opening.amount)
                .collect();
            assert_eq!(received, [expected]);
        }
    }
    Ok(())
}

#[test]
fn single_credit_has_a_mandatory_full_range_proof() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(61, 0, &owner);
    let id = *chain.outputs.keys().next().unwrap();
    let spend = chain.spend(&owner, id, Action::Ordinary, Role::Ordinary);
    let tx = chain.pay(&[spend], vec![Payment::ordinary(owner.address(), 999)]);
    let proof = tx.core.proofs[0].funding.as_bytes();
    assert_eq!(proof.len(), 8_784);
    // The old reward-only path would have stopped after the selector.
    for len in [3_888, proof.len() - 1] {
        let partial = FundingProof::from_bytes(&proof[..len])?;
        assert!(compact::verify(&chain, &tx, &partial).is_err());
    }
    let mut padded = proof.to_vec();
    padded.push(0);
    let extra = FundingProof::from_bytes(&padded)?;
    assert_eq!(
        compact::verify(&chain, &tx, &extra),
        Err(Error("trailing compact proof"))
    );
    Ok(())
}

#[test]
fn credit_range_is_checked_before_proving() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(61, 0, &owner);
    let ring: References = std::array::from_fn(|i| OutputId {
        height: 1,
        index: i as u32,
    });
    let spend = chain.spend(&owner, ring[0], Action::Ordinary, Role::Ordinary);
    for value in [0, CAPACITY + 1, u64::MAX] {
        let (output, mask) = Payment::ordinary(owner.address(), value).seal(
            chain.strand(),
            chain.scale,
            &mut OsRng,
        )?;
        let result = compact::prove(
            &chain,
            std::slice::from_ref(&spend),
            &[ring],
            &mut [output],
            &[(value, mask)],
            PAYMENT_FEE,
            &mut OsRng,
        );
        assert_eq!(result.err(), Some(Error("payment outside credit range")));
    }
    Ok(())
}
