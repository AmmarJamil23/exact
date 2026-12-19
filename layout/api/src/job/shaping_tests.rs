use super::*;

#[test]
fn a_burst_releases_idle_shaping_but_keeps_pending_tickets() {
    let mut state = JobState::default();
    let mut tables = ShapeTables::default();
    tables.pending.insert(1, PendingShapes::default());
    state.shaping = Some(Box::new(tables));
    let mut work = Box::<Work>::default();
    work.dirty_prev.reserve(160);
    work.stack.reserve(64);
    work.cold_obs.records.reserve(160);
    work.cold_obs.bookmarks.reserve(160);
    state.caches_peak = 160;
    state.recycle_work(work);
    let work = state.spare_work.as_ref().unwrap();
    assert!(work.dirty_prev.capacity() <= 32);
    assert!(work.stack.capacity() <= 16);
    assert!(work.cold_obs.records.capacity() <= 64);
    assert!(work.cold_obs.bookmarks.capacity() <= 32);
    let store = state.shaping.as_mut().unwrap();
    assert!(store.tables_mut().pending.remove(&1).is_some());
    state.caches_peak = 160;
    state.txn.active = true;
    state.recycle_work(Box::default());
    assert!(state.shaping.is_some());
    state.txn.active = false;
    state.recycle_work(Box::default());
    assert!(state.shaping.is_none());
}

#[test]
fn transactional_commit_trims_post_burst_work_shaping_and_leaf_memos() {
    let mut state = JobState::default();
    let mut work = Box::<Work>::default();
    work.dirty_prev.reserve(512);
    work.stack.reserve(128);
    work.cold_obs.records.reserve(512);
    work.cold_obs.bookmarks.reserve(512);
    state.shaping = Some(Box::new(ShapeTables::default()));
    let node = NodeKey {
        index: 0,
        generation: 0,
    };
    state.leaf_memos.insert(
        node,
        crate::fragment::LeafMemo::empty(Epoch(1), EnvRevision(1)),
    );
    state.caches_peak = 512;
    state.txn.active = true;
    state.recycle_work(work);
    // Mid-transaction recycle must not drop caches before commit.
    assert!(state.shaping.is_some());
    assert!(state.leaf_memos.get(&node).is_some());

    // Ending the transaction triggers post-burst reclamation.
    state.txn.active = false;
    state.trim_post_burst();
    let spare = state.spare_work.as_ref().unwrap();
    assert!(spare.dirty_prev.capacity() <= 32);
    assert!(spare.stack.capacity() <= 16);
    assert!(spare.cold_obs.records.capacity() <= 64);
    assert!(spare.cold_obs.bookmarks.capacity() <= 32);
    assert!(state.shaping.is_none());
    assert!(state.leaf_memos.get(&node).is_none());
}
