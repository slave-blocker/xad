#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../../src/zerosync/protocol.rs"]
mod protocol;

use protocol::conservation::{self, AUDIT_LEN, Audit, CLAIM_LEN, Endpoints, Replay};
use protocol::money::{BOOK_LEN, Book, ROW_LEN, Row};
use protocol::paid::{ADDRESS, MIN_CHECKPOINT_MASTERS, PAID_LEN, new_masters};
use protocol::{JOURNAL_LEN, RECORD_LEN, Record, STRANDS, State};
use risc0_zkvm::guest::env;

risc0_zkvm::guest::entry!(main);

fn read<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    env::read_slice(&mut bytes);
    bytes
}

fn main() {
    match read::<4>() {
        conservation::PROVE_AUDIT => prove_conservation(),
        conservation::PROVE_CHECKPOINT => checkpoint(),
        _ => panic!("unknown proof type"),
    }
}

fn prove_conservation() {
    let claim = read::<CLAIM_LEN>();
    let (_, _, starts, audit) = Audit::read_claim(&claim).unwrap();
    let count = new_masters(&starts, &audit.end).unwrap();
    assert_eq!(audit.amount, count);
    assert!((MIN_CHECKPOINT_MASTERS..=protocol::money::MAX_BONUS).contains(&count));
    let mut endpoints = Endpoints::default();
    for (i, &start) in starts.iter().enumerate() {
        if audit.end[i] == start {
            continue;
        }
        let first = read::<32>();
        let opening = Book::read(&read::<BOOK_LEN>()).unwrap();
        let mut replay = Replay::new(opening, first);
        for height in start + 1..=audit.end[i] {
            replay
                .push(i, height, &Row::read(&read::<ROW_LEN>()))
                .unwrap();
        }
        endpoints.record(i, first, replay.finish());
    }
    assert_eq!(endpoints.root(), audit.root);
    env::commit_slice(&claim);
}

fn checkpoint() {
    let previous = read::<PAID_LEN>();
    let (image, mut state) = State::read(&previous[..JOURNAL_LEN]).unwrap();
    let old = Audit::read(&previous[JOURNAL_LEN + ADDRESS..]).unwrap();
    if state.count == 0 {
        assert_eq!(old, Audit::empty([0; STRANDS]));
    } else {
        env::verify(image, &previous).unwrap();
    }
    let payee = read::<ADDRESS>();
    let record = Record::read(&read::<RECORD_LEN>()).unwrap();
    let audit = Audit::read(&read::<AUDIT_LEN>()).unwrap();
    let view = &record.view.heights;
    let covered = new_masters(&state.last.view.heights, view).unwrap();
    let starts = audit.check(&old.end, view, covered).unwrap();
    if audit.amount != 0 {
        env::verify(image, &audit.claim(image, state.id(), &starts)).unwrap();
    }
    state.paid_append(record, &payee, &audit).unwrap();
    env::commit_slice(&state.paid_journal(image, &payee, &audit));
}
