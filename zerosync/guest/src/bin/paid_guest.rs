#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../../src/zerosync/protocol.rs"]
mod protocol;

use protocol::paid::{ADDRESS, PAID_LEN};
use protocol::{JOURNAL_LEN, RECORD_LEN, Record, State};
use risc0_zkvm::guest::env;

risc0_zkvm::guest::entry!(main);

fn main() {
    let mut previous = [0; PAID_LEN];
    env::read_slice(&mut previous);
    let (image, mut state) = State::read(&previous[..JOURNAL_LEN]).unwrap();
    if state.count != 0 {
        env::verify(image, &previous).unwrap();
    }
    let mut payee = [0; ADDRESS];
    env::read_slice(&mut payee);
    let mut bytes = [0; RECORD_LEN];
    env::read_slice(&mut bytes);
    state
        .paid_append(Record::read(&bytes).unwrap(), &payee)
        .unwrap();
    env::commit_slice(&state.paid_journal(image, &payee));
}
