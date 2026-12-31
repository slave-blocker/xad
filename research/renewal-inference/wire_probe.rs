// Included by wire.sh inside the pinned transaction tests of a temporary
// source export. The signed transaction and its verification use the
// existing default encoder. Only lengths are reported.
mod wire_probe {
    use super::*;
    use crate::amount::RESERVE;

    fn inspect(chain: &Chain, tx: &Transaction, label: &str, expected: usize) -> Result<()> {
        let wire = tx.bytes();
        let checked = Transaction::from_bytes(&wire)?;
        assert_eq!(wire, checked.bytes());
        checked.verify(chain)?;
        let funding = checked.core.proofs[0].funding.as_bytes().len();
        let range = checked.core.proofs[0].range.bytes().len();
        let projection = checked.projection.bytes().len();
        let conversion = checked.core.inputs.iter()
            .filter_map(|input| input.conversion)
            .map(|pair| pair.bytes().len())
            .sum::<usize>();
        let mut statement = Vec::new();
        checked.encode_statement(&mut statement);
        let auth = wire.len() - statement.len();
        let rest = wire.len() - funding - range - projection - conversion - auth;
        println!(
            "WIRE {label} {} {} {} {} {} {} {}",
            wire.len(), funding, range, projection, conversion, auth, rest
        );
        assert_eq!(wire.len(), expected, "wrong size for {label}");
        Ok(())
    }

    #[test]
    fn signed_sizes() -> Result<()> {
        assert_eq!(VERSION, 14);
        let owner = Account::generate(&mut OsRng);
        let receiver = Account::generate(&mut OsRng);
        let ordinary = Chain::new(crate::protocol::MAX_HEIGHT, 100, &owner);
        let spends: Vec<_> = ordinary.outputs.keys().take(2)
            .map(|&id| ordinary.spend(&owner, id, Action::Ordinary, Role::Ordinary))
            .collect();
        for (inputs, outputs, size) in [(1,1,11224), (1,2,16039), (2,1,15287), (2,2,20103)] {
            let amount = inputs as u64 * 1000 - 1;
            let mut payments = vec![Payment::ordinary(receiver.address(), amount - (outputs-1))];
            if outputs == 2 {
                payments.push(Payment::ordinary(owner.address(), 1));
            }
            let tx = ordinary.pay(&spends[..inputs], payments);
            inspect(&ordinary, &tx, &format!("plain-{inputs}x{outputs}"), size)?;
        }
        let mut parent = Chain::new(2 * RETAIN, 0, &owner);
        let ring: References = parent.outputs.keys().copied().collect::<Vec<_>>().try_into().unwrap();
        parent.height = 2 * RETAIN + 1;
        for excess in [0, 1, 100, RESERVE] {
            parent.scale = DecimalScale::at_height(parent.height).with_shortfall(excess);
            let spend = parent.spend(&owner, ring[0], Action::Ordinary, Role::Ordinary);
            let gross = spend.units(parent.next_scale())?;
            let tx = renew_public(&parent, spend, ring, receiver.address(), 2,
                WorkLevel::default(), &mut OsRng)?;
            assert_eq!(tx.public_renewal_amount(), Some(gross));
            let size = if excess == 0 { 11368 } else { 16641 };
            inspect(&parent, &tx, &format!("solo-{excess}"), size)?;
        }
        Ok(())
    }
}
