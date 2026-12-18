use crate::build::SelectedPlan;

pub(crate) fn emit_route_owners(selected: &SelectedPlan, header: &mut String, swift: &mut String) {
    swift.push_str(if selected.native_chain {
        include_str!("../swift/SheetChain.swift")
    } else {
        include_str!("../swift/PlainSheet.swift")
    });
    swift.push_str(include_str!("../swift/RouteOwners.swift"));
    swift.push_str(include_str!("../swift/RoutePlacement.swift"));
    if selected.route_inspectors && selected.captured.is_some() {
        let source = selected.session_prefix();
        header.push_str(&format!(
            "ExactColumnRect {source}inspector_column(void *);\n"
        ));
        swift.push_str(&format!(
            "private let macInspectorColumn = {source}inspector_column\n"
        ));
    }
    if selected.worker_engine && selected.route_inspectors {
        header.push_str("bool exact_worker_owners_released(void *);\n");
        swift.push_str("private let macOwnersReleased = exact_worker_owners_released\n");
        header.push_str(
            "int32_t exact_worker_attach_inspector(void *, uint64_t, ExactContentOwnerId, bool);\n",
        );
        swift.push_str("let exact_session_attach_inspector = exact_worker_attach_inspector\n");
    } else {
        swift.push_str(
            "private func macOwnersReleased(_ session: UnsafeMutableRawPointer) -> Bool { true }\n",
        );
    }
    if selected.route_inspectors && !selected.scroll {
        swift.push_str("@MainActor func saveMacInspectorReader(_ host: SessionView, _ id: ExactContentOwnerId) {}\n");
    }
    swift.push_str(if selected.route_inspectors {
        include_str!("../swift/Inspector.swift")
    } else {
        include_str!("../swift/NoInspector.swift")
    });
}
