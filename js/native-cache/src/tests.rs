use super::*;

#[test]
fn seeded_corrupt_and_displaced_products_never_replay() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().into(), 70);
    let get = |key, value: u8| {
        cache
            .product([key; 32], || Ok::<_, ()>(vec![value]))
            .unwrap()
    };
    assert_eq!(get(1, 10), [10]);
    assert_eq!(get(1, 99), [10]);
    assert_eq!(get(2, 20), [20]);
    let path = |key: u8| dir.path().join(format!("{key:02x}").repeat(32));
    std::fs::copy(path(1), path(2)).unwrap();
    assert_eq!(cache.inspect("verify").unwrap().2, 1);
    assert_eq!(get(2, 21), [21]);
    std::fs::write(path(1), b"truncated").unwrap();
    assert_eq!(get(1, 11), [11]);
    get(3, 30);
    assert!(cache.inspect("stats").unwrap().1 <= 70);
    cache.inspect("prune").unwrap();
    assert_eq!(cache.inspect("stats").unwrap().0, 0);
}

#[test]
fn failed_builds_are_not_published() {
    let dir = tempfile::tempdir().unwrap();
    let c = Cache::new(dir.path().into(), 128);
    assert!(c.product([0; 32], || Err(())).is_err());
    assert_eq!(c.inspect("stats").unwrap().0, 0);
}

#[test]
fn seeded_active_workspace_survives_pressure_and_is_evicted_after_unlock() {
    let dir = tempfile::tempdir().unwrap();
    let slot = |id| workspace(dir.path(), [id; 32], 1).unwrap();
    let (a, guard) = slot(1);
    fs::write(a.join("in-use"), "one").unwrap();
    let (b, second) = slot(2);
    assert_eq!(fs::read(a.join("in-use")).unwrap(), b"one");
    drop(guard);
    let (c, _third) = slot(3);
    assert!(!a.exists());
    assert!(b.exists() && c.exists());
    drop(second);
}

#[test]
fn concurrent_builders_share_one_successful_result() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().into(), 4096);
    let start = std::sync::Barrier::new(4);
    let calls = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                start.wait();
                assert_eq!(
                    cache
                        .product([3; 32], || {
                            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            Ok::<_, ()>(vec![7])
                        })
                        .unwrap(),
                    [7]
                );
            });
        }
    });
    assert_eq!(calls.into_inner(), 1);
}

#[cfg(unix)]
#[test]
fn new_product_directory_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("v1");
    Cache::new(root.clone(), 128).inspect("stats").unwrap();
    assert_eq!(fs::metadata(root).unwrap().permissions().mode() & 0o077, 0);
}
