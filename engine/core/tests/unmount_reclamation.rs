//! Post-unmount memory reclamation, rollback safety, and held-projection isolation for `CoreSession`.

use exact_core::{
    layout_seam::{Constraints, LayoutKind},
    scene_delta::StringProperty,
    CoreFault, CoreSession, CoreVerdict, RefusalCause, SlotId,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct ThreadAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static LIVE_ALLOCS: Cell<isize> = const { Cell::new(0) };
}

// SAFETY: forwards every call unchanged to the system allocator while updating thread-local counters.
unsafe impl GlobalAlloc for ThreadAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() + layout.size() as isize));
            let _ = LIVE_ALLOCS.try_with(|a| a.set(a.get() + 1));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() - layout.size() as isize));
            let _ = LIVE_ALLOCS.try_with(|a| a.set(a.get() - 1));
        }
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = System.realloc(ptr, layout, new_size);
        if !next.is_null() {
            let delta = new_size as isize - layout.size() as isize;
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() + delta));
        }
        next
    }
}

#[global_allocator]
static ALLOC: ThreadAlloc = ThreadAlloc;

fn live_stats() -> (isize, isize) {
    (LIVE_BYTES.with(Cell::get), LIVE_ALLOCS.with(Cell::get))
}

fn publish_and_release(session: &mut CoreSession) {
    if let Some(rev) = session.take_revision() {
        let epoch = rev.epoch;
        drop(rev);
        session.release_records();
        session.acknowledge(epoch).unwrap();
    }
}

fn new_session() -> (CoreSession, SlotId, Vec<SlotId>) {
    let mut session = CoreSession::new(1);
    session.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (root, chrome) = session
        .turn(|turn| {
            let root = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(1280, 800),
                Default::default(),
            )?;
            let mut chrome = Vec::new();
            for i in 0..8 {
                let node = turn.layout_node(
                    &format!("chrome-{i}"),
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
                turn.set_string_property(node, StringProperty::Label, &format!("label-{i}"))?;
                chrome.push(node);
            }
            Ok((root, chrome))
        })
        .unwrap();
    publish_and_release(&mut session);
    (session, root, chrome)
}

fn mount_burst(session: &mut CoreSession, root: SlotId, count: usize, cycle: usize) -> Vec<SlotId> {
    let nodes = session
        .turn(|turn| {
            let container = turn.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Constraints::default(),
                Default::default(),
            )?;
            let mut ids = Vec::with_capacity(count + 1);
            ids.push(container);
            for i in 0..count {
                let id = turn.layout_node(
                    &format!("burst-row-{cycle}-{i}-payload-text-for-heap-reclamation"),
                    Some(container),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
                turn.set_string_property(
                    id,
                    StringProperty::Label,
                    &format!("burst-label-{cycle}-{i}"),
                )?;
                ids.push(id);
            }
            Ok(ids)
        })
        .unwrap();
    publish_and_release(session);
    nodes
}

fn unmount_burst(session: &mut CoreSession, ids: Vec<SlotId>) {
    session
        .turn(|turn| {
            for id in ids.into_iter().rev() {
                turn.remove(id)?;
            }
            Ok(())
        })
        .unwrap();
    publish_and_release(session);
}

#[test]
fn bulk_unmount_reclaims_session_pages_and_pools_across_cycles() {
    let (mut session, root, chrome) = new_session();
    let (cold_bytes, cold_allocs) = live_stats();

    let mut cycle_retained = Vec::new();
    for cycle in 0..3 {
        let burst = mount_burst(&mut session, root, 1_500, cycle);
        let (peak_bytes, peak_allocs) = live_stats();
        let peak_byte_growth = peak_bytes - cold_bytes;
        let peak_alloc_growth = peak_allocs - cold_allocs;
        assert!(
            peak_byte_growth > 400_000,
            "cycle {cycle}: expected substantial peak burst growth, got {peak_byte_growth} B"
        );

        unmount_burst(&mut session, burst);
        let (post_bytes, post_allocs) = live_stats();
        let retained_bytes = post_bytes - cold_bytes;
        let retained_allocs = post_allocs - cold_allocs;

        // With page/pool reclamation, more than 75% of burst bytes and 85% of burst allocs are freed.
        // Without reclamation, CoreSession retains > 600 KiB of empty node/layout/reader/text pages.
        assert!(
            retained_bytes * 4 < peak_byte_growth,
            "cycle {cycle}: retained {retained_bytes} B above cold idle (peak growth {peak_byte_growth} B)"
        );
        assert!(
            retained_allocs * 6 < peak_alloc_growth,
            "cycle {cycle}: retained {retained_allocs} allocs above cold idle (peak growth {peak_alloc_growth} allocs)"
        );
        cycle_retained.push((retained_bytes, retained_allocs));

        // Persistent chrome nodes remain completely intact.
        let reader = session.reader();
        assert_eq!(reader.len(), (1 + chrome.len()) as u32);
        for (i, &id) in chrome.iter().enumerate() {
            assert_eq!(
                reader.get(id).unwrap().text.try_string().unwrap(),
                format!("chrome-{i}")
            );
        }
    }

    // Steady-state cycles after first slot reuse must not accumulate pages or allocations.
    assert!(
        (cycle_retained[2].0 - cycle_retained[1].0).abs() <= 4_096,
        "retained bytes drifted across cycles: {cycle_retained:?}"
    );
    assert!(
        (cycle_retained[2].1 - cycle_retained[1].1).abs() <= 4,
        "retained allocs drifted across cycles: {cycle_retained:?}"
    );
}

#[test]
fn rollback_after_page_reclamation_restores_reclaimed_pages_and_remounts_cleanly() {
    let (mut session, root, chrome) = new_session();
    let burst = mount_burst(&mut session, root, 1_000, 0);
    unmount_burst(&mut session, burst);

    let before_len = session.reader().len();
    let before_children: Vec<SlotId> = (0..session.reader().child_order(root).len())
        .map(|i| session.reader().child_order(root).get(i).unwrap())
        .collect();

    // Allocate back into reclaimed node/layout/pool pages and then refuse the turn.
    let fault = session.turn(|turn| {
        for i in 0..256 {
            let id = turn.layout_node(
                &format!("rolled-back-{i}"),
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            turn.set_string_property(id, StringProperty::Label, &format!("rollback-label-{i}"))?;
        }
        Err::<(), _>(CoreFault::DivByZero)
    });
    assert_eq!(
        fault,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::DivByZero
        )))
    );

    // Reader and committed state must match pre-turn bit-for-bit.
    let reader = session.reader();
    assert_eq!(reader.len(), before_len);
    let after_children: Vec<SlotId> = (0..reader.child_order(root).len())
        .map(|i| reader.child_order(root).get(i).unwrap())
        .collect();
    assert_eq!(after_children, before_children);
    for (i, &id) in chrome.iter().enumerate() {
        assert_eq!(
            reader.get(id).unwrap().text.try_string().unwrap(),
            format!("chrome-{i}")
        );
    }

    // Subsequent clean mount into the same reclaimed pages succeeds with exact state.
    let remounted = mount_burst(&mut session, root, 256, 1);
    let reader = session.reader();
    assert_eq!(reader.len(), before_len + remounted.len() as u32);
    for (i, &id) in remounted[1..].iter().enumerate() {
        assert_eq!(
            reader.get(id).unwrap().text.try_string().unwrap(),
            format!("burst-row-1-{i}-payload-text-for-heap-reclamation")
        );
    }
}

#[test]
fn held_reader_projection_stays_intact_across_unmount_reclamation() {
    let (mut session, root, _chrome) = new_session();
    let burst = mount_burst(&mut session, root, 1_000, 0);
    let held = session.reader();
    let sample_ids = [burst[1], burst[500], *burst.last().unwrap()];

    unmount_burst(&mut session, burst);
    let (bytes_while_held, _) = live_stats();

    // Every unmounted node in the held projection must remain readable and uncorrupted.
    for (idx, &id) in sample_ids.iter().enumerate() {
        let expected_row = match idx {
            0 => 0,
            1 => 499,
            _ => 999,
        };
        assert_eq!(
            held.get(id).unwrap().text.try_string().unwrap(),
            format!("burst-row-0-{expected_row}-payload-text-for-heap-reclamation")
        );
    }

    // Dropping the held projection allows the next bulk release to reclaim the freed reader pages.
    drop(held);
    let second = mount_burst(&mut session, root, 256, 1);
    unmount_burst(&mut session, second);
    let (bytes_after_drop, _) = live_stats();
    assert!(
        bytes_after_drop + 100_000 < bytes_while_held,
        "expected reader pool pages to reclaim after dropping held projection: while_held={bytes_while_held}, after_drop={bytes_after_drop}"
    );
}
