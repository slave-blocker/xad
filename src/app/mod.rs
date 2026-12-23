mod files;
mod mining;

use files::Unlocked;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};
use xad::amount::DecimalScale;
use xad::codec::{Decode, Encode};
use xad::ledger::Ledger;
use xad::network::Network;
use xad::node::{FundingMode, Node};
use xad::protocol::{
    ATOMS_PER_XAD, BLOCKS_PER_MONTH, DECIMAL_PLACES, HISTORY_LIMIT, RETAIN, Strand, first_retained,
};
use xad::relay::Peer;
use xad::ticket::RandomX;
use xad::transaction::{BATCH_SIZE, FundingInvoice, RenewalBatch, RenewalSubmission};
use xad::wallet::{
    SaleBound, Wallet, sale_bound,
    swap::{Leg, Offer},
};
use xad::{Error, Result, SafetyProof};

pub const PRIVACY_WARNING: &str =
    "Renewals require a full batch. All 64 submissions together reveal the total before mining.";

fn scan_wallet(wallet: &Wallet, chain: &Ledger, automatic_after: Option<u64>) -> Result<()> {
    let strand = chain.strand().index();
    let tip = chain.height();
    let report = wallet.scan_report(chain)?;
    let first = first_retained(tip);
    if first > first_retained(automatic_after.unwrap_or(0)) {
        eprintln!(
            "Strand {strand} retains outputs from height {first}. Spends of older outputs can be missing from this review."
        );
    }
    if let Some(after) = automatic_after {
        if report
            .ordinary_spends
            .keys()
            .next_back()
            .is_some_and(|&h| h > after)
        {
            eprintln!(
                "Wallet spending on strand {strand}. Review with scan-for-scammers NAME {strand}, including expected self-transfers."
            );
        }
    } else {
        println!(
            "Strand {strand}   {} pruned masters with retained payment records",
            report.pruned_masters
        );
        for (height, count) in &report.ordinary_spends {
            println!("Height {height}   payment inputs spent {count}");
        }
    }
    match report.warning {
        Some(warning) => eprintln!(
            "Wallet warning on strand {strand} at height {} (tip {tip}) — {}. Review locally. This does not identify a thief.",
            warning.height, warning.reason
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
  scale STRAND [HEIGHT]              Show cutoff epoch, next cut and issuance reserve
  supply STRAND                      Replay public pools and show issuance, remaining and losses
  trail STRAND                       Check distinct sources and shared funding on retained payments
  spend-pool STRAND                  Show spend ceilings and minimum timed holds
  pool STRAND HEIGHT                 Show a pool and its source deductions
  node new ID | node use ID          Create or select a local node
  connect ID [RTT_MS] | disconnect ID  Manage a simulated direct link
  sample ID STRAND                   Compare public mempools
  template STRAND                    Show signed round, peers and reserved payments
  tick MILLISECONDS                  Advance relay and five-second template rounds
  sync ID [STRAND]                   Compare linked histories across all strands
  sides STRAND HEIGHT                Show direct and indirect side confirmations
  window STRAND|all HEIGHTS|full     Keep slaves for the newest N masters
  storage STRAND                     Show local records and pruned slaves
  fetch STRAND HEIGHT INDEX          Verify one slave without caching it
  refill STRAND HEIGHT               Restore bodies inside a widened window
  audit STRAND                       Recheck full proofs using linked peers
  save NAME | restore NAME NEW_ID    Write or reopen a local snapshot
  merge prepare SEED_HEX             Create an XAD commitment for add_aux_pow
  merge load DIFF_HEX BLOCK HASHING  Check the Monero template and hashing blob (hex)
  merge try NAME NONCE               Try one decimal u32 nonce for the open wallet
  import NAME                        Verify a block in .xad-expiry/blocks/
  wallet new NAME | wallet open NAME | wallet close NAME
  balance NAME STRAND | coins NAME STRAND
  scan-for-scammers NAME STRAND      Review confirmed spending and check payment backing
  prove-exclusion NAME STRAND        Print proof of a spent image outside its source ring
  report-proof HEX                   Verify and relay evidence, halting nodes that confirm it
  sale-bound STRAND BUYERS|any MIN_AMOUNT [FIRST LAST] [bodies]
                                     Add bodies to use retained per-payment records
  funding [off|relay|miner]          Show capabilities or opt in on this node
  invoice NAME                       Print a private single-use funding invoice
  pay-funded FROM NAME|HEX STRAND AMOUNT FEE  Submit a payment with a separate proof
  funded NAME STRAND                 List checked unspent receipts only
  fetch-funding ID STRAND HEIGHT TXID  Check a linked peer's confirmed proof
  pay FROM TO STRAND AMOUNT FEE      Send a compact payment with the conservation proof
  pay-offline FROM TO STRAND AMOUNT FEE  Alias for pay. All payments support offline assembly
  renew-share NAME STRAND HEIGHT INDEX  Print one masked renewal submission
  renew-add HEX                      Check and add one submission to a local batch
  renew-submit STRAND DIRECTORY      Verify and relay a complete batch
  renew-drop STRAND DIRECTORY        Discard an unfinished local batch
  offer FROM TO SEND_STRAND AMOUNT DEADLINE RECEIVE_STRAND AMOUNT DEADLINE
  accept NAME FROM OFFER_ID          Accept a local swap offer
  offers NAME | swap NAME OFFER_ID   List offers or refresh settlement state
  fund NAME OFFER_ID FEE | claim NAME OFFER_ID FEE | refund NAME OFFER_ID FEE
  help | quit

Use integer atoms (1 = 0.0001 XAD) or exact XAD (e.g. 0.6XAD) for amounts and fees.
Deadlines are absolute strand heights.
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
        })
    }

    fn wallet(&self, name: &str) -> Result<&Wallet> {
        self.wallets
            .get(name)
            .map(|item| &item.wallet)
            .ok_or(Error("open the named wallet first"))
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
            "Cumulative work across all strands   {}",
            node.cumulative_work()?
        );
        println!("strand   height   retained   difficulty   public pool");
        for s in Strand::all() {
            let chain = node.ledger(s);
            println!(
                "{:>6} {:>8} {:>10} {:>12} {:>13}",
                s.index(),
                chain.height(),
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
                    amount(h)?,
                    id,
                )?;
                println!("Funding proof verified");
            }
            ["scale", s] | ["scale", s, _] => {
                let chain = self.network.node(self.selected)?.ledger(strand(s)?);
                let height = words
                    .get(2)
                    .map(|h| amount(h))
                    .transpose()?
                    .unwrap_or(chain.height() + 1);
                let scale = DecimalScale::at_height(height);
                let next = scale
                    .next_cut_height()
                    .map_or_else(|| "none".into(), |h| h.to_string());
                println!(
                    "Height {height}   epoch {}   decimal places 4   next cutoff {next}   maximum {}   reserve {}   subsidy {}",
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
                    ledger.height(),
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
                    pool.next_height,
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
            ["supply", s] => {
                let ledger = self.network.node(self.selected)?.ledger(strand(s)?);
                let supply = ledger.audit_supply()?;
                println!(
                    "Height {}   issued {}   remaining {}   expired {}   cutoff reductions {} atoms   last cut {} atoms",
                    ledger.height(),
                    supply.issued,
                    supply.remaining,
                    supply.expired,
                    supply.reduced,
                    ledger.next_scale().shortfall()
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
                    [first, last] => Some((amount(first)?, amount(last)?)),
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
                    limit.first, limit.last, limit.payments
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
                let height = amount(h)?;
                let pool = ledger
                    .master(height)
                    .ok_or(Error("master outside retained history"))?
                    .pool();
                let remaining = ledger
                    .pool_balance(height)
                    .ok_or(Error("missing pool balance"))?;
                println!(
                    "Master {height}   created {}   remaining {remaining} atoms at height {}",
                    pool.created(),
                    ledger.height()
                );
                let fees = ledger.master_fees(height)?;
                let reward = xad::protocol::subsidy(height)
                    .checked_add(fees)
                    .ok_or(Error("miner reward overflow"))?;
                let payments = pool
                    .created()
                    .checked_sub(reward)
                    .ok_or(Error("unfunded miner fees"))?;
                println!(
                    "Miner {reward} atoms including {fees} in fees   backing after miner allocation {payments} atoms"
                );
                for (source, debit) in pool.deductions() {
                    println!("Deducted {debit} atoms from master {source}");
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
            ["template", s] => {
                let (round, peers, reserved) = self
                    .network
                    .node(self.selected)?
                    .template_status(strand(s)?);
                println!("Round {round}   qualifying peers {peers}   reserved payments {reserved}");
            }
            ["sample", id, s] => {
                let score = self
                    .network
                    .sample(self.selected, amount(id)?, strand(s)?)?;
                println!(
                    "{} observations, {} basis points",
                    score.observations, score.basis_points
                );
            }
            ["sides", s, h] => {
                let strand = strand(s)?;
                let height = amount(h)?;
                let sides = self
                    .network
                    .node(self.selected)?
                    .side_confirmations(strand, height)?;
                println!(
                    "{} retained side confirmations   locked by discarded ticket {}",
                    sides.by_strand.iter().sum::<u64>(),
                    sides.locked_by_discarded_ticket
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
                        "No update"
                    }
                );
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

    fn storage(&mut self, words: &[&str]) -> Result<()> {
        let local = self.selected;
        match words {
            ["window", scope, limit] => {
                let heights = if *limit == "full" {
                    HISTORY_LIMIT
                } else {
                    amount(limit)?
                };
                let node = self.network.node_mut(local)?;
                if *scope == "all" {
                    for s in Strand::all() {
                        node.set_slave_window(s, heights)?;
                    }
                } else {
                    node.set_slave_window(strand(scope)?, heights)?;
                }
                println!("Slave window set to {heights} master heights on {scope}");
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
            }
            ["fetch", s, height, index] => {
                let slave = self.network.fetch_slave(
                    local,
                    strand(s)?,
                    amount(height)?,
                    amount(index)? as usize,
                )?;
                println!(
                    "Verified slave {index} at height {height}   {} transactions   {} bytes",
                    slave.transaction_count(),
                    slave.bytes().len()
                );
            }
            ["refill", s, height] => {
                self.network.refill(local, strand(s)?, amount(height)?)?;
                println!("Restored slaves at height {height}");
            }
            ["audit", s] => {
                let report =
                    self.network
                        .audit(local, strand(s)?, engine(&mut self.engine)?, now()?)?;
                println!(
                    "Verified {} masters and {} transactions after height {}",
                    report.verified_blocks, report.verified_transactions, report.parent_height
                );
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
            ["scan-for-scammers", name, s] => {
                scan_wallet(self.wallet(name)?, node.ledger(strand(s)?), None)?;
            }
            ["balance", name, s] => {
                let chain = node.ledger(strand(s)?);
                let value = self.wallet(name)?.balance(chain)?;
                let scale = chain.next_scale();
                println!(
                    "For height {}   {} atoms available ({}), {} total excluding swaps ({})",
                    chain.height() + 1,
                    value.spendable * scale.atoms_per_unit() as u128,
                    scale.format_xad(value.spendable),
                    value.total * scale.atoms_per_unit() as u128,
                    scale.format_xad(value.total)
                );
                println!(
                    "Up to {} in one payment before fees. {} in potential batch inputs.",
                    scale.format_xad(value.one_payment),
                    scale.format_xad(value.renewable)
                );
            }
            ["coins", name, s] => {
                let chain = node.ledger(strand(s)?);
                let coins = self.wallet(name)?.coins(chain)?;
                println!("Amounts at height {}", chain.height() + 1);
                for coin in coins {
                    println!(
                        "height {} index {}   {} atoms ({})   {}   last spend height {}",
                        coin.id.height,
                        coin.id.index,
                        chain.next_scale().atoms(coin.amount),
                        chain.next_scale().format_xad(coin.amount.into()),
                        if coin.amount == 0 {
                            "rounded to zero"
                        } else if coin.spendable {
                            "available"
                        } else if coin.renewable {
                            "batch candidate"
                        } else {
                            "waiting for maturity or decoys"
                        },
                        coin.last_spend_height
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
                        coin.id.height,
                        coin.id.index,
                        coin.amount,
                        coin.spendable,
                        coin.renewable,
                        coin.last_spend_height
                    );
                }
            }
            ["pay-funded", from, invoice, s, value, fee] => {
                let strand = strand(s)?;
                let chain = node.ledger(strand);
                let scale = chain.next_scale();
                let value = scale.exact_units(money(value)?)?;
                let fee = scale.exact_units(money(fee)?)?;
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
            ["pay" | "pay-offline", from, to, s, value, fee] => {
                let recipient = self.wallet(to)?.address();
                let tx = self.wallet(from)?.send_atoms(
                    node.ledger(strand(s)?),
                    recipient,
                    money(value)?,
                    money(fee)?,
                )?;
                self.network.submit(self.selected, tx)?;
            }
            ["renew-share", name, s, height, index] => {
                let chain = node.ledger(strand(s)?);
                let id = xad::protocol::OutputId {
                    height: amount(height)?,
                    index: amount(index)?
                        .try_into()
                        .map_err(|_| Error("invalid output index"))?,
                };
                let submission = self.wallet(name)?.renewal_submission(chain, id)?;
                println!("{}", mining::hex(&submission.bytes()));
            }
            ["renew-add", hex] => {
                let submission = RenewalSubmission::from_bytes(&mining::decode(hex, 32 * 1024)?)?;
                let strand = submission.strand();
                let directory = submission.directory();
                let key = (self.selected, strand, directory);
                let chain = node.ledger(strand);
                let batch = if let Some(batch) = self.renewals.get_mut(&key) {
                    batch.append(chain, submission)?;
                    batch
                } else {
                    if self.renewals.len() >= 32 {
                        return Err(Error("local renewal queue full"));
                    }
                    let mut batch = RenewalBatch::new(directory);
                    batch.append(chain, submission)?;
                    self.renewals.entry(key).or_insert(batch)
                };
                println!(
                    "Directory {}   {} of {BATCH_SIZE} checked",
                    mining::hex(&directory),
                    batch.count()
                );
            }
            [cmd @ ("renew-submit" | "renew-drop"), s, hex] => {
                let directory = mining::decode(hex, 32)?
                    .try_into()
                    .map_err(|_| Error("invalid directory"))?;
                let key = (self.selected, strand(s)?, directory);
                let batch = self
                    .renewals
                    .get(&key)
                    .ok_or(Error("unknown renewal directory"))?;
                if *cmd == "renew-submit" {
                    let tx = batch.settle(node.ledger(key.1))?;
                    let total = tx.scale().format_xad(tx.migration().into());
                    self.network.submit(self.selected, tx)?;
                    println!("Batch total {total} across {BATCH_SIZE} renewals.");
                }
                self.renewals.remove(&key);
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
                        refund_at: amount(end)?,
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
                    let first = node.ledger(a.strand).next_scale();
                    let second = node.ledger(b.strand).next_scale();
                    println!(
                        "{}   strand {} {} atoms ({}) by {}   strand {} {} atoms ({}) by {}",
                        label(offer),
                        a.strand.index(),
                        first.atoms(a.units(first)?),
                        first.format_xad(a.units(first)?.into()),
                        a.refund_at,
                        b.strand.index(),
                        second.atoms(b.units(second)?),
                        second.format_xad(b.units(second)?.into()),
                        b.refund_at
                    );
                }
            }
            ["swap", name, id] | ["fund" | "claim" | "refund", name, id, _] => {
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
                    let own_first = offer.initiated_by(item.wallet.address());
                    let spending = if own_first == (words[0] == "claim") {
                        b
                    } else {
                        a
                    };
                    let fee = spending.next_scale().exact_units(money(words[3])?)?;
                    let tx = match words[0] {
                        "fund" => item.wallet.fund_swap(id, a, b, fee)?,
                        "claim" => item.wallet.claim_swap(id, a, b, fee)?,
                        _ => item.wallet.refund_swap(id, a, b, fee)?,
                    };
                    item.save()?;
                    let total = tx.scale().format_xad(tx.migration().into());
                    self.network.submit(self.selected, tx)?;
                    println!("Batch total {total} across {BATCH_SIZE} renewals.");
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
                println!("{PRIVACY_WARNING}\n{HELP}");
                Ok(())
            }
            ["status"] => self.status(),
            ["prove-exclusion", name, s] => {
                let chain = self.network.node(self.selected)?.ledger(strand(s)?);
                let wallet = self.wallet(name)?;
                for (id, _) in chain.outputs() {
                    if let Ok(proof) = wallet.prove_exclusion(chain, id) {
                        println!(
                            "Sharing this proof publicly links output {}:{} to its key image.",
                            id.height, id.index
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
            ["window" | "storage" | "fetch" | "refill" | "audit", ..] => self.storage(words),
            [
                "wallet" | "balance" | "coins" | "scan-for-scammers" | "pay" | "pay-offline"
                | "renew-share" | "renew-add" | "renew-submit" | "renew-drop" | "invoice"
                | "funded" | "pay-funded",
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
