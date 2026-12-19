use super::*;

#[test]
fn reading_items_between_appends_keeps_the_contiguous_view() {
    for count in [8192, 65_536] {
        let start = std::time::Instant::now();
        let mut items = Items::default();
        assert!(items.items().is_empty());
        let mut copies = 0;
        for i in 0..count {
            let view = items.contiguous.get().unwrap();
            copies += 1 + if view.len() == view.capacity() {
                view.len()
            } else {
                0
            };
            items.push(ItemKind::Tab, i..i + 1, 0);
            assert!(
                items.contiguous.get().is_some(),
                "append discarded the view"
            );
            assert_eq!(items.items().len(), i + 1);
        }
        assert!(copies <= 3 * count);
        assert!(items.items().iter().eq(items.iter()));
        assert_eq!(items.text(), "\t".repeat(count));
        println!(
            "{count} appends, at most {copies} item copies, {} ns",
            start.elapsed().as_nanos()
        );
    }
}
