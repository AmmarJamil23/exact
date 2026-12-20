use exact_plan::{
    bytes::{Reader, Writer},
    collection::{DIGEST, MAGIC},
    Plan, RegionKind, RegionsId,
};

pub fn envelope(block: &[u8], body: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.bytes(MAGIC);
    w.u64(DIGEST);
    w.u32(block.len().try_into().unwrap());
    w.bytes(block);
    w.u32(body.len().try_into().unwrap());
    w.bytes(body);
    w.into_vec()
}

pub fn split(bytes: &[u8]) -> (&[u8], &[u8]) {
    let mut r = Reader::new(bytes);
    assert_eq!(r.bytes(4).unwrap(), MAGIC);
    assert_eq!(r.u64().unwrap(), DIGEST);
    let len = r.u32().unwrap();
    let block = r.bytes(len as usize).unwrap();
    let len = r.u32().unwrap();
    let body = r.bytes(len as usize).unwrap();
    assert!(r.is_empty());
    (block, body)
}

/// Find the kind byte even when a mutation moves the region table.
pub fn guarded_body(plan: &Plan, region: RegionsId) -> Vec<u8> {
    let mut body = plan.encode();
    assert_eq!(Plan::decode(&body).as_ref(), Ok(plan));
    let mut probe = plan.clone();
    probe.regions[region.0 as usize].kind = RegionKind::When;
    let other = probe.encode();
    assert_eq!(body.len(), other.len());
    let mut changed = body.iter_mut().zip(other).filter(|(a, b)| **a != *b);
    let (kind, _) = changed.next().expect("encoded region kind");
    assert!(changed.next().is_none());
    assert_eq!(*kind, RegionKind::Each as u8);
    *kind = 255; // collection_each in tables/collection.json.
    body
}
