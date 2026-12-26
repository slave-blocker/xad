#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../../src/zerosync/protocol.rs"]
mod protocol;

use protocol::{JOURNAL_LEN, MAX_BATCH, RECORD_LEN, Record, State};
use risc0_zkvm::guest::env;

risc0_zkvm::guest::entry!(main);

fn main() {
    let mut journal = [0u8; JOURNAL_LEN];
    env::read_slice(&mut journal);
    let (image, mut state) = State::read(&journal).unwrap();
    // The host pins the image and network in the final journal. Recursion
    // preserves both fields and consumes the complete prior journal.
    if state.count != 0 {
        env::verify(image, &journal).unwrap();
    }
    let mut size = [0u32];
    env::read_slice(&mut size);
    let count = size[0] as usize;
    assert!((1..=MAX_BATCH).contains(&count));
    for _ in 0..count {
        let mut bytes = [0u8; RECORD_LEN];
        env::read_slice(&mut bytes);
        state.append(Record::read(&bytes).unwrap()).unwrap();
    }
    env::commit_slice(&state.journal(image));
}
