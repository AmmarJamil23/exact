use super::*;

impl PlanBuilder {
    /// The timers `def` owns, one set per mounted instance (`LLP 1243.002` D1).
    pub fn component_def_timers(&mut self, def: ComponentDefsId, timers: TimersRange) {
        self.plan
            .component_def_timers
            .push(ComponentDefTimersRow { def, timers });
    }
}
