// Exercise the integer ledger without keys or any claim of service. This
// is a deliberately pessimistic issuance envelope, not a population trace.
use super::*;
use crate::codec::{Decode, Encode, Reader};
use crate::ledger::PoolLedger;

#[test]
fn mined_opening_public_accounting() -> Result<()> {
    let mut pools = PoolLedger::default();
    let ages = SpendAges::default();
    let mut last_period = 0;
    for period in 1..=3u64 {
        let end = period * RETAIN;
        let mut window = Window::new(end)?;
        let mut carry = 0;
        for i in 1..=RETAIN {
            let h = end - RETAIN + i;
            let issued = u64::from(period > 1 && (3..RETAIN).contains(&i));
            let mut statement = MasterPool::rollover(h, carry, 0, std::iter::empty())?;
            if issued != 0 {
                statement.issue_opening()?;
            }
            let credit = statement.created();
            assert_eq!(credit, carry + subsidy(h) + issued);
            if i == 3 && period == 2 {
                let prior = pools.supply();
                for (value, paid) in [
                    (credit + 1, 1),
                    (credit - 1, 1),
                    (credit + 1, 2),
                    (credit, 0),
                ] {
                    assert!(
                        pools
                            .apply_issuance(h, value, 0, statement.deductions(), ages, paid)
                            .is_err()
                    );
                    assert_eq!(pools.supply(), prior);
                }
                let mut wire = statement.bytes();
                wire[11] ^= 0x40; // drop only the opening flag
                assert!(MasterPool::from_bytes(&wire).is_err());
                assert!(statement.issue_opening().is_err());
                println!(
                    "Rejected extra, missing, double and unmarked credit. Pool state unchanged."
                );
            }
            pools.apply_issuance(h, credit, 0, statement.deductions(), ages, issued)?;
            window.push(h, subsidy(h) + issued, &statement, 0, ages)?;
            carry = credit;
        }
        let live = window.finish()?;
        pools.check_live(end, live)?;
        let expected = if period == 1 { 0 } else { RETAIN - 3 };
        let supply = pools.supply();
        assert_eq!(supply.ferry_issued, expected);
        assert_eq!(supply.issued, RETAIN * subsidy(end) + expected);
        assert_eq!(supply.remaining, carry);
        assert_eq!(supply.expired, last_period);
        assert_eq!(supply.reduced, 0);
        if period >= 2 {
            let mut bytes = Vec::new();
            pools.encode(&mut bytes);
            let restored = PoolLedger::read(end, &mut Reader::new(&bytes))?;
            assert_eq!(pools, restored);
            pools = restored;
        }
        println!(
            "Height {end}. Retained premium {expected}, remaining {carry}, expired {last_period}."
        );
        last_period = carry;
    }
    Ok(())
}
