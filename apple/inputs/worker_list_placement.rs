//! The AppKit worker reads and answers list placement requests (LLP 1172.002.001).
use super::*;

pub(super) fn reuse_slice<T: Copy + PartialEq>(
    prior: Option<&Arc<[T]>>,
    mut items: impl Iterator<Item = T>,
) -> Option<Arc<[T]>> {
    if let Some(prev) = prior {
        let mut matched = 0usize;
        for next in items.by_ref() {
            if prev.get(matched) == Some(&next) {
                matched += 1;
                continue;
            }
            let mut out = Vec::with_capacity(matched + 1);
            out.extend_from_slice(&prev[..matched]);
            out.push(next);
            out.extend(items);
            return Some(out.into());
        }
        return match matched {
            0 => None,
            n if n == prev.len() => Some(prev.clone()),
            n => Some(prev[..n].into()),
        };
    }
    let out: Vec<T> = items.collect();
    (!out.is_empty()).then(|| out.into())
}

pub(super) fn project_list_rows(
    engine: &CoreEngine,
    nodes: &BTreeSet<u32>,
    prior: Option<&Arc<[(u32, exact_apple_session::ListRows)]>>,
) -> Option<Arc<[(u32, exact_apple_session::ListRows)]>> {
    reuse_slice(
        prior,
        nodes
            .iter()
            .copied()
            .filter_map(|node| Some((node, engine.list_rows(node)?))),
    )
}

#[cfg(exact_native)]
pub(super) fn project_scroll_targets(
    engine: &CoreEngine,
    prior: Option<&Arc<[(ContentOwnerId, u8, Option<ScrollMeasurement>)]>>,
) -> Option<Arc<[(ContentOwnerId, u8, Option<ScrollMeasurement>)]>> {
    let mut cursor = 0;
    reuse_slice(
        prior,
        std::iter::from_fn(|| engine.next_projected_scroll_geometry(&mut cursor)),
    )
}

/// # Safety
/// Supply the live worker session for the presenting window and a null
/// or writable end tolerance.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_list_rows(
    raw: *mut c_void,
    node: u32,
    end_slack: *mut f64,
) -> usize {
    let s = &*raw.cast::<WorkerSession>();
    let rows = s.frame_value(|frame| {
        frame
            .list_rows
            .as_deref()
            .and_then(|rows| rows.iter().find(|&&(id, _)| id == node).map(|&(_, r)| r))
            .unwrap_or_default()
    });
    if !end_slack.is_null() {
        *end_slack = rows.end_slack;
    }
    rows.count
}

/// # Safety
/// The main thread owns the live session. Pass points per display pixel or zero if unknown.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_place_lists(raw: *mut c_void, pixel: f64) -> bool {
    let session = &mut *raw.cast::<WorkerSession>();
    session.post_required("list placement", |worker| worker.place_lists(pixel))
}

/// # Safety
/// The main thread owns the live session and supplies a readable target.
/// Sequence zero reports a gesture epoch (LLP 1172.002.001 D2, D3).
/// On a full queue the worker wakes the host to retry, even after a quiet turn.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_placed(
    raw: *mut c_void,
    session: u64,
    publication_generation: u32,
    target: *const Target,
    sequence: u32,
    epoch: u32,
    run: u32,
    applied: f64,
    offset: f64,
    cancelled: bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    let (record, value) = exact_engine_api::placement_observation(
        session,
        publication_generation,
        *target,
        [sequence, epoch, run],
        applied,
        offset,
        cancelled,
    );
    s.post_window("placement answer", (0, 0), |worker| {
        worker.post_scroll_or_wake(Event::Observed { record, value })
    }) == 1
}
