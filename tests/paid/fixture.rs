// The signed batch starts with the unpaid genesis settlement on strand 0.
// The remaining masters mine independently, leaving the paying strand idle.
use xad::Result;
use xad::block::Block;
use xad::codec::{Decode, Reader};
use xad::node::Node;
use xad::ticket::RandomX;
use xad::zerosync::MIN_CHECKPOINT_MASTERS;

pub const NOW: u64 = 1_800_000_000;
pub const BATCH: &[u8] = include_bytes!("slaves/batch.blocks");
pub const NEXT: &[u8] = include_bytes!("slaves/twenty.packet");

pub fn blocks() -> Result<Vec<Block>> {
    let mut input = Reader::new(BATCH);
    let blocks = (0..MIN_CHECKPOINT_MASTERS)
        .map(|_| Block::decode(&mut input))
        .collect::<Result<_>>()?;
    assert_eq!(input.remaining(), 0);
    Ok(blocks)
}

pub fn replay(node: &mut Node, rx: &mut RandomX) -> Result<()> {
    for block in blocks()? {
        node.accept(block, rx, NOW)?;
    }
    Ok(())
}
