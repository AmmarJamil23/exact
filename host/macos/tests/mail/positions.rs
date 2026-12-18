pub(super) fn exercise(worker: bool) {
    if worker {
        super::exercise_list_fixture(
            worker,
            "SplitPosition",
            include_str!("split-position.contract"),
            include_str!("SplitPosition.swift"),
        );
    }
    super::exercise_list_fixture(
        worker,
        "Positions",
        include_str!("positions.contract"),
        include_str!("PositionsWindow.swift"),
    );
}
