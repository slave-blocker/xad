mod ferries;
mod files;
mod mining;
mod renewals;
#[cfg(feature = "zerosync")]
mod zerosync;

use files::Unlocked;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};
use xad::amount::DecimalScale;
use xad::codec::{Decode, Encode};
use xad::ledger::Ledger;
use xad::network::Network;
use xad::node::{FundingMode, Node};
use xad::output::Address;
use xad::protocol::{
    ATOMS_PER_XAD, BLOCKS_PER_MONTH, DECIMAL_PLACES, HISTORY_LIMIT, RETAIN, Strand, block_number,
};
use xad::relay::Peer;
use xad::ticket::RandomX;
use xad::transaction::{
    BATCH_SIZE, FundingInvoice, MIN_BATCH_FEE, PAYMENT_FEE, RENEWAL_FEE, RenewalBatch,
    RenewalSubmission, WorkLevel,
};
use xad::wallet::{
    SaleBound, Wallet, sale_bound,
    swap::{Leg, Offer},
};
use xad::{Error, Result, SafetyProof};

pub const PRIVACY_WARNING: &str = concat!(
    "renew-public reveals your individual amount and fee as soon as the transaction is shared. ",
    "A ferry registration names a public output. The collector can learn the total as soon as all ",
    "64 payments arrive. The other 63 seats together can infer your amount. Readiness links a seat ",
    "to candidate rosters. Overlapping ferries may reveal additional information."
);

fn retained(chain: &Ledger, label: &str) -> Result<u64> {
    chain
        .resolve_number(amount(label)?)
        .ok_or(Error("block number outside retained history"))
}

fn schedule(chain: &Ledger, label: Option<&str>) -> Result<u64> {
    match label {
        None => Ok(chain.next_height()),
        Some("after-cut") => chain
            .next_scale()
            .next_cut_height()
            .map(xad::protocol::next_height)
            .ok_or(Error("missing scheduled cut")),
        Some(number) => chain
            .scheduled_height(amount(number)?)
            .ok_or(Error("use a block number from 0 to 691200 or after-cut")),
    }
}

fn scan_wallet(wallet: &Wallet, chain: &Ledger, automatic_after: Option<u64>) -> Result<()> {
    let strand = chain.strand().index();
    let tip = chain.number();
    let report = wallet.scan_report(chain)?;
    let first = block_number(chain.first_height());
    if chain.first_height() != 1 && automatic_after.is_none_or(|h| chain.master(h).is_none()) {
        eprintln!(
            "Strand {strand} retains outputs from height {first}. Spends of older outputs can be missing from this review."
        );
    }
    if let Some(after) = automatic_after {
        if report.ordinary_spends.keys().any(|&h| {
            chain.master(after).is_none()
                || xad::protocol::linear_height(h, chain.height())
                    > xad::protocol::linear_height(after, chain.height())
        }) {
            eprintln!(
                "Wallet spending on strand {strand}. Review with scan-for-scammers NAME {strand}, including expected self-transfers."
            );
        }
    } else {
        println!(
            "Strand {strand}   {} pruned masters with retained payment records",
            report.pruned_masters
        );
        for master in chain.masters() {
            if let Some(count) = report.ordinary_spends.get(&master.height()) {
                println!("Block {}   payment inputs spent {count}", master.number());
            }
        }
    }
    match report.warning {
        Some(warning) => eprintln!(
            "Wallet warning on strand {strand} at height {} (tip {tip}) — {}. Review locally. This does not identify a thief.",
            block_number(warning.height),
            warning.reason
        ),
        None if automatic_after.is_none() => println!(
            "Strand {strand} at height {tip}   No discrepancy detected. Hidden inflation can still go undetected."
        ),
        None => (),
    }
    Ok(())
}

pub const HELP: &str = "XAD isolated development console
  status                             Show all eight strands
  scale STRAND [NUMBER|after-cut]    Preview subsidy, scale slot and next cut
  supply STRAND                      Replay public pools and show issuance, remaining and losses
  supply all                         Audit all eight strands and show total public backing
  supply STRAND live                 Rebuild live backing from retained masters alone
  trail STRAND                       Check distinct sources and shared funding on retained payments
  spend-pool STRAND                  Show spend ceilings and minimum timed holds
  pool STRAND HEIGHT                 Show a pool and its source deductions
  node new ID | node use ID          Create or select a local node
  connect ID [RTT_MS] | disconnect ID  Manage a simulated direct link
  sample ID STRAND                   Compare public mempools
  relay STRAND BYTES [LEVEL]         Estimate the public relay bid for an encoded payment or batch.
                                     LEVEL defaults to 0. No work or payment is submitted.
  template STRAND                    Show round, peers and payments under review
  tick MILLISECONDS                  Advance relay and five-second template rounds
  sync ID [STRAND]                   Compare linked histories across all strands
  sides STRAND HEIGHT                Show local, side and total confirmations
  window STRAND|all HEIGHTS|full     Keep payment slaves for the newest N masters
  storage STRAND                     Show local records and pruned slaves
  fetch STRAND HEIGHT INDEX          Verify one slave without caching it
  refill STRAND HEIGHT               Restore bodies inside a widened window
  audit STRAND                       Recheck full proofs using linked peers
  save NAME | restore NAME NEW_ID    Write or reopen a local snapshot
  merge prepare SEED_HEX             Create an XAD commitment for add_aux_pow
  merge load DIFF_HEX BLOCK HASHING  Check the Monero template and hashing blob (hex)
  merge try NAME NONCE               Try one decimal u32 nonce for the open wallet
  import NAME                        Verify a block in the blocks/ data folder
  wallet new NAME | wallet open NAME | wallet close NAME
  work NAME [LEVEL]                  Show or set sender work for new transactions (0 through 10)
                                     Level 0 skips payment work. Ferry registration still costs 12 bits.
                                     Levels 1–10 require 13–22 bits. Reopening resets to level 0.
  address NAME                       Print a public payment address as hex
  balance NAME STRAND | coins NAME STRAND
  scan-for-scammers NAME STRAND      Review confirmed spending and check payment backing
  prove-exclusion NAME STRAND        Print proof of a spent image outside its source ring
  report-proof HEX                   Verify and relay evidence, halting nodes that confirm it
  sale-bound STRAND BUYERS|any MIN_AMOUNT [FIRST LAST] [bodies]
                                     Add bodies to use retained per-payment records
  funding [off|relay|miner]          Show capabilities or opt in on this node
  invoice NAME                       Print a private single-use funding invoice
  pay-funded FROM NAME|HEX STRAND AMOUNT [FEE]  Submit a payment with a separate proof
  funded NAME STRAND                 List checked unspent receipts only
  fetch-funding ID STRAND HEIGHT TXID  Check a linked peer's confirmed proof
  pay FROM TO STRAND AMOUNT [FEE]    Pay an open wallet name or a public address in hex
  pay-offline FROM TO STRAND AMOUNT [FEE]  Alias for pay. The recipient can be offline
  renew-public NAME STRAND HEIGHT INDEX [TO] [fee FEE]
                                     Renew one receipt without a ferry. Omit TO for self.
                                     Relaying reveals the amount and fee, even before confirmation.
  renew NAME STRAND HEIGHT INDEX [TO] [fee FEE] [payer NAME] [registration-fee FEE] [with H I ...]
                                     Register, wait for a match, sign and relay automatically.
                                     Keep the wallet open. Trusted peers can get up to three signatures.
                                     Pending requests and signing limits last this session only.
  ferry register NAME STRAND HEIGHT INDEX [HEIGHT INDEX ...] [payer NAME] [fee TOTAL]
                                     Burn one atom per seat from current funds. Any extra bid goes to the miner.
  ferry seats STRAND                 List unused seats by registration height, oldest first
  ferry cover STRAND [HEIGHT]        Show this round's minimum cover or confirmed certificates at a master
  ferry pool STRAND                  Compare public ferries with each connected node
  ferry ready NAME STRAND HEIGHT INDEX   Check verified seats, collectors and time before expiry
  ferry choices STRAND HEIGHT INDEX [H I ...]   Rank rosters by readiness at one collector
  ferry prefer NAME STRAND HEIGHT INDEX [H I ...]  Require these companions or clear the list
  ferry join NAME NODE STRAND HEIGHT INDEX [TO] [fee FEE] [with H I ...]
                                     Pin the collector. Advance signing is possible at 63 seats.
                                     The node closes and relays the batch. Signers can then disconnect.
  ferry leave NAME STRAND HEIGHT INDEX  Stop future signing. Previous submissions cannot be revoked.
  ferry status | ferry score NAME    Check local queues and coordinator history
  ferry propose STRAND HEIGHT INDEX [CHOICE]  Work and sign a match, collect neighbor receipts
  ferry review NAME NODE STRAND HEIGHT INDEX HEX  Verify roster, work and neighbor receipts
  ferry roster STRAND HEIGHT INDEX ...  Print a roster for 64 seats assigned together
  renew-share NAME STRAND HEIGHT INDEX [roster HEX] [TO] [fee FEE]
                                     Check a proposal and print a signed payment. Omit TO for self.
                                     Omit roster to use the wallet's default directory.
  renew-add HEX                      Check and add one submission to a local batch
  renew-close STRAND DIRECTORY       Check all 64 submissions and solve the 23-bit closing proof
  renew-submit STRAND DIRECTORY      Verify and relay a closed batch before merge prepare
  renew-drop STRAND DIRECTORY        Discard a local batch
  offer FROM TO SEND_STRAND AMOUNT DEADLINE RECEIVE_STRAND AMOUNT DEADLINE
  accept NAME FROM OFFER_ID          Accept a local swap offer
  offers NAME | swap NAME OFFER_ID   List offers or refresh settlement state
  fund NAME OFFER_ID [FEE] | claim NAME OFFER_ID [FEE] | refund NAME OFFER_ID [FEE]
  help | quit

Use integer atoms (1 = 0.0001 XAD) or exact XAD (e.g. 0.6XAD) for amounts.
Defaults and minimums are one atom per ordinary payment or seat registration
and two atoms per renewal (public or ferry). Higher bids are allowed.
One atom per registered seat burns on confirmation. The settlement miner receives all renewal fees.
Local relay may require more. Use relay STRAND BYTES [LEVEL] to check before signing.
Omitting FEE on a swap funding retry reuses the saved fee.
Block numbers run from 1 through 691200 and repeat. Swap deadlines stay in the current period.
Slave indices start at zero. Shortening a window discards older local bodies.
Use XAD_WALLET_PASSWORD through the process environment. No mining starts.";

fn amount(s: &str) -> Result<u64> {
    s.parse().map_err(|_| Error("expected an unsigned integer"))
}

fn money(s: &str) -> Result<u128> {
    let invalid = Error("expected integer atoms or an exact amount like 0.6XAD");
    let digits = |v: &str| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit());
    let Some(xad) = s.strip_suffix("XAD") else {
        return s.parse().map_err(|_| invalid);
    };
    let (whole, fraction) = match xad.split_once('.') {
        Some((a, b)) if digits(b) && b.len() <= DECIMAL_PLACES => (a, b),
        Some(_) => return Err(invalid),
        None => (xad, ""),
    };
    if !digits(whole) {
        return Err(invalid);
    }
    let whole = whole.parse::<u128>().map_err(|_| invalid)?;
    let fraction = format!("{fraction:0<4}")
        .parse::<u128>()
        .map_err(|_| invalid)?;
    whole
        .checked_mul(u128::from(ATOMS_PER_XAD))
        .and_then(|n| n.checked_add(fraction))
        .ok_or(Error("XAD amount overflow"))
}

fn fee_atoms(bid: &str) -> Result<u64> {
    u64::try_from(money(bid)?).map_err(|_| Error("fee overflow"))
}

fn payment_fee(args: &[&str]) -> Result<u64> {
    match args {
        [] => Ok(PAYMENT_FEE),
        [fee] => {
            let atoms = fee_atoms(fee)?;
            if atoms < PAYMENT_FEE {
                return Err(Error("the fee must be at least one atom"));
            }
            Ok(atoms)
        }
        _ => Err(Error("expected a single fee bid")),
    }
}

fn work_level(s: &str) -> Result<WorkLevel> {
    let level = s
        .parse()
        .map_err(|_| Error("expected a work level from 0 to 10"))?;
    WorkLevel::new(level)
}

fn strand(s: &str) -> Result<Strand> {
    Strand::new(
        s.parse()
            .map_err(|_| Error("expected a strand from 0 to 7"))?,
    )
}

fn now() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| Error("system clock before epoch"))
}

fn label(offer: Offer) -> String {
    let id = offer.id();
    format!(
        "{:016x}",
        u64::from_be_bytes(id[..8].try_into().expect("public offer id"))
    )
}

fn find(wallet: &Wallet, id: &str) -> Result<Offer> {
    let mut matches = wallet.offers().filter(|o| label(*o) == id);
    let offer = matches.next().ok_or(Error("unknown offer"))?;
    if matches.next().is_some() {
        return Err(Error("ambiguous offer id"));
    }
    Ok(offer)
}

fn engine(slot: &mut Option<RandomX>) -> Result<&mut RandomX> {
    if slot.is_none() {
        *slot = Some(RandomX::new()?);
    }
    slot.as_mut().ok_or(Error("RandomX unavailable"))
}

pub struct Console {
    network: Network,
    selected: Peer,
    engine: Option<RandomX>,
    merge: Option<(Peer, mining::Work)>,
    wallets: BTreeMap<String, Unlocked>,
    renewals: BTreeMap<(Peer, Strand, xad::Hash), RenewalBatch>,
    ferries: ferries::Ferries,
}

impl Console {
    pub fn new() -> Result<Self> {
        let mut network = Network::default();
        network.add(0, Node::new())?;
        Ok(Self {
            network,
            selected: 0,
            engine: None,
            merge: None,
            wallets: BTreeMap::new(),
            renewals: BTreeMap::new(),
            ferries: Default::default(),
        })
    }

    fn wallet(&self, name: &str) -> Result<&Wallet> {
        self.wallets
            .get(name)
            .map(|item| &item.wallet)
            .ok_or(Error("open the named wallet first"))
    }

    fn recipient(&self, to: &str) -> Result<Address> {
        if let Some(item) = self.wallets.get(to) {
            return Ok(item.wallet.address());
        }
        mining::decode(to, 152)
            .and_then(|bytes| Address::from_bytes(&bytes))
            .map_err(|_| Error("expected an open wallet name or a valid payment address"))
    }

    fn renewal_terms(&self, wallet: &Wallet, args: &[&str]) -> Result<(Address, u64)> {
        let (to, fee) = match args {
            [to @ .., "fee", bid] => (to, fee_atoms(bid)?),
            _ => (args, RENEWAL_FEE),
        };
        if fee < RENEWAL_FEE {
            return Err(Error("the renewal fee must be at least two atoms"));
        }
        let recipient = match to {
            [] => wallet.address(),
            [to] => self.recipient(to)?,
            _ => return Err(Error("expected [TO] [fee FEE] for a renewal")),
        };
        Ok((recipient, fee))
    }

    fn status(&self) -> Result<()> {
        let node = self.network.node(self.selected)?;
        let peers: Vec<_> = self.network.peers(self.selected).collect();
        println!("{PRIVACY_WARNING}");
        if let Some(proof) = node.halt_proof() {
            println!(
                "HALTED on all strands. Verified evidence {}",
                mining::hex(&proof.bytes())
            );
        }
        println!(
            "XAD dev   node {}   peers {:?}   mining off",
            self.selected, peers
        );
        println!(
            "Retained work across all strands   {}",
            node.retained_work()?
        );
        #[cfg(feature = "zerosync")]
        zerosync::status(node);
        println!("strand   height   retained   difficulty   public pool");
        for s in Strand::all() {
            let chain = node.ledger(s);
            println!(
                "{:>6} {:>8} {:>10} {:>12} {:>13}",
                s.index(),
                chain.number(),
                chain.masters().len(),
                chain.difficulty()?,
                node.inventory(s).ids().len()
            );
        }
        println!(
            "{BLOCKS_PER_MONTH} blocks/month   trim at {HISTORY_LIMIT} retained   keep {RETAIN}"
        );
        Ok(())
    }

    fn relay_estimate(&self, strand: Strand, size: &str, level: WorkLevel) -> Result<()> {
        let bytes = size
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or(Error("expected a positive byte count"))?;
        let node = self.network.node(self.selected)?;
        let quote = node.relay_quote(strand, bytes, level)?;
        let fee = quote.minimum_fee;
        let xad = node.ledger(strand).next_scale().format_xad(fee.into());
        println!(
            "Strand {}   public pool {} bytes   base {} bytes   maximum {} bytes",
            strand.index(),
            quote.public_bytes,
            quote.base_bytes,
            quote.limit_bytes
        );
        println!(
            "Local relay estimate for {bytes} bytes at level {}   minimum total bid {xad}   atoms {fee}   evictions {}",
            level.level(),
            quote.evictions
        );
        let batch_fee = fee.max(MIN_BATCH_FEE);
        println!(
            "For a public renewal, bid at least {} atoms.",
            fee.max(RENEWAL_FEE)
        );
        println!(
            "For a {BATCH_SIZE}-member renewal batch, bid at least {batch_fee} atoms in total with at least {RENEWAL_FEE} per member."
        );
        Ok(())
    }

    fn admin(&mut self, words: &[&str]) -> Result<()> {
        match words {
            ["funding"] => {
                println!(
                    "Local {:?}",
                    self.network.node(self.selected)?.funding_mode()
                );
                for peer in self.network.peers(self.selected) {
                    println!(
                        "Peer {peer} {:?}",
                        self.network.funding_mode(self.selected, peer)?
                    );
                }
            }
            ["funding", mode] => {
                let mode = match *mode {
                    "off" => FundingMode::Off,
                    "relay" => FundingMode::Relay,
                    "miner" => FundingMode::Miner,
                    _ => return Err(Error("expected off, relay or miner")),
                };
                self.network.node_mut(self.selected)?.set_funding_mode(mode);
                println!("Funding mode {mode:?}");
            }
            ["fetch-funding", peer, s, h, tx] => {
                let id = mining::decode(tx, 32)?
                    .try_into()
                    .map_err(|_| Error("expected transaction ID"))?;
                self.network.fetch_funding(
                    self.selected,
                    amount(peer)?,
                    strand(s)?,
                    retained(self.network.node(self.selected)?.ledger(strand(s)?), h)?,
                    id,
                )?;
                println!("Funding proof verified");
            }
            ["scale", s] | ["scale", s, _] => {
                let chain = self.network.node(self.selected)?.ledger(strand(s)?);
                let height = schedule(chain, words.get(2).copied())?;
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
            }
            ["trail", s] => {
                let ledger = self.network.node(self.selected)?.ledger(strand(s)?);
                let report = ledger.audit_trail()?;
                println!(
                    "Height {}   checked {} masters   {} payments   {} inputs   {} fee atoms   {} migrated atoms",
                    ledger.number(),
                    report.masters,
                    report.payments,
                    report.inputs,
                    report.fee_atoms,
                    report.migrated_atoms,
                );
                println!(
                    "{} payments needed wider bounds. Separate private receipts can still disagree.",
                    report.widened_payments
                );
            }
            ["spend-pool", s] => {
                let ledger = self.network.node(self.selected)?.ledger(strand(s)?);
                let pool = ledger.spend_pool()?;
                let xad = |n: u64| ledger.next_scale().format_xad(n.into());
                println!(
                    "Before height {}   backing {}   locked rewards {}   locked payments at least {}",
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
                        "Last master moved {} from previous and at least {} from current, before any cut.",
                        xad(debit.previous),
                        xad(debit.current_minimum)
                    );
                }
            }
            ["supply", s, "live"] => {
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
                println!(
                    "Height {}   retained subsidies {}   imported renewals {}   registration burns {}   reduction {}",
                    ledger.number(),
                    xad(live.subsidies),
                    xad(live.imported),
                    xad(live.burned),
                    xad(live.reduction)
                );
                println!(
                    "Previous pool {}   current pool {}   live backing {}",
                    xad(live.previous),
                    xad(live.current),
                    xad(live.remaining())
                );
                if live.imported != 0 {
                    println!(
                        "Prior backing needed for imports and locked subsidies ≥ {}   prior subsidy before burns {}",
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
            }
            ["supply", "all"] => {
                let mut total = 0u128;
                for strand in Strand::all() {
                    let supply = self.network.audit_supply(self.selected, strand)?;
                    total += u128::from(supply.remaining);
                }
                let units = DecimalScale::default();
                let ceiling = u128::from(xad::amount::CAPACITY) * xad::protocol::STRANDS as u128;
                println!(
                    "Live public backing {}   capacity {}",
                    units.format_xad(total),
                    units.format_xad(ceiling)
                );
            }
            ["supply", s] => {
                let strand = strand(s)?;
                let supply = self.network.audit_supply(self.selected, strand)?;
                let ledger = self.network.node(self.selected)?.ledger(strand);
                #[cfg(feature = "paid-checkpoints")]
                println!(
                    "RandomX subsidies {} atoms   ZeroSync subsidies {} atoms",
                    supply.issued - supply.prover_issued,
                    supply.prover_issued
                );
                println!(
                    "Height {}   retained subsidies {}   registration burns {}   remaining {}   last expiry {}   last reduction {} atoms",
                    ledger.number(),
                    supply.issued,
                    supply.burned,
                    supply.remaining,
                    supply.expired,
                    supply.reduced
                );
            }
            ["sale-bound", s, buyers, minimum, args @ ..] => {
                let chain = self.network.node(self.selected)?.ledger(strand(s)?);
                let count = match *buyers {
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
            }
            ["pool", s, h] => {
                let ledger = self.network.node(self.selected)?.ledger(strand(s)?);
                let height = retained(ledger, h)?;
                let pool = ledger
                    .master(height)
                    .ok_or(Error("master outside retained history"))?
                    .pool();
                let remaining = ledger
                    .pool_balance(height)
                    .ok_or(Error("missing pool balance"))?;
                println!(
                    "Master {h}   created {}   remaining {remaining} atoms at height {}",
                    pool.created(),
                    ledger.number()
                );
                let fees = pool.miner_fees();
                let reward = xad::protocol::subsidy(height)
                    .checked_add(fees)
                    .ok_or(Error("miner reward overflow"))?;
                let payments = pool
                    .created()
                    .checked_sub(reward)
                    .and_then(|n| n.checked_sub(pool.prover_reward()))
                    .ok_or(Error("unfunded miner fees"))?;
                #[cfg(feature = "paid-checkpoints")]
                println!("ZeroSync {} atoms", pool.prover_reward());
                println!(
                    "Miner {reward} atoms including {fees} in fees   registration burn {} atoms   backing after miner allocation {payments} atoms",
                    pool.burned()
                );
                for (source, debit) in pool.deductions() {
                    println!(
                        "Deducted {debit} atoms from master {}",
                        block_number(source)
                    );
                }
            }
            ["node", "new", id] => self.network.add(amount(id)?, Node::new())?,
            ["node", "use", id] => {
                let peer = amount(id)?;
                self.network.node(peer)?;
                self.selected = peer;
            }
            ["connect", id] => self.network.connect(self.selected, amount(id)?)?,
            ["connect", id, rtt] => {
                self.network
                    .connect_with_rtt(self.selected, amount(id)?, amount(rtt)?)?
            }
            ["disconnect", id] => self.network.disconnect(self.selected, amount(id)?)?,
            ["tick", ms] => self.network.tick(amount(ms)?)?,
            ["relay", s, bytes] | ["relay", s, bytes, _] => {
                let level = words
                    .get(3)
                    .map(|s| work_level(s))
                    .transpose()?
                    .unwrap_or_default();
                self.relay_estimate(strand(s)?, bytes, level)?;
            }
            ["template", s] => {
                let node = self.network.node(self.selected)?;
                let strand = strand(s)?;
                let (round, peers, reviewed) = node.template_status(strand);
                println!(
                    "Round {round}   qualifying peers {peers}   payments under review {reviewed}"
                );
            }
            ["sample", id, s] => {
                let score = self
                    .network
                    .sample(self.selected, amount(id)?, strand(s)?)?;
                println!(
                    "{} observations, {} basis points",
                    score.observations, score.basis_points
                );
                #[cfg(feature = "zerosync")]
                {
                    let (count, span) = self.network.checkpoint_service(self.selected, amount(id)?);
                    println!("{count} verified checkpoint advances over {span} ms");
                }
            }
            ["sides", s, h] => {
                let strand = strand(s)?;
                let height = retained(self.network.node(self.selected)?.ledger(strand), h)?;
                let sides = self
                    .network
                    .node(self.selected)?
                    .side_confirmations(strand, height)?;
                println!(
                    "{} retained side confirmations   locked by discarded ticket {}",
                    sides.by_strand.iter().sum::<u64>(),
                    sides.locked_by_discarded_ticket
                );
                let chain = self.network.node(self.selected)?.ledger(strand);
                println!(
                    "{} confirmations including {} local   payment target {}   reward target {}",
                    sides.total(),
                    sides.local,
                    xad::protocol::SPEND_AGE,
                    xad::protocol::REWARD_AGE
                );
                let ages = chain.next_spend_ages();
                println!(
                    "Next minimum local ages   payments {}   rewards {}",
                    ages.payment, ages.reward
                );
                for other in Strand::all().into_iter().filter(|s| *s != strand) {
                    println!(
                        "Strand {}   {}",
                        other.index(),
                        sides.by_strand[other.index()]
                    );
                }
            }
            ["sync", id] | ["sync", id, _] => {
                let remote = amount(id)?;
                let selected = words.get(2).map(|s| strand(s)).transpose()?;
                let verifier = engine(&mut self.engine)?;
                let changed = if let Some(s) = selected {
                    self.network
                        .synchronize(self.selected, remote, s, verifier, now()?)?
                } else {
                    self.network
                        .synchronize_all(self.selected, remote, verifier, now()?)?
                };
                println!(
                    "{}",
                    if changed {
                        "Multichain updated"
                    } else {
                        "No chain update"
                    }
                );
                #[cfg(feature = "zerosync")]
                zerosync::status(self.network.node(self.selected)?);
            }
            ["save", name] => files::save(name, self.network.node(self.selected)?)?,
            ["restore", name, id] => {
                let node = files::restore(name, engine(&mut self.engine)?, now()?)?;
                self.network.add(amount(id)?, node)?;
            }
            ["import", name] => {
                let block = files::import(name)?;
                self.network.node_mut(self.selected)?.accept(
                    block,
                    engine(&mut self.engine)?,
                    now()?,
                )?;
            }
            _ => return Err(Error("unknown command or incorrect arguments, type help")),
        }
        Ok(())
    }

    fn set_window(
        &mut self,
        scope: &str,
        limit: &str,
        kind: &str,
        set: fn(&mut Node, Strand, u64) -> Result<()>,
    ) -> Result<()> {
        let heights = if limit == "full" {
            HISTORY_LIMIT
        } else {
            amount(limit)?
        };
        let node = self.network.node_mut(self.selected)?;
        if scope == "all" {
            for s in Strand::all() {
                set(node, s, heights)?;
            }
        } else {
            set(node, strand(scope)?, heights)?;
        }
        println!("{kind} slave window set to {heights} master heights on {scope}");
        Ok(())
    }

    fn storage(&mut self, words: &[&str]) -> Result<()> {
        let local = self.selected;
        match words {
            ["window", scope, limit] => {
                self.set_window(scope, limit, "Payment", Node::set_slave_window)?;
            }
            #[cfg(feature = "paid-checkpoints")]
            ["window", "zerosync", scope, limit] => {
                self.set_window(scope, limit, "ZeroSync", Node::set_zerosync_window)?;
            }
            ["storage", s] => {
                let chain = self.network.node(local)?.ledger(strand(s)?);
                let stats = chain.storage_stats();
                println!(
                    "Window {}   masters {}   compact {}   local slaves {}   pruned slaves {}",
                    chain.slave_window(),
                    stats.masters,
                    stats.compact_masters,
                    stats.local_slaves,
                    stats.pruned_slaves
                );
                println!(
                    "Encoded records {} bytes   complete {} bytes",
                    stats.stored_bytes, stats.original_bytes
                );
                #[cfg(feature = "paid-checkpoints")]
                println!(
                    "ZeroSync window {}   local proofs {}   pruned proofs {}",
                    chain.zerosync_window(),
                    stats.local_zerosync_slaves,
                    stats.pruned_zerosync_slaves
                );
            }
            ["fetch", s, height, index] => {
                let slave = self.network.fetch_slave(
                    local,
                    strand(s)?,
                    retained(self.network.node(local)?.ledger(strand(s)?), height)?,
                    amount(index)? as usize,
                )?;
                println!(
                    "Verified slave {index} at height {height}   {} transactions   {} bytes",
                    slave.transaction_count(),
                    slave.bytes().len()
                );
            }
            ["refill", s, height] => {
                self.network.refill(
                    local,
                    strand(s)?,
                    retained(self.network.node(local)?.ledger(strand(s)?), height)?,
                )?;
                println!("Restored slaves at height {height}");
            }
            ["audit", s] => {
                let report =
                    self.network
                        .audit(local, strand(s)?, engine(&mut self.engine)?, now()?)?;
                println!(
                    "Verified {} masters and {} transactions after height {}",
                    report.verified_blocks,
                    report.verified_transactions,
                    block_number(report.parent_height)
                );
                println!("Parent ID {}", mining::hex(&report.parent));
            }
            _ => return Err(Error("invalid storage command")),
        }
        Ok(())
    }

    fn payments(&mut self, words: &[&str]) -> Result<()> {
        let node = self.network.node(self.selected)?;
        match words {
            ["wallet", action @ ("new" | "open"), name] => {
                if self.wallets.contains_key(*name) {
                    return Err(Error("wallet already open"));
                }
                let item = if *action == "new" {
                    Unlocked::new(name)?
                } else {
                    Unlocked::unlock(name)?
                };
                self.wallets.insert(name.to_string(), item);
            }
            ["wallet", "close", name] => {
                self.wallets
                    .remove(*name)
                    .ok_or(Error("wallet is not open"))?;
            }
            ["work", name] | ["work", name, _] => {
                let wallet = &mut self
                    .wallets
                    .get_mut(*name)
                    .ok_or(Error("wallet is not open"))?
                    .wallet;
                if let Some(level) = words.get(2) {
                    wallet.set_work_level(work_level(level)?);
                }
                let level = wallet.work_level().level();
                if level == 0 {
                    println!(
                        "Wallet {name}   work level 0   no payment PoW   ferry registration requires 12 bits"
                    );
                } else {
                    println!(
                        "Wallet {name}   work level {level}   {}x reference work   resets to 0 on reopen",
                        1u32 << level
                    );
                }
            }
            ["address", name] => println!("{}", mining::hex(&self.wallet(name)?.address().bytes())),
            ["scan-for-scammers", name, s] => {
                scan_wallet(self.wallet(name)?, node.ledger(strand(s)?), None)?;
            }
            ["balance", name, s] => {
                let chain = node.ledger(strand(s)?);
                let value = self.wallet(name)?.balance(chain)?;
                let scale = chain.next_scale();
                println!(
                    "For height {}   {} atoms available ({}), {} total excluding swaps ({})",
                    block_number(chain.next_height()),
                    value.spendable * scale.atoms_per_unit() as u128,
                    scale.format_xad(value.spendable),
                    value.total * scale.atoms_per_unit() as u128,
                    scale.format_xad(value.total)
                );
                println!(
                    "Up to {} in one payment before fees. {} eligible for renewal.",
                    scale.format_xad(value.one_payment),
                    scale.format_xad(value.renewable)
                );
            }
            ["coins", name, s] => {
                let chain = node.ledger(strand(s)?);
                let coins = self.wallet(name)?.coins(chain)?;
                println!("Amounts at height {}", block_number(chain.next_height()));
                if coins.iter().any(|c| c.renewable) {
                    println!(
                        "Last ferry registration height for matching {}. Use renew-public to renew independently and reveal the amount. Either must confirm by the last spend height.",
                        block_number(chain.last_ferry_snapshot())
                    );
                }
                for coin in coins {
                    println!(
                        "height {} index {}   {} atoms ({})   {}   last spend height {}",
                        block_number(coin.id.height),
                        coin.id.index,
                        chain.next_scale().atoms(coin.amount),
                        chain.next_scale().format_xad(coin.amount.into()),
                        if coin.amount == 0 {
                            "rounded to zero"
                        } else if coin.spendable {
                            "available"
                        } else if coin.renewable {
                            "renewable"
                        } else {
                            "waiting for maturity or decoys"
                        },
                        block_number(coin.last_spend_height)
                    );
                }
            }
            ["invoice", name] => {
                println!(
                    "{}",
                    mining::hex(&self.wallet(name)?.funding_invoice().bytes())
                );
            }
            ["funded", name, s] => {
                let coins = self.wallet(name)?.funded_coins(node, strand(s)?)?;
                if coins.is_empty() {
                    println!(
                        "No locally verified unspent receipts. Missing evidence does not imply inflation."
                    );
                } else {
                    println!(
                        "Only the creating payment was checked. These coins are included in the wallet balance."
                    );
                }
                for coin in coins {
                    println!(
                        "height {} index {}   {} atoms with payment proof   spendable {}   batch candidate {}   last spend height {}",
                        block_number(coin.id.height),
                        coin.id.index,
                        coin.amount,
                        coin.spendable,
                        coin.renewable,
                        block_number(coin.last_spend_height)
                    );
                }
            }
            ["pay-funded", from, invoice, s, value, fee @ ..] => {
                let strand = strand(s)?;
                let chain = node.ledger(strand);
                let scale = chain.next_scale();
                let value = scale.exact_units(money(value)?)?;
                let fee = payment_fee(fee)?;
                let payer = self.wallet(from)?;
                let (tx, proof) = if let Some(receiver) = self.wallets.get(*invoice) {
                    payer.send_with_proof(chain, receiver.wallet.address(), value, fee)?
                } else {
                    let invoice = FundingInvoice::from_bytes(&mining::decode(invoice, 184)?)?;
                    payer.send_funded(node, strand, invoice, value, fee)?
                };
                let id = mining::hex(&tx.id());
                let bytes = tx.bytes().len();
                let extra = proof.as_bytes().len();
                self.network.submit_funded(self.selected, tx, proof)?;
                println!("Submitted {id}   payment {bytes} bytes   detached proof {extra} bytes");
            }
            ["pay" | "pay-offline", from, to, s, value, fee @ ..] => {
                let recipient = self.recipient(to)?;
                let tx = self.wallet(from)?.send_atoms(
                    node.ledger(strand(s)?),
                    recipient,
                    money(value)?,
                    payment_fee(fee)?.into(),
                )?;
                self.network.submit(self.selected, tx)?;
            }
            _ => return Err(Error("invalid wallet command")),
        }
        Ok(())
    }

    fn swaps(&mut self, words: &[&str]) -> Result<()> {
        let node = self.network.node(self.selected)?;
        match words {
            ["offer", a, b, x, v, m, y, w, n] => {
                let leg = |s: &str, value: &str, end: &str| -> Result<Leg> {
                    let strand = strand(s)?;
                    let scale = node.ledger(strand).next_scale();
                    Ok(Leg {
                        strand,
                        scale,
                        amount: scale.exact_units(money(value)?)?,
                        refund_at: Leg::refund_height(node.ledger(strand), amount(end)?)?,
                    })
                };
                let first = leg(x, v, m)?;
                let second = leg(y, w, n)?;
                let recipient = self.wallet(b)?.address();
                let source = self
                    .wallets
                    .get_mut(*a)
                    .ok_or(Error("sender wallet is not open"))?;
                let offer = source.wallet.offer_swap(
                    recipient,
                    first,
                    second,
                    node.ledger(first.strand),
                    node.ledger(second.strand),
                )?;
                source.save()?;
                println!("Offer {}", label(offer));
            }
            ["accept", name, from, id] => {
                let offer = find(self.wallet(from)?, id)?;
                let dest = self
                    .wallets
                    .get_mut(*name)
                    .ok_or(Error("recipient wallet is not open"))?;
                dest.wallet.accept_swap(
                    offer,
                    node.ledger(offer.first.strand),
                    node.ledger(offer.second.strand),
                )?;
                dest.save()?;
            }
            ["offers", name] => {
                for offer in self.wallet(name)?.offers() {
                    let a = offer.first;
                    let b = offer.second;
                    let first = a.scale;
                    let second = b.scale;
                    println!(
                        "{}   strand {} {} atoms ({}) by {}   strand {} {} atoms ({}) by {}",
                        label(offer),
                        a.strand.index(),
                        first.atoms(a.units(first)?),
                        first.format_xad(a.units(first)?.into()),
                        block_number(a.refund_at),
                        b.strand.index(),
                        second.atoms(b.units(second)?),
                        second.format_xad(b.units(second)?.into()),
                        block_number(b.refund_at)
                    );
                }
            }
            ["swap", name, id] | ["fund" | "claim" | "refund", name, id, ..] => {
                let item = self
                    .wallets
                    .get_mut(*name)
                    .ok_or(Error("wallet is not open"))?;
                let offer = find(&item.wallet, id)?;
                let a = node.ledger(offer.first.strand);
                let b = node.ledger(offer.second.strand);
                let id = offer.id();
                if words[0] == "swap" {
                    let status = item.wallet.swap_status(id, a, b)?;
                    item.save()?;
                    println!(
                        "First leg {:?}, second leg {:?}",
                        status.first, status.second
                    );
                } else {
                    let fee = match (words[0], &words[3..]) {
                        ("fund", []) => item.wallet.prepared_swap_fee(id)?.unwrap_or(PAYMENT_FEE),
                        (_, args) => payment_fee(args)?,
                    };
                    let tx = match words[0] {
                        "fund" => item.wallet.fund_swap(id, a, b, fee)?,
                        "claim" => item.wallet.claim_swap(id, a, b, fee)?,
                        _ => item.wallet.refund_swap(id, a, b, fee)?,
                    };
                    item.save()?;
                    let strand = tx.strand().index();
                    self.network.submit(self.selected, tx)?;
                    println!("Submitted swap {} on strand {strand}.", words[0]);
                }
            }
            _ => return Err(Error("invalid swap command")),
        }
        Ok(())
    }

    pub fn command(&mut self, words: &[&str]) -> Result<()> {
        let selected = self.selected;
        let node = self.network.node(selected)?;
        let before = Strand::all().map(|s| (node.ledger(s).height(), node.ledger(s).tip()));
        self.execute(words)?;
        self.renewals.retain(|(peer, strand, _), batch| {
            self.network
                .node(*peer)
                .is_ok_and(|node| batch.refresh(node.ledger(*strand)))
        });
        self.refresh_ferries()?;
        let node = self.network.node(self.selected)?;
        for strand in Strand::all() {
            let chain = node.ledger(strand);
            let (height, tip) = before[strand.index()];
            let switched = selected != self.selected;
            let refilled = matches!(words, ["refill", s, _] if self::strand(s) == Ok(strand));
            let changed = switched || refilled || tip != chain.tip();
            for (name, unlocked) in &self.wallets {
                let opened = matches!(words, ["wallet", "new" | "open", id] if *id == name);
                if !changed && !opened {
                    continue;
                }
                // On an extension only announce new debits. On replacement
                // or reopen the owner should review the entire retained view.
                let after = if opened || switched || chain.block_id(height) != Some(tip) {
                    0
                } else {
                    height
                };
                if let Err(error) = scan_wallet(&unlocked.wallet, chain, Some(after)) {
                    eprintln!(
                        "Wallet warning on strand {} — scan incomplete ({error})",
                        strand.index()
                    );
                }
            }
        }
        Ok(())
    }

    fn execute(&mut self, words: &[&str]) -> Result<()> {
        match words {
            [] => Ok(()),
            ["help"] => {
                println!(
                    "{PRIVACY_WARNING}\nData directory  {}\n{HELP}",
                    files::DATA_DIR
                );
                #[cfg(feature = "zerosync")]
                zerosync::help();
                Ok(())
            }
            ["status"] => self.status(),
            #[cfg(feature = "zerosync")]
            ["zerosync", rest @ ..] => self.zerosync(rest),
            ["prove-exclusion", name, s] => {
                let chain = self.network.node(self.selected)?.ledger(strand(s)?);
                let wallet = self.wallet(name)?;
                for (id, _) in chain.outputs() {
                    if let Ok(proof) = wallet.prove_exclusion(chain, id) {
                        println!(
                            "Sharing this proof publicly links output {}:{} to its key image.",
                            block_number(id.height),
                            id.index
                        );
                        println!("{}", mining::hex(&proof.bytes()));
                        return Ok(());
                    }
                }
                Err(Error("no provable exclusion in retained history"))
            }
            ["report-proof", hex] => {
                let proof = SafetyProof::from_bytes(&mining::decode(hex, 202)?)?;
                let count = self.network.report(self.selected, proof)?;
                println!(
                    "Verified safety proof. {count} additional nodes halted across all strands."
                );
                Ok(())
            }
            ["merge", rest @ ..] => self.mining(rest),
            ["renew", args @ ..] => self.start_renewal(args),
            ["ferry", args @ ..] => self.ferry(args),
            [cmd, ..] if cmd.starts_with("renew-") => self.renew(words),
            ["window" | "storage" | "fetch" | "refill" | "audit", ..] => self.storage(words),
            [
                "wallet" | "work" | "address" | "balance" | "coins" | "scan-for-scammers" | "pay"
                | "pay-offline" | "invoice" | "funded" | "pay-funded",
                ..,
            ] => self.payments(words),
            [
                "offer" | "accept" | "offers" | "swap" | "fund" | "claim" | "refund",
                ..,
            ] => self.swaps(words),
            _ => self.admin(words),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payments_and_renewals_share_a_checked_address_parser() -> Result<()> {
        let console = Console::new()?;
        let address = Wallet::new().address();
        let hex = mining::hex(&address.bytes());
        assert!(console.recipient(&hex)? == address);
        for invalid in [
            "missing-wallet",
            "00",
            &hex[2..],
            &format!("{hex}00"),
            &"00".repeat(152),
        ] {
            assert!(console.recipient(invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn relay_estimates_parse_bytes_and_optional_work_without_a_wallet() -> Result<()> {
        let mut console = Console::new()?;
        console.command(&["relay", "2", "15000"])?;
        console.command(&["relay", "7", "409804", "10"])?;
        for bad in [
            &["relay", "8", "15000"][..],
            &["relay", "2", "0"],
            &["relay", "2", "-1"],
            &["relay", "2", "1.5KB"],
            &["relay", "2", "18446744073709551616"],
            &["relay", "2", "15000", "11"],
            &["relay", "2", "15000", "-1"],
            &["relay", "2", "15000", "2", "3"],
        ] {
            assert!(console.command(bad).is_err());
        }
        let node = console.network.node(console.selected)?;
        assert!(node.inventory(Strand::new(2)?).ids().is_empty());
        assert!(node.inventory(Strand::new(7)?).ids().is_empty());
        Ok(())
    }

    #[test]
    fn fee_bids_are_exact_positive_atoms() {
        assert_eq!(payment_fee(&[]), Ok(PAYMENT_FEE));
        assert_eq!(payment_fee(&["1"]), Ok(1));
        assert_eq!(payment_fee(&["0.0007XAD"]), Ok(7));
        assert_eq!(payment_fee(&["25"]), Ok(25));
        assert_eq!(payment_fee(&["18446744073709551615"]), Ok(u64::MAX));
        for bid in ["0", "0.0000XAD", "-1", "0.00001XAD", "18446744073709551616"] {
            assert!(payment_fee(&[bid]).is_err());
        }
        assert!(payment_fee(&["5", "10"]).is_err());
    }

    #[test]
    fn renewal_fee_bids_are_explicit_and_independent_of_destination() -> Result<()> {
        let console = Console::new()?;
        let owner = Wallet::new();
        let other = Wallet::new().address();
        let hex = mining::hex(&other.bytes());
        for (args, address, amount) in [
            (vec![], owner.address(), 2),
            (vec![hex.as_str()], other, 2),
            (vec!["fee", "2"], owner.address(), 2),
            (vec![hex.as_str(), "fee", "0.0015XAD"], other, 15),
        ] {
            let (to, fee) = console.renewal_terms(&owner, &args)?;
            assert!(to == address);
            assert_eq!(fee, amount);
        }
        assert!(console.renewal_terms(&owner, &[&hex, "2"]).is_err());
        assert!(console.renewal_terms(&owner, &["fee", "0"]).is_err());
        assert!(console.renewal_terms(&owner, &["fee", "1"]).is_err());
        assert!(
            console
                .renewal_terms(&owner, &[&hex, "fee", "0.0001XAD"])
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn schedule_previews_the_first_reset_without_mining() {
        let ledger = Ledger::new(Strand::new(0).unwrap());
        let last = schedule(&ledger, Some("691200")).unwrap();
        let first = schedule(&ledger, Some("after-cut")).unwrap();
        assert_eq!(last, HISTORY_LIMIT);
        assert_eq!(first, xad::protocol::next_height(last));
        assert_eq!(block_number(first), 1);
        assert_eq!(xad::protocol::subsidy(first), xad::protocol::TAIL_SUBSIDY);
        assert!(schedule(&ledger, Some("691201")).is_err());
        assert_eq!(schedule(&ledger, Some("0")), Ok(0));
        assert_eq!(ledger.number(), 0);
        assert_eq!(ledger.resolve_number(1), None);
    }

    #[test]
    fn amounts_are_exact_to_four_places() {
        assert_eq!(money("0.0001XAD"), Ok(1));
        assert_eq!(money("0.6XAD"), Ok(6000));
        assert_eq!(money("26.4XAD"), Ok(264000));
        assert_eq!(money("1XAD"), Ok(10_000));
        assert_eq!(money("5"), Ok(5));
        assert_eq!(DecimalScale::default().format_xad(1), "0.0001 XAD");
        for bad in [
            "0.00001XAD",
            "1.00000XAD",
            "1.000000000001XAD",
            "-1XAD",
            "1.0",
        ] {
            assert!(money(bad).is_err());
        }
    }
}
