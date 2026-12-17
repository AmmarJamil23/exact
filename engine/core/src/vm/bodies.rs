//! Exact membership for a product's sorted Contract bodies (LLP 1172.008.002 D1).
//! Each block stores its first wire in full. Every other wire borrows a prefix
//! and suffix from that wire, so lookup never has to reconstruct a buffer.
use alloc::{collections::BTreeSet, vec::Vec};

const BLOCK: usize = 32;

fn put(bytes: &mut Vec<u8>, size: usize) {
    if size < 255 {
        bytes.push(size as u8);
    } else {
        bytes.push(255);
        bytes.extend_from_slice(&(size as u32).to_le_bytes());
    }
}

/// Build the directory and byte stream together. Plan ranges have u32 lengths.
pub fn encode(bodies: &BTreeSet<&[u8]>) -> Result<(Vec<u32>, Vec<u8>), &'static str> {
    let mut blocks = Vec::new();
    let mut bytes = Vec::new();
    let mut first = &[][..];
    for (i, &wire) in bodies.iter().enumerate() {
        u32::try_from(wire.len()).map_err(|_| "linked body exceeds 4 GiB")?;
        if i % BLOCK == 0 {
            blocks.push(u32::try_from(bytes.len()).map_err(|_| "linked body index exceeds 4 GiB")?);
            put(&mut bytes, wire.len());
            bytes.extend_from_slice(wire);
            first = wire;
        } else {
            let prefix = wire.iter().zip(first).take_while(|(a, b)| a == b).count();
            let suffix = wire[prefix..]
                .iter()
                .rev()
                .zip(first.iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            let middle = &wire[prefix..wire.len() - suffix];
            put(&mut bytes, prefix);
            put(&mut bytes, suffix);
            put(&mut bytes, middle.len());
            bytes.extend_from_slice(middle);
        }
    }
    Ok((blocks, bytes))
}

// Only the linker supplies lengths and offsets. The candidate supplies no indices.
fn size(bytes: &mut &[u8]) -> usize {
    let n = bytes.split_off_first().unwrap();
    if *n == 255 {
        u32::from_le_bytes(bytes.split_off(..4).unwrap().try_into().unwrap()) as usize
    } else {
        *n as usize
    }
}

fn take<'a>(bytes: &mut &'a [u8]) -> &'a [u8] {
    let len = size(bytes);
    bytes.split_off(..len).unwrap()
}

pub fn contains(blocks: &[u32], bytes: &[u8], wire: &[u8]) -> bool {
    let i = match blocks.binary_search_by(|&offset| take(&mut &bytes[offset as usize..]).cmp(wire))
    {
        Ok(_) => return true,
        Err(0) => return false,
        Err(i) => i - 1,
    };
    let end = blocks.get(i + 1).map_or(bytes.len(), |&n| n as usize);
    let mut block = &bytes[blocks[i] as usize..end];
    let first = take(&mut block);
    while !block.is_empty() {
        let prefix = size(&mut block);
        let suffix = size(&mut block);
        let middle = take(&mut block);
        if wire.len() == prefix + middle.len() + suffix
            && &wire[prefix..prefix + middle.len()] == middle
            && wire.starts_with(&first[..prefix])
            && wire.ends_with(&first[first.len() - suffix..])
        {
            return true;
        }
    }
    false
}
