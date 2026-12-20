use super::*;

#[test]
fn collection_stops_at_the_first_end_and_sizes_the_first_chunk() {
    let input = [Some(ZERO_PLACED), None, Some(ZERO_PLACED)];
    let list: ChildList = input.into_iter().map_while(|child| child).collect();
    assert_eq!(list.len(), 1);
    let list: ChildList = [ZERO_PLACED; 6].into_iter().collect();
    let Chunks::One { chunk, .. } = &list.0 else {
        panic!("six children fit in one chunk")
    };
    assert_eq!(chunk.values.capacity(), 6);
}
