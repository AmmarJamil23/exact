use crate::{Plan, PlanError, RoutePresentation};

impl Plan {
    /// The authored order is stable even when the host sorts the stops by height.
    pub fn sheet_stops(&self, route: &crate::RoutesRow) -> impl Iterator<Item = &str> {
        self.str(route.detents)
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|s| !s.is_empty())
    }

    /// Only an unambiguous request can select a stop.
    pub fn sheet_stop(&self, route: &crate::RoutesRow, word: &str) -> Option<usize> {
        let mut stops = self.sheet_stops(route);
        let declared = stops.position(|s| s == word)?;
        (!stops.any(|s| s == word)).then_some(declared)
    }

    pub(super) fn validate_sheet_routes(&self) -> Result<(), PlanError> {
        for (i, request) in self.route_inspectors.iter().enumerate() {
            let slot = request.route.0;
            if !self
                .routes
                .get(slot as usize)
                .is_some_and(|r| r.parent.is_some() && r.presentation == RoutePresentation::Sheet)
                || (i > 0 && self.route_inspectors[i - 1].route.0 >= slot)
            {
                return Err(PlanError::BadReference {
                    table: "route_inspectors",
                    row: i as u32,
                    field: "route",
                });
            }
        }
        let mut inspectors = self.route_inspectors.iter().map(|i| i.route.0).peekable();
        for (i, size) in self.route_sheet_sizes.iter().enumerate() {
            let slot = size.route.0;
            while inspectors.next_if(|id| *id < slot).is_some() {}
            if !self.routes.get(slot as usize).is_some_and(|r| {
                matches!(
                    r.presentation,
                    RoutePresentation::Sheet | RoutePresentation::ModalOnCompact
                )
            }) || (i > 0 && self.route_sheet_sizes[i - 1].route.0 >= slot)
                || inspectors.peek() == Some(&slot)
            {
                return Err(PlanError::BadReference {
                    table: "route_sheet_sizes",
                    row: i as u32,
                    field: "route",
                });
            }
        }
        for (i, options) in self.route_sheet_options.iter().enumerate() {
            let slot = options.route.0;
            let limit = self.str(options.undimmed);
            let valid = self.routes.get(slot as usize).is_some_and(|r| {
                matches!(
                    r.presentation,
                    RoutePresentation::Sheet | RoutePresentation::ModalOnCompact
                ) && (if limit.is_empty() {
                    options.edge_attached
                } else {
                    self.sheet_stop(r, limit).is_some()
                })
            });
            if !valid
                || (i > 0 && self.route_sheet_options[i - 1].route.0 >= slot)
                || self
                    .route_inspectors
                    .binary_search_by_key(&slot, |i| i.route.0)
                    .is_ok()
            {
                return Err(PlanError::BadReference {
                    table: "route_sheet_options",
                    row: i as u32,
                    field: "route",
                });
            }
        }
        Ok(())
    }
}
