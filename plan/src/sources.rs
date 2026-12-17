use crate::Plan;

/// reserved source for the session’s launch time and place.
pub const TIME_SOURCE: &str = "exactTime";

/// Sources answered by the runner, with a result shape selected by each reader.
pub const RUNNER_OWNED_SOURCES: &[&str] = &[
    "exactDelivery",
    "exactViewport",
    "exactGeometry",
    "exactPage",
    "exactSurface",
    "exactCanvasPerformance",
    TIME_SOURCE,
    "exactTransport",
    "exactMIDI",
    "exactActivities",
    "startActivity",
    "updateActivity",
    "endActivity",
];

/// Whether the source is supplied by the host's account subsystem.
pub fn is_account_source(name: &str) -> bool {
    matches!(name, "exactAccount" | "exactSignIn" | "exactSignOut")
}

pub use is_account_source as account_source;

/// Whether the runner answers `name` ([`RUNNER_OWNED_SOURCES`]).
pub fn runner_owned_source(name: &str) -> bool {
    RUNNER_OWNED_SOURCES.contains(&name)
}

/// whether the plan needs wall time at launch, independent of timer scheduling.
pub fn reads_wall_clock(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .any(|row| plan.str(row.source) == TIME_SOURCE)
}

/// Whether a host supplies this source outside the app's data module.
pub fn host_owned_source(name: &str) -> bool {
    runner_owned_source(name) || is_account_source(name)
}
