use crate::{Plan, PlanError, RoutePresentation};

impl Plan {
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
        Ok(())
    }
}
