//! Read public accounts without mixing the reporting logic into peer management.
use super::{Console, DecimalScale, amount, mining, money, retained, schedule, strand};
use xad::protocol::{Strand, block_number};
use xad::wallet::{SaleBound, sale_bound};
use xad::{Error, Result};

impl Console {
    pub(super) fn accounts(&mut self, words: &[&str]) -> Result<()> {
        match words {
            ["scale", s] | ["scale", s, _] => self.scale_report(s, words.get(2).copied()),
            ["trail", s] => self.trail_report(s),
            ["spend-pool", s] => self.spending_report(s),
            ["supply", s, "live"] => self.live_supply(s),
            ["supply", "all"] => self.combined_supply(),
            ["supply", s] => self.strand_supply(s),
            ["sale-bound", s, buyers, minimum, args @ ..] => {
                self.sale_report(s, buyers, minimum, args)
            }
            ["pool", s, h] => self.pool_report(s, h),
            _ => Err(Error("unknown command or incorrect arguments, type help")),
        }
    }

    fn scale_report(&self, s: &str, at: Option<&str>) -> Result<()> {
        let chain = self.network.node(self.selected)?.ledger(strand(s)?);
        let height = schedule(chain, at)?;
        let scale = DecimalScale::at_height(height);
        let next = scale
            .next_cut_height()
            .map_or_else(|| "none".into(), |h| block_number(h).to_string());
        println!(
            "Block {}   scale slot {}   decimal places 4   next cutoff {next}   maximum {}   reserve {}   subsidy {}",
            block_number(height),
            scale.epoch(),
            scale.format_xad(xad::amount::CAPACITY.into()),
            scale.format_xad(xad::amount::RESERVE.into()),
            scale.format_xad(xad::protocol::subsidy(height).into())
        );
        Ok(())
    }

    fn trail_report(&self, s: &str) -> Result<()> {
        let ledger = self.network.node(self.selected)?.ledger(strand(s)?);
        let report = ledger.audit_trail()?;
        println!(
            "Height {}   checked {} masters   {} payments   {} inputs   {} fee atoms   at least {} renewal atoms",
            ledger.number(),
            report.masters,
            report.payments,
            report.inputs,
            report.fee_atoms,
            report.minimum_renewal_atoms,
        );
        println!(
            "{} payments needed wider bounds. Separate private receipts can still disagree.",
            report.widened_payments
        );
        Ok(())
    }

    fn spending_report(&self, s: &str) -> Result<()> {
        let ledger = self.network.node(self.selected)?.ledger(strand(s)?);
        let pool = ledger.spend_pool()?;
        let xad = |n: u64| ledger.next_scale().format_xad(n.into());
        println!(
            "Before height {}   stock ceiling {}   locked rewards {}   locked payments at least {}",
            block_number(pool.next_height),
            xad(pool.backing),
            xad(pool.locked_rewards),
            xad(pool.locked_payments_minimum)
        );
        println!(
            "Previous spend ceiling {}   current spend ceiling {}",
            xad(pool.previous_ceiling),
            xad(pool.current_ceiling)
        );
        if let Some(debit) = ledger.spend_debit(ledger.height()) {
            println!(
                "Last master moved at least {} from previous and at least {} from current, before any cut.",
                xad(debit.previous),
                xad(debit.current_minimum)
            );
        }
        Ok(())
    }

    fn live_supply(&mut self, s: &str) -> Result<()> {
        let strand = strand(s)?;
        let ledger = self.network.node(self.selected)?.ledger(strand);
        let live = match ledger.audit_live_supply() {
            Ok(live) => live,
            Err(error) => {
                self.network.audit_supply(self.selected, strand)?;
                return Err(error);
            }
        };
        let xad = |n: u64| ledger.next_scale().format_xad(n.into());
        let range = |v: xad::ledger::Interval| format!("{} to {}", xad(v.low), xad(v.high));
        println!(
            "Height {}   retained issuance {}   imported {}   conversion excess at most {}",
            ledger.number(),
            xad(live.subsidies),
            range(live.imported),
            xad(live.reduction)
        );
        println!(
            "Older pool {}   current pool {}   combined {}",
            range(live.previous),
            range(live.current),
            range(live.remaining())
        );
        println!(
            "Masters where the ranges alone cannot guarantee funding for every value   {}",
            live.source_dependent_masters
        );
        if live.imported.high != 0 {
            println!(
                "Earlier stock needed for imports and locked subsidies ≥ {}   earlier subsidy floor {}",
                xad(live.required_opening),
                xad(live.opening_floor)
            );
            if let Some(first) = ledger.masters().next() {
                println!(
                    "To verify the origin of imports, check the sealed parent of block {} against an independently validated ID. Parent {}",
                    first.number(),
                    mining::hex(&first.parent())
                );
            }
        }
        Ok(())
    }

    fn combined_supply(&mut self) -> Result<()> {
        let (mut low, mut high) = (0u128, 0u128);
        for strand in Strand::all() {
            let stock = self.network.audit_supply(self.selected, strand)?.remaining;
            low += u128::from(stock.low);
            high += u128::from(stock.high);
        }
        let units = DecimalScale::default();
        let ceiling = u128::from(xad::amount::CAPACITY) * xad::protocol::STRANDS as u128;
        println!(
            "Live supply {} to {}   capacity {}",
            units.format_xad(low),
            units.format_xad(high),
            units.format_xad(ceiling)
        );
        Ok(())
    }

    fn strand_supply(&mut self, s: &str) -> Result<()> {
        let strand = strand(s)?;
        let supply = self.network.audit_supply(self.selected, strand)?;
        let ledger = self.network.node(self.selected)?.ledger(strand);
        let conservation: u64 = ledger
            .masters()
            .map(|m| m.proof_rewards().conservation())
            .sum();
        println!(
            "RandomX subsidies {} atoms   ZeroSync {} atoms   conservation {} atoms",
            supply.issued - supply.prover_issued,
            supply.prover_issued - conservation,
            conservation
        );
        println!(
            "Height {}   retained issuance {}   remaining {} to {}   last expired {} to {}   last public conversion excess {} atoms",
            ledger.number(),
            supply.issued,
            supply.remaining.low,
            supply.remaining.high,
            supply.expired.low,
            supply.expired.high,
            supply.reduced
        );
        Ok(())
    }

    fn sale_report(&self, s: &str, buyers: &str, minimum: &str, args: &[&str]) -> Result<()> {
        let chain = self.network.node(self.selected)?.ledger(strand(s)?);
        let count = match buyers {
            "any" => None,
            value => Some(amount(value)?),
        };
        let minimum = u64::try_from(money(minimum)?)
            .map_err(|_| Error("minimum receipt exceeds u64 atoms"))?;
        let (args, bodies) = match args {
            [range @ .., "bodies"] => (range, true),
            _ => (args, false),
        };
        let range = match args {
            [first, last] => Some((retained(chain, first)?, retained(chain, last)?)),
            [] => None,
            _ => return Err(Error("expected [FIRST LAST] [bodies]")),
        };
        let limit = if bodies {
            SaleBound::with_bodies(chain, count, minimum, range)?
        } else {
            sale_bound(chain, count, minimum, range)?
        };
        println!(
            "Strand {s}   heights {} to {}   payments {}   buyers {buyers}   minimum (atoms) {minimum}",
            block_number(limit.first),
            block_number(limit.last),
            limit.payments
        );
        println!(
            "At most {} quiet sales and {} atoms gross ({})",
            limit.sales,
            limit.gross_atoms,
            chain.next_scale().format_xad(limit.gross_atoms)
        );
        println!(
            "Assumes one buyer per sale and a scan at every height. These limits do not measure inflation."
        );
        if bodies {
            println!("Assumes every buyer checked the retained per-payment records.");
        }
        Ok(())
    }

    fn pool_report(&self, s: &str, h: &str) -> Result<()> {
        let ledger = self.network.node(self.selected)?.ledger(strand(s)?);
        let height = retained(ledger, h)?;
        let pool = ledger
            .master(height)
            .ok_or(Error("master outside retained history"))?
            .pool();
        let remaining = ledger
            .pool_bounds(height)
            .ok_or(Error("missing pool bounds"))?;
        println!(
            "Master {h}   pool at height {} holds {} to {} atoms",
            ledger.number(),
            remaining.low,
            remaining.high
        );
        if let Some(commitment) = ledger.pool_commitment(height) {
            println!("Nominal pool commitment {}", mining::hex(&commitment));
        }
        println!(
            "Miner {} atoms including {} in fees   ZeroSync {} atoms   conservation {} atoms",
            xad::protocol::subsidy(height) + pool.fees(),
            pool.fees(),
            pool.proof_rewards().checkpoint(),
            pool.proof_rewards().conservation()
        );
        if let Some(commitment) = pool.renewal_commitment() {
            println!(
                "{} renewals   combined amount {} to {} atoms   commitment {}",
                pool.renewal_count(),
                pool.renewal_minimum(),
                pool.renewal_ceiling(),
                mining::hex(&commitment)
            );
        }
        Ok(())
    }
}
