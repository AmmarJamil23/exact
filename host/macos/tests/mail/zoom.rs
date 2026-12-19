use super::exercise_list_fixture;

#[test]
#[ignore = "checks column clearance and native readings with a zoomed document"]
fn zoomed_inspector() {
    for worker in [false, true] {
        exercise_list_fixture(
            worker,
            "ZoomInspector",
            include_str!("zoom-inspector.contract"),
            include_str!("ZoomInspector.swift"),
        );
    }
}

#[test]
#[ignore = "compares zoomed list clearance with the AppKit window on both delivery paths"]
fn zoomed_navigation_scroll() {
    for worker in [false, true] {
        exercise_list_fixture(
            worker,
            "ZoomScroll",
            include_str!("zoom-scroll.contract"),
            include_str!("ZoomScroll.swift"),
        );
    }
}
