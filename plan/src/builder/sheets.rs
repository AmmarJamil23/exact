use super::*;

impl PlanBuilder {
    /// Request form or page sizing for a modal sheet (LLP 1212 D3).
    pub fn route_sheet_size(&mut self, route: RoutesId, form: bool) {
        self.plan
            .route_sheet_sizes
            .push(RouteSheetSizesRow { route, form });
    }

    /// Request the largest undimmed detent (empty for none) and compact edge attachment.
    pub fn route_sheet_options(&mut self, route: RoutesId, undimmed: &str, edge_attached: bool) {
        let undimmed = self.str(undimmed);
        self.plan.route_sheet_options.push(RouteSheetOptionsRow {
            route,
            undimmed,
            edge_attached,
        });
    }

    /// Allow a child sheet to join the selected detail on a supporting host.
    pub fn route_inspector(&mut self, route: RoutesId) {
        self.plan
            .route_inspectors
            .push(RouteInspectorsRow { route });
    }
}
