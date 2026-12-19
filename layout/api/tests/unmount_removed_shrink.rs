//! Bulk removal transaction buffers (`SimpleTree::removed`, `TxnState`) release high-water capacity on commit.

use exact_layout::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct ThreadAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
}

// SAFETY: forwards every call unchanged to the system allocator while updating thread-local counters.
unsafe impl GlobalAlloc for ThreadAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() + layout.size() as isize));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() - layout.size() as isize));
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

#[test]
fn bulk_removal_commit_releases_removed_buffer_capacity() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle::default());
    let _keep = tree.insert(Some(root), BoxStyle::default());
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| unreachable!("no solver needed")),
    );

    // Mount 8,192 temporary nodes in a transaction and commit.
    // All slot pages and root child storage are now allocated; `SimpleTree::removed` is still empty.
    job.begin_txn();
    let mut burst = Vec::with_capacity(8_192);
    for _ in 0..8_192 {
        burst.push(job.txn_insert(Some(root), BoxStyle::default()));
    }
    while !job.commit_txn(&mut Budget::new(100_000)) {}
    let bytes_after_mount = LIVE_BYTES.with(Cell::get);

    // Remove all 8,192 nodes (`SimpleTree::removed` grows to >= 64 KiB during the turn) and commit.
    job.begin_txn();
    for key in burst {
        job.txn_remove_begin(key);
        while !job.txn_remove_step() {}
    }
    while !job.commit_txn(&mut Budget::new(100_000)) {}
    let bytes_after_remove = LIVE_BYTES.with(Cell::get);

    // Without releasing `SimpleTree::removed`, post-remove heap exceeds post-mount heap by >= 64 KiB
    // (plus `retired`/`retiring` buffers). With the shrink, post-remove stays at or below post-mount.
    assert!(
        bytes_after_remove <= bytes_after_mount + 4_096,
        "bulk removal leaked >= 4 KiB above mounted baseline: after_mount={bytes_after_mount}, after_remove={bytes_after_remove} (delta={:+})",
        bytes_after_remove - bytes_after_mount,
    );

    // Subsequent insert + rollback remains exact after releasing `removed`.
    let before = job.state_text();
    job.begin_txn();
    let tmp = job.txn_insert(Some(root), BoxStyle::default());
    job.txn_remove_begin(tmp);
    while !job.txn_remove_step() {}
    while job.rollback_txn(&mut Budget::new(10_000)).is_none() {}
    assert_eq!(job.state_text(), before);
}
