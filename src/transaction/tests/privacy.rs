use super::*;
use crate::amount::{CAPACITY, RESERVE};
use crate::protocol::ATOMS_PER_XAD;

// Inputs, outputs, v12 signed bytes, signed bytes, uncompressed proof bytes.
const SIZES: [(usize, usize, usize, usize, usize); 4] = [
    (
        1,
        1,
        11_395,
        by_version(11_224, 10_414),
        by_version(8_784, 7_968),
    ),
    (
        1,
        2,
        16_240,
        by_version(16_039, 14_658),
        by_version(13_200, 11_808),
    ),
    (
        2,
        1,
        15_572,
        by_version(15_287, 14_477),
        by_version(11_664, 10_848),
    ),
    (
        2,
        2,
        20_417,
        by_version(20_103, 18_720),
        by_version(16_080, 14_688),
    ),
];

// Assemble the signed prefix independently of the transaction encoder.
fn check_size(tx: &Transaction, old: usize, total: usize, proof_bytes: usize) {
    let mut statement = tx.core.bytes();
    tx.projection.encode(&mut statement);
    let wire = tx.bytes();
    assert_eq!(wire.len(), total);
    assert!(wire.starts_with(&statement));
    assert_eq!(wire.len() - statement.len(), 990 * tx.core.inputs.len());
    assert_eq!(tx.message(), hash(b"transaction/statement", &[&statement]));
    for (auth, bytes) in tx
        .auth
        .iter()
        .zip(wire[statement.len()..].chunks_exact(990))
    {
        let signature = Signature::read_payment(&mut Reader::new(bytes)).unwrap();
        assert_eq!(signature.bytes(), auth.clsag.bytes());
    }
    let raw = compact::packed::unpack(tx).unwrap();
    assert_eq!(raw.len(), proof_bytes);
    assert_eq!(
        compact::packed::pack(&raw).unwrap().as_bytes(),
        tx.core.proofs[0].funding.as_bytes()
    );
    // The v15 selector and range schedules also reduce the raw proof.
    let proof_savings = by_version(0, 432 + if tx.core.outputs.len() == 1 { 384 } else { 960 });
    assert_eq!(
        old - total,
        19 + 96 * tx.core.inputs.len() + proof_savings + proof_bytes - tx.conservation_bytes()
    );
}

#[test]
fn ordinary_wire_is_canonical_and_signed_without_padding() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(61, 0, &owner);
    let id = *chain.outputs.keys().next().unwrap();
    let spend = chain.spend(&owner, id, Action::Ordinary, Role::Ordinary);
    let tx = chain.pay(&[spend], vec![Payment::ordinary(owner.address(), 999)]);
    check_size(
        &tx,
        11_395,
        by_version(11_224, 10_414),
        by_version(8_784, 7_968),
    );
    let wire = tx.bytes();
    let end = tx.core.bytes().len() + tx.projection.bytes().len();
    let mut short = wire.clone();
    short.remove(end);
    assert!(Transaction::from_bytes(&short).is_err());
    let mut long = wire.clone();
    long.insert(end, 0);
    assert!(Transaction::from_bytes(&long).is_err());
    let mut extra_bits = wire.clone();
    extra_bits[end + Signature::PAYMENT_BYTES - 1] |= 0x80;
    assert_eq!(
        Transaction::from_bytes(&extra_bits).err(),
        Some(Error("non-canonical CLSAG fragments"))
    );

    let input = &tx.core.inputs[0];
    let ring = input.ring(&chain)?;
    let mut padded = wire[..end].to_vec();
    padded.push(0);
    let digest = hash(b"transaction/statement", &[&padded]);
    assert!(
        input
            .statement(&ring, digest)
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

    // Every declared proof byte is accounted for. There is no padding
    // budget to borrow from or spill into.
    let proof = tx.core.proofs[0].funding.as_bytes();
    for length in [proof.len() - 1, proof.len() + 1] {
        let mut malformed = tx.clone();
        let mut bytes = proof.to_vec();
        bytes.resize(length, 0);
        malformed.core.proofs[0].funding = FundingProof::from_bytes(&bytes)?;
        assert_eq!(
            Transaction::from_bytes(&malformed.bytes()).err(),
            Some(Error("wrong plain payment size"))
        );
    }

    // One byte names the two periods. Neither may be out of range.
    for tag in [0x07, 0x70, 0xff] {
        let mut bad = wire.clone();
        bad[7] = tag;
        assert_eq!(
            Transaction::from_bytes(&bad).err(),
            Some(Error("invalid payment period"))
        );
    }
    // A nonzero reduction cannot be present in the initial epoch.
    let mut bad = wire;
    bad[8] = 1;
    assert_eq!(
        Transaction::from_bytes(&bad).err(),
        Some(Error("invalid cutoff reduction"))
    );
    Ok(())
}

#[test]
fn header_preserves_the_largest_fee_and_reduction() -> Result<()> {
    // Test the codec alone. The header edits intentionally invalidate
    // the signature and do not claim that a reward can pay this fee.
    let mut tx = closing_payment();
    tx.core.fee = CAPACITY - 1;
    tx.core.scale = tx.scale().with_shortfall(RESERVE);
    let bytes = tx.bytes();
    let decoded = Transaction::from_bytes(&bytes)?;
    assert_eq!(decoded.fee(), CAPACITY - 1);
    assert_eq!(decoded.scale(), tx.scale());
    assert_eq!(decoded.bytes(), bytes);
    let mut bad = bytes;
    bad[8..12].copy_from_slice(&((RESERVE + 1) as u32).to_le_bytes());
    assert_eq!(
        Transaction::from_bytes(&bad).err(),
        Some(Error("invalid cutoff reduction"))
    );
    // Truncating this fee to the low five bytes would alias a valid bid.
    tx.core.fee = (1 << 40) + PAYMENT_FEE;
    assert!(Transaction::from_bytes(&tx.bytes()).is_err());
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
    for (inputs, outputs, old, total, raw) in SIZES {
        let value = inputs as u64 * 1_000 - PAYMENT_FEE;
        let pay = |amount| Payment::ordinary(owner.address(), amount);
        let payments = if outputs == 1 {
            vec![pay(value)]
        } else {
            vec![pay(value - 1), pay(1)]
        };
        let tx = chain.pay(&spends[..inputs], payments);
        assert_eq!(tx.scale(), chain.scale);
        check_size(&tx, old, total, raw);
    }
}

// A fresh verifier gets only the public reward outputs and the four
// signed transactions. There is no shared memory or per-session setup.
#[cfg(feature = "experimental-v15")]
#[test]
fn v15_verifies_in_a_fresh_process() -> Result<()> {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    const CHILD: &str = "XAD_V15_TEST_VERIFIER";
    const VERIFIED: &str = "verified all four public payment shapes";
    let owner = Account::generate(&mut OsRng);
    let mut chain = Chain::new(61, 0, &owner);
    if std::env::var_os(CHILD).is_some() {
        let mut bytes = vec![];
        std::io::stdin()
            .take(100_000)
            .read_to_end(&mut bytes)
            .unwrap();
        let mut reader = Reader::new(&bytes);
        for (id, output) in &mut chain.outputs {
            assert_eq!(OutputId::decode(&mut reader)?, *id);
            *output = Output::decode(&mut reader)?;
            output.check_reward(1000)?;
        }
        for (inputs, outputs, _, size, _) in SIZES {
            let wire = reader.take(size)?;
            let tx = Transaction::from_bytes(wire)?;
            assert_eq!(tx.bytes(), wire);
            assert_eq!(
                (tx.core.inputs.len(), tx.outputs().len()),
                (inputs, outputs)
            );
            tx.verify(&chain)?;
        }
        assert_eq!(reader.remaining(), 0);
        println!("{VERIFIED}");
        return Ok(());
    }

    let mut packet = vec![];
    for (id, output) in &chain.outputs {
        id.encode(&mut packet);
        output.encode(&mut packet);
    }
    let spends = chain
        .outputs
        .keys()
        .take(2)
        .map(|&id| chain.spend(&owner, id, Action::Ordinary, Role::Ordinary))
        .collect::<Vec<_>>();
    for (inputs, outputs, _, size, _) in SIZES {
        let net = inputs as u64 * 1000 - PAYMENT_FEE;
        let pay = |amount| Payment::ordinary(owner.address(), amount);
        let payments = if outputs == 1 {
            vec![pay(net)]
        } else {
            vec![pay(1), pay(net - 1)]
        };
        let tx = chain.pay(&spends[..inputs], payments);
        assert_eq!(tx.bytes().len(), size);
        tx.encode(&mut packet);
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "transaction::tests::privacy::v15_verifies_in_a_fresh_process",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&packet).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains(VERIFIED));
    Ok(())
}

#[test]
fn mixed_rings_and_large_bids_keep_the_reward_only_sizes() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let recipient = Account::generate(&mut OsRng);
    let mut chain = Chain::new(61, 0, &owner);
    let private = OutputId {
        height: 12,
        index: FIRST_PAYMENT_INDEX,
    };
    let amount = CAPACITY / 2;
    let (receipt, _) =
        Payment::ordinary(owner.address(), amount).seal(chain.strand(), chain.scale, &mut OsRng)?;
    // Replace one of the 16 known 1,000-atom rewards with a private
    // receipt. Every possible ring now contains both kinds of source.
    chain.outputs.pop_last();
    chain.outputs.insert(private, receipt);
    let index: Vec<_> = chain.outputs.keys().copied().collect();
    assert_eq!(index.len(), 16);
    let spends =
        [private, index[0]].map(|id| chain.spend(&owner, id, Action::Ordinary, Role::Ordinary));
    let fee = 1u64 << 32;
    let work = WorkLevel::new(1)?;
    for (inputs, outputs, old, total, raw) in SIZES {
        let gross: u64 = spends[..inputs].iter().map(|s| s.opening.amount).sum();
        let net = gross - fee;
        let mut payments = if outputs == 1 {
            vec![Payment::ordinary(recipient.address(), net)]
        } else {
            vec![
                Payment::ordinary(recipient.address(), 1),
                Payment::ordinary(owner.address(), net - 1),
            ]
        };
        let tx = build_with_work(
            &chain,
            &index,
            &spends[..inputs],
            &mut payments,
            fee,
            work,
            &mut OsRng,
        )?;
        let wire = tx.bytes();
        let decoded = Transaction::from_bytes(&wire)?;
        decoded.verify(&chain)?;
        assert_eq!(decoded.bytes(), wire);
        assert_eq!(decoded.fee(), fee);
        assert_eq!(decoded.work_level(), work);
        assert_eq!(decoded.serials().count(), inputs);
        for i in 0..inputs {
            assert_eq!(decoded.possible_sources(i), index.as_slice());
        }
        check_size(&decoded, old, total, raw);
    }
    Ok(())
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
        assert_eq!(decoded.conservation_bytes(), by_version(15_977, 14_594));
        check_size(
            &decoded,
            20_417,
            by_version(20_103, 18_720),
            by_version(16_080, 14_688),
        );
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
    assert_eq!(proof.len(), by_version(8_728, 7_918));
    let raw = compact::packed::unpack(&tx)?;
    // The old reward-only path would have stopped after the selector.
    for len in [by_version(3_888, 3_456), raw.len() - 48] {
        let partial = compact::packed::pack(&raw[..len])?;
        assert!(compact::verify(&chain, &tx, &partial).is_err());
    }
    let mut padded = raw;
    padded.extend_from_slice(&[0; 48]);
    let extra = compact::packed::pack(&padded)?;
    assert_eq!(
        compact::verify(&chain, &tx, &extra),
        Err(Error("wrong packed proof length"))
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

#[test]
fn debit_serial_and_amount_must_agree_before_trail_work() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let chain = Chain::new(61, 0, &owner);
    let spends: Vec<_> = chain
        .outputs
        .keys()
        .take(3)
        .map(|&id| chain.spend(&owner, id, Action::Ordinary, Role::Ordinary))
        .collect();
    for count in 1..=2 {
        let tx = chain.pay(
            &spends[..count],
            vec![Payment::ordinary(owner.address(), count as u64 * 1000 - 1)],
        );
        // Check the monetary verifier directly, independently of CLSAG,
        // sender work, the range proof and any graph analysis.
        let proof = &tx.core.proofs[0].funding;
        compact::verify(&chain, &tx, proof)?;
        let mut wrong = tx.clone();
        wrong.core.fee += 1;
        assert!(compact::verify(&chain, &wrong, proof).is_err());
        let mut other = tx.clone();
        other.core.inputs[0].serial = Some(Serial::new(spends[2].opening.debit)?);
        assert!(compact::verify(&chain, &other, proof).is_err());

        let mut pending = Effects::default();
        assert!(
            pending
                .include(&wrong, &chain, || panic!("invalid proof reached trail"))
                .is_err()
        );
        assert!(pending.images.is_empty());
        assert_eq!(
            pending.include(&tx, &chain, || Err(Error("failed trail"))),
            Err(Error("failed trail"))
        );
        assert!(pending.images.is_empty() && pending.keys.is_empty());
        // Only the marker conflicts. A later invalid proof must not mask it.
        pending.images.insert(tx.serials().next().unwrap().marker());
        assert_eq!(
            pending.include(&wrong, &chain, || panic!("duplicate reached trail")),
            Err(Error("duplicate key image"))
        );
    }
    Ok(())
}
