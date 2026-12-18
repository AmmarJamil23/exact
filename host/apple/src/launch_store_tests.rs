//! The store read while UIKit finishes launching, which the first boot takes.
use super::*;
use std::collections::BTreeMap;
use std::sync::Condvar;

/// Fresh store reads by grants, across all fixtures in this process.
static READS: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

pub(super) fn count(grants: &str, fresh: bool) {
    if fresh {
        *READS.lock().unwrap().entry(grants.to_owned()).or_default() += 1;
    }
}
fn reads(grants: &str) -> usize {
    READS.lock().unwrap().get(grants).copied().unwrap_or(0)
}

#[test]
fn the_first_boot_takes_the_early_read_unless_a_launch_write_followed_and_later_boots_read() {
    /// The early read's, which the boot's own read lacks
    fn seeded(grants: &str, app: &str, fresh: bool) -> crate::store::Endowed {
        crate::store::Endowed {
            snapshot: vec![("session".into(), b"early".to_vec())],
            ..memory_endow(grants, app, fresh)
        }
    }
    for prepared in [false, true] {
        for written in [false, true] {
            // The preload's request, and each boot's
            let server = Server::new(3);
            let source = server.source(PreloadWhen::Start, false);
            // A new listener can reuse a closed server's port and thus its grants.
            let first = reads(&source.grants) + 1;
            let launch = fixture();
            launch.begin(false, factory(&source));
            launch.0.set.get().unwrap().control.wait_definitions();
            launch.read_store(&source.grants, "", seeded);
            assert_eq!(reads(&source.grants), first);
            if written {
                launch.store_written();
            }
            let case = format!("written {written}, prepared {prepared}");
            let (wake, _wakes) = channel();
            let (bridge, _) = boot(source.clone(), &plan(), prepared, wake);
            let fresh = first + usize::from(written);
            assert_eq!(reads(&source.grants), fresh, "{case}");
            let host = bridge.host.as_ref().unwrap();
            let early = host.runner().store().get("session") == Some("early");
            assert_eq!(
                early, !written,
                "{case}: the boot's store is the early read's"
            );
            // The watch the boot took or made is its host's: a launch write marks it
            assert!(!host.launch_store_pending(), "{case}");
            launch.store_written();
            assert!(host.launch_store_pending(), "{case}");
            let (wake, _wakes) = channel();
            let _later = boot(source.clone(), &plan(), false, wake);
            assert_eq!(
                reads(&source.grants),
                fresh + 1,
                "{case}: a later boot reads"
            );
        }
    }
}

#[test]
fn an_early_read_starts_once_and_only_in_a_launch_main_began() {
    // Each launch's preload request
    let server = Server::new(2);
    let source = server.source(PreloadWhen::Start, false);
    // The delegate's initializer alone makes the launch's state
    let launch = fixture();
    launch.signal(false, factory(&source));
    assert!(!launch.read_store_early(memory_endow, factory(&source)));
    assert!(launch.take_store(&source.grants, "").is_none());

    let launch = fixture();
    launch.begin(false, factory(&source));
    assert!(launch.read_store_early(memory_endow, factory(&source)));
    assert!(!launch.read_store_early(memory_endow, factory(&source)));
    assert!(launch.take_store(&source.grants, "").is_some());
}

#[test]
fn a_boot_reads_for_itself_after_an_incomplete_failed_foreign_or_unmade_read() {
    fn incomplete(grants: &str, app: &str, fresh: bool) -> crate::store::Endowed {
        crate::store::Endowed {
            complete: false,
            ..memory_endow(grants, app, fresh)
        }
    }
    fn panics(_: &str, _: &str, _: bool) -> crate::store::Endowed {
        panic!("the store read failed")
    }
    let launch = LaunchPreloads::default();
    launch.read_store("storage.kv early.locked", "", incomplete);
    assert!(launch.take_store("storage.kv early.locked", "").is_none());

    let launch = LaunchPreloads::default();
    let reader = std::thread::spawn({
        let launch = launch.clone();
        move || launch.read_store("storage.kv early.panics", "", panics)
    });
    assert!(reader.join().is_err());
    assert!(launch.take_store("storage.kv early.panics", "").is_none());

    for (grants, app) in [
        ("storage.kv early.new", "app"),
        ("storage.kv early.old", "other"),
    ] {
        let launch = LaunchPreloads::default();
        launch.read_store("storage.kv early.old", "app", memory_endow);
        assert!(launch.take_store(grants, app).is_none());
    }

    let launch = LaunchPreloads::default();
    crate::with_bundle_install_id(Some("com.example.brand"), || {
        launch.read_store(
            "storage.kv early.install",
            "com.example.baked",
            memory_endow,
        );
    });
    assert!(launch
        .take_store("storage.kv early.install", "com.example.baked")
        .is_none());

    let launch = LaunchPreloads::default();
    assert!(launch.take_store("storage.kv early.late", "").is_none());
    launch.read_store("storage.kv early.late", "", memory_endow);
    assert_eq!(
        reads("storage.kv early.late"),
        0,
        "a read after a boot asked"
    );
}

#[test]
fn a_boot_waits_for_the_read_in_progress_and_reads_itself_if_it_panics() {
    /// Whether the read waits at the gate, and whether the test opened it.
    static GATE: (Mutex<(bool, bool)>, Condvar) = (Mutex::new((false, false)), Condvar::new());
    fn gated(grants: &str, app: &str, fresh: bool) -> crate::store::Endowed {
        let (state, changed) = &GATE;
        let mut state = state.lock().unwrap();
        state.0 = true;
        changed.notify_all();
        while !state.1 {
            state = changed.wait_timeout(state, HANG).unwrap().0;
        }
        drop(state);
        if grants.ends_with("panics") {
            panic!("the store read failed");
        }
        memory_endow(grants, app, fresh)
    }
    for (grants, taken) in [
        ("storage.kv early.gated", true),
        ("storage.kv early.panics", false),
    ] {
        *GATE.0.lock().unwrap() = (false, false);
        let launch = LaunchPreloads::default();
        let reader = std::thread::spawn({
            let launch = launch.clone();
            move || launch.read_store(grants, "", gated)
        });
        drop(
            GATE.1
                .wait_timeout_while(GATE.0.lock().unwrap(), HANG, |s| !s.0)
                .unwrap(),
        );
        let (send, taken_by_boot) = channel();
        let boot = std::thread::spawn({
            let launch = launch.clone();
            move || send.send(launch.take_store(grants, "").is_some()).unwrap()
        });
        assert!(
            taken_by_boot
                .recv_timeout(Duration::from_millis(50))
                .is_err(),
            "the boot waits for the read"
        );
        GATE.0.lock().unwrap().1 = true;
        GATE.1.notify_all();
        assert_eq!(taken_by_boot.recv_timeout(HANG).unwrap(), taken, "{grants}");
        let _ = reader.join();
        boot.join().unwrap();
    }
}

/// A write another process announced on the app group's widget counter since
/// the read, a counter that can't be read, or a group configured after the read
/// leaves the boot to read. A child, so the group's environment stays off this
/// process.
#[test]
fn the_boot_takes_the_early_read_only_while_the_app_group_and_its_counter_stand() {
    const CHILD: &str = "EXACT_APPLE_EARLY_STORE_GROUP_TEST";
    const APP: &str = "com.example.early";
    if std::env::var_os(CHILD).is_none() {
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-early-group-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "launch_preloads::tests::store::the_boot_takes_the_early_read_only_while_the_app_group_and_its_counter_stand",
            ])
            .env(CHILD, "1")
            .env("EXACT_APP_GROUP_APP", APP)
            .env("EXACT_APP_GROUP_ROOT", &*root)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let out = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && out.contains("1 passed"),
            "{out}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let root = std::env::var_os("EXACT_APP_GROUP_ROOT").unwrap();
    let counter = std::path::PathBuf::from(&root).join("widget-store-generation");
    let set = |bytes: Option<&str>| {
        let _ = std::fs::remove_file(&counter);
        let _ = std::fs::remove_dir(&counter);
        if let Some(bytes) = bytes {
            std::fs::write(&counter, bytes).unwrap();
        }
    };
    // The counter before the read and after it, absent at first in a new group
    for (before, after) in [
        (Some("1"), Some("1")),
        (Some("1"), Some("2")),
        (None, None),
        (None, Some("1")),
    ] {
        set(before);
        let launch = LaunchPreloads::default();
        launch.read_store("storage.kv early.group", APP, memory_endow);
        if after != before {
            set(after);
        }
        let taken = launch.take_store("storage.kv early.group", APP).is_some();
        assert_eq!(taken, before == after, "{before:?} then {after:?}");
    }

    // A counter that can't be read before the read
    set(None);
    std::fs::create_dir(&counter).unwrap();
    let launch = LaunchPreloads::default();
    launch.read_store("storage.kv early.group", APP, memory_endow);
    assert!(launch.take_store("storage.kv early.group", APP).is_none());
    set(None);

    // A counter that becomes unreadable after the read
    set(None);
    let launch = LaunchPreloads::default();
    launch.read_store("storage.kv early.group", APP, memory_endow);
    std::fs::create_dir(&counter).unwrap();
    assert!(launch.take_store("storage.kv early.group", APP).is_none());
    set(None);

    // The group configured after the read
    std::env::remove_var("EXACT_APP_GROUP_ROOT");
    let launch = LaunchPreloads::default();
    launch.read_store("storage.kv early.group", APP, memory_endow);
    std::env::set_var("EXACT_APP_GROUP_ROOT", &root);
    assert!(launch.take_store("storage.kv early.group", APP).is_none());

    // A re-signed bundle whose App Group matches the signed install id
    set(Some("1"));
    const BAKED: &str = "com.example.baked";
    crate::with_bundle_install_id(Some(APP), || {
        let launch = LaunchPreloads::default();
        launch.read_store("storage.kv early.resigned", BAKED, memory_endow);
        assert!(launch
            .take_store("storage.kv early.resigned", BAKED)
            .is_some());

        let launch = LaunchPreloads::default();
        launch.read_store("storage.kv early.resigned", BAKED, memory_endow);
        set(Some("2"));
        assert!(launch
            .take_store("storage.kv early.resigned", BAKED)
            .is_none());
    });
    let launch = LaunchPreloads::default();
    crate::with_bundle_install_id(Some(APP), || {
        launch.read_store("storage.kv early.resigned", BAKED, memory_endow);
    });
    assert!(launch
        .take_store("storage.kv early.resigned", BAKED)
        .is_none());
}

#[test]
fn a_stale_early_read_is_refused_once_its_launch_window_expires() {
    use crate::launch_preloads::store::MAX_STORE_AGE_NS;
    let start = 10_000_000_000u64;
    for (read_at, now, taken) in [
        (Some(start), Some(start), true),
        (Some(start), Some(start + MAX_STORE_AGE_NS), true),
        (Some(start), Some(start + MAX_STORE_AGE_NS + 1), false),
        (Some(start), Some(start - 1), false),
        (Some(start), None, false),
        (None, Some(start), false),
    ] {
        let launch = LaunchPreloads::default();
        launch.read_store_at("storage.kv early.age", "", memory_endow, read_at);
        assert_eq!(
            launch
                .take_store_at("storage.kv early.age", "", || now)
                .is_some(),
            taken,
            "read_at {read_at:?}, now {now:?}"
        );
    }
}

#[test]
fn discarding_an_early_read_drops_ready_in_flight_and_future_reads() {
    // Already read
    let launch = LaunchPreloads::default();
    launch.read_store("storage.kv early.discard.ready", "", memory_endow);
    launch.discard_store();
    assert!(launch
        .take_store("storage.kv early.discard.ready", "")
        .is_none());

    // Discarded before a read starts
    let launch = LaunchPreloads::default();
    launch.discard_store();
    launch.read_store("storage.kv early.discard.before", "", memory_endow);
    assert_eq!(reads("storage.kv early.discard.before"), 0);
    assert!(launch
        .take_store("storage.kv early.discard.before", "")
        .is_none());

    // Discarded while in flight: wakes a waiting boot immediately and never resurrects Read
    static GATE: (Mutex<(bool, bool)>, Condvar) = (Mutex::new((false, false)), Condvar::new());
    fn gated(grants: &str, app: &str, fresh: bool) -> crate::store::Endowed {
        let (state, changed) = &GATE;
        let mut state = state.lock().unwrap();
        state.0 = true;
        changed.notify_all();
        while !state.1 {
            state = changed.wait_timeout(state, HANG).unwrap().0;
        }
        drop(state);
        memory_endow(grants, app, fresh)
    }
    *GATE.0.lock().unwrap() = (false, false);
    let launch = LaunchPreloads::default();
    let reader = std::thread::spawn({
        let launch = launch.clone();
        move || launch.read_store("storage.kv early.discard.inflight", "", gated)
    });
    drop(
        GATE.1
            .wait_timeout_while(GATE.0.lock().unwrap(), HANG, |s| !s.0)
            .unwrap(),
    );
    let (send, taken_by_boot) = channel();
    let boot = std::thread::spawn({
        let launch = launch.clone();
        move || {
            send.send(
                launch
                    .take_store("storage.kv early.discard.inflight", "")
                    .is_some(),
            )
            .unwrap()
        }
    });
    assert!(
        taken_by_boot
            .recv_timeout(Duration::from_millis(50))
            .is_err(),
        "the boot waits for the read"
    );
    launch.discard_store();
    assert!(!taken_by_boot.recv_timeout(HANG).unwrap());
    GATE.0.lock().unwrap().1 = true;
    GATE.1.notify_all();
    reader.join().unwrap();
    boot.join().unwrap();
    assert!(launch
        .take_store("storage.kv early.discard.inflight", "")
        .is_none());
}
