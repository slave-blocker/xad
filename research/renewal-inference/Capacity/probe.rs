// Only included in the unit-test module in the exported v15 tree.
mod capacity_probe {
    use super::*;
    use std::collections::BTreeMap;

    const PRINCIPAL: u64 = 10_000_000_000;
    const LIMIT: u64 = 15_000_000_000;
    const SHARED: u64 = 27_000_000_000;
    type Witnesses = BTreeMap<OutputId, (RingRecord, u64)>;

    struct Receipt {
        id: OutputId,
        output: Output,
    }

    fn amount(receipt: &Receipt, owner: &Account) -> u64 {
        receipt
            .output
            .open(owner, Strand::new(0).unwrap(), Role::Ordinary)
            .unwrap()
            .amount
    }

    // One signed ordinary payment from a synthetic private input.
    // The test supplies the group ceiling separately in the old catalog.
    fn split(start: u64, first: &Account, second: &Account) -> Result<(Receipt, Receipt)> {
        let funding = Account::generate(&mut OsRng);
        let height = start + 7 * BLOCKS_PER_MONTH + 100;
        let mut chain = Chain::new(height, 0, &funding);
        chain.outputs.clear();
        for index in 0..RING_SIZE {
            let id = OutputId {
                height: height - 90,
                index: FIRST_PAYMENT_INDEX + index as u32,
            };
            let gross = if index == 0 { LIMIT + 1 } else { 6_000 };
            let (output, _) = Payment::ordinary(funding.address(), gross).seal(
                chain.strand(),
                chain.next_scale(),
                &mut OsRng,
            )?;
            chain.outputs.insert(id, output);
        }
        let source = *chain.outputs.keys().next().unwrap();
        let spend = chain.spend(&funding, source, Action::Ordinary, Role::Ordinary);
        let tx = chain.pay(
            &[spend],
            vec![
                Payment::ordinary(first.address(), PRINCIPAL),
                Payment::ordinary(second.address(), LIMIT - PRINCIPAL),
            ],
        );
        assert_eq!(tx.bytes().len(), 14_658);
        assert_eq!(tx.private_reserve(&chain)?, 0);
        let find = |owner: &Account| {
            let (index, output) = tx
                .outputs()
                .iter()
                .enumerate()
                .find(|(_, out)| out.open(owner, chain.strand(), Role::Ordinary).is_some())
                .expect("receiver has an output");
            Receipt {
                id: OutputId {
                    height,
                    index: FIRST_PAYMENT_INDEX + index as u32,
                },
                output: output.clone(),
            }
        };
        let a = find(first);
        let b = find(second);
        assert_ne!(a.id, b.id);
        assert_eq!(amount(&a, first), PRINCIPAL);
        assert_eq!(amount(&b, second), LIMIT - PRINCIPAL);
        Ok((a, b))
    }

    fn catalog(boundary: u64, real: &[&Receipt], limit: u64) -> Result<Witnesses> {
        let strand = Strand::new(0)?;
        let mut records = BTreeMap::new();
        for receipt in real {
            records.insert(receipt.id, (receipt.output.record(), limit));
        }
        for i in 0..RING_SIZE - real.len() {
            let id = OutputId {
                height: boundary - RETAIN + 61 + i as u64,
                index: FIRST_PAYMENT_INDEX,
            };
            let other = Account::generate(&mut OsRng);
            let (output, _) = Payment::ordinary(other.address(), 6_000).seal(
                strand,
                DecimalScale::at_height(id.height),
                &mut OsRng,
            )?;
            records.insert(id, (output.record(), 6_000));
        }
        assert_eq!(records.len(), RING_SIZE);
        Ok(records)
    }

    fn sign(
        view: &Ledger,
        records: &Witnesses,
        owner: &Account,
        src: &Receipt,
    ) -> Result<Transaction> {
        let ring = crate::select::renewal_ring(
            || records.keys().copied(),
            src.id,
            view.next_height(),
            view.next_spend_ages(),
            &mut OsRng,
        )?;
        let opening = src
            .output
            .open(owner, view.strand(), Role::Ordinary)
            .unwrap();
        let spend = Spend {
            id: src.id,
            action: Action::Ordinary,
            opening,
        };
        let tx = renew_solo(
            view,
            spend,
            ring,
            owner.address(),
            RENEWAL_FEE,
            WorkLevel::default(),
            &mut OsRng,
        )?;
        let bytes = tx.bytes();
        assert_eq!(bytes.len(), 10_414);
        let decoded = Transaction::from_bytes(&bytes)?;
        view.validate_transaction(&decoded)?;
        assert_eq!(decoded.bytes(), bytes);
        Ok(decoded)
    }

    fn pack(view: &Ledger, tx: &Transaction) -> Result<Block> {
        let mut packing = Packing::for_ticket(view, 0, false);
        assert!(packing.push_public(tx, tx.bytes().len()));
        let mut tips = crate::node::Node::new().tips();
        tips[view.strand().index()] = view.tip();
        let miner = Wallet::new();
        let block = Block::assemble(
            test_solution(tips),
            view.next_height() * 120,
            miner.address(),
            packing,
            &mut OsRng,
        )?;
        assert_eq!(block.master().renewal_count(), 1);
        assert_eq!(block.reward(), subsidy(block.height()) + RENEWAL_FEE);
        Block::from_bytes(&block.bytes())
    }

    #[test]
    fn twelve_signed_self_renewals() -> Result<()> {
        let owner = Account::generate(&mut OsRng);
        let other = Account::generate(&mut OsRng);
        let (mut receipt, _) = split(0, &owner, &other)?;
        let strand = Strand::new(0)?;
        let mut boundary = RETAIN;
        let mut remaining = RETAIN * subsidy(boundary);
        let mut expired = 0;
        let mut limit = LIMIT;
        let mut images = Vec::new();
        let mut serials = Vec::new();
        for k in 0..12 {
            let records = catalog(boundary, &[&receipt], limit)?;
            let mut view =
                Ledger::capacity_fixture(strand, boundary, remaining, expired, records.clone())?;
            view.test_before_renewal_cut()?;
            let height = view.next_height();
            let tx = sign(&view, &records, &owner, &receipt)?;
            let charge = tx.private_reserve(&view)?;
            assert_eq!(charge, limit);
            let image = tx.images().next().unwrap();
            let serial = tx.serials().next().unwrap().marker();
            assert!(!images.contains(&image) && !serials.contains(&serial));
            images.push(image);
            serials.push(serial);
            let block = pack(&view, &tx)?;
            let created = block.master().pool().created();
            assert_eq!(created, RETAIN * subsidy(height) + charge);
            let previous = crate::protocol::previous_period(height);
            assert!(
                block
                    .master()
                    .pool()
                    .deductions()
                    .any(|pair| pair == (previous, charge))
            );
            view.test_close_sparse_period(block, &mut Work)?;
            assert_eq!(view.supply().expired, remaining - charge);
            assert_eq!(view.supply().remaining, created);
            assert_eq!(view.supply().reduced, 0);
            let id = OutputId {
                height,
                index: FIRST_PAYMENT_INDEX,
            };
            let fresh = view.output(id).expect("retained receipt").clone();
            assert_eq!(fresh.record().bytes(), tx.outputs()[0].record().bytes());
            assert!(fresh.open(&other, strand, Role::Ordinary).is_none());
            receipt = Receipt { id, output: fresh };
            let net = amount(&receipt, &owner);
            assert_eq!(net, PRINCIPAL - 2 * (k + 1));
            limit = view.renewal_limit(id).unwrap();
            assert_eq!(limit, charge - 2);
            println!(
                "HORIZON {k} {height} {remaining} {charge} {created} {limit} {net} {}",
                tx.bytes().len()
            );
            boundary = height;
            remaining = created;
            expired = view.supply().expired;
        }
        Ok(())
    }

    #[test]
    fn two_signed_siblings_compete_in_either_order() -> Result<()> {
        let first = Account::generate(&mut OsRng);
        let second = Account::generate(&mut OsRng);
        let (a, b) = split(MAX_HEIGHT - RETAIN, &first, &second)?;
        let records = catalog(MAX_HEIGHT, &[&a, &b], LIMIT)?;
        let mut same_pool = None;
        for (one, src, two, sibling) in [(&first, &a, &second, &b), (&second, &b, &first, &a)] {
            let mut view = Ledger::test_parent_at_cut(
                Strand::new(0)?,
                MAX_HEIGHT,
                SHARED - RETAIN * subsidy(MAX_HEIGHT),
                records.clone(),
            )?;
            let x = sign(&view, &records, one, src)?;
            let y = sign(&view, &records, two, sibling)?;
            assert!(x.images().next() != y.images().next());
            assert_eq!(x.private_reserve(&view)?, LIMIT);
            assert_eq!(y.private_reserve(&view)?, LIMIT);
            assert_eq!(
                view.check_payment_trail([&x, &y]),
                Err(Error("insufficient private renewal room"))
            );
            let block = pack(&view, &x)?;
            let bytes = block.master().pool().bytes();
            assert_eq!(same_pool.get_or_insert(bytes.clone()), &bytes);
            let time = block.timestamp();
            view.append(block, &mut Work, time)?;
            let room = view.pool_balance(LOOP_START).unwrap();
            assert_eq!(room, SHARED - LIMIT);
            y.verify(&view)?;
            assert_eq!(
                view.validate_transaction(&y),
                Err(Error("insufficient private renewal room"))
            );
            println!(
                "SIBLINGS {} {} {LIMIT} {room}",
                amount(src, one),
                amount(sibling, two)
            );
        }
        Ok(())
    }
}
