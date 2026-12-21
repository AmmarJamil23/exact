//! `Shape::path_to` finds a node of a shape by its address, not by equality.

use exact_game_core::data::Shape;
use exact_game_core::Data;

#[derive(Clone, Copy, Default, Data)]
struct Leaf {
    x: u8,
}

#[derive(Clone, Copy, Data)]
enum Step {
    Walk { leaf: Option<Leaf> },
}

#[derive(Clone, Copy, Data)]
struct Trip {
    first: Leaf,
    step: Step,
}

#[test]
fn a_node_is_named_by_its_address_from_the_root() {
    let trip = Trip::shape();
    let Shape::Record(record) = &trip else {
        panic!("a record")
    };
    let Shape::Enum(step) = &record.fields[1].shape else {
        panic!("an enum")
    };
    let Shape::Option(leaf) = &step.variants[0].fields[0].shape else {
        panic!("an option")
    };
    assert_eq!(
        trip.path_to(leaf, "Trip").as_deref(),
        Some("Trip.step.Walk.leaf")
    );
    assert_eq!(trip.path_to(&trip, "Trip").as_deref(), Some("Trip"));
    assert_eq!(trip.path_to(&Leaf::shape(), "Trip"), None);
}
