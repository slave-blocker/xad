//! Public development blocks in dependency order. Ignore the witness's
//! claimed work and tips. Only Node::accept can advance the sample node.
use xad::Result;
use xad::block::Block;
use xad::codec::{Decode, Reader};
use xad::node::Node;
use xad::ticket::RandomX;

pub const NOW: u64 = 1_800_000_000;

pub fn blocks() -> Result<Vec<Block>> {
    decode(include_bytes!("fifteen.xadref"), 15)
}

pub fn decode(bytes: &[u8], expected: u32) -> Result<Vec<Block>> {
    let mut reader = Reader::new(bytes);
    assert_eq!(reader.take(8)?, b"XADref01");
    let count = u32::decode(&mut reader)?;
    assert_eq!(count, expected);
    reader.take(16 + 8 * 32)?;
    let mut blocks = Vec::new();
    for _ in 0..count {
        let size = u32::decode(&mut reader)? as usize;
        blocks.push(Block::from_bytes(reader.take(size)?)?);
    }
    assert_eq!(reader.remaining(), 0);
    Ok(blocks)
}

pub fn replay(
    node: &mut Node,
    engine: &mut RandomX,
    blocks: impl IntoIterator<Item = Block>,
) -> Result<()> {
    for block in blocks {
        node.accept(block, engine, NOW)?;
    }
    Ok(())
}
