use super::*;

#[test]
fn a_busy_writer_keeps_only_the_latest_pending_turn() {
    let (written, read) = mpsc::channel();
    let (resume, paused) = mpsc::channel();
    let writer = Writer::new(move |bytes| {
        written.send(bytes[0]).unwrap();
        if bytes[0] == 1 {
            paused.recv().unwrap();
        }
    })
    .unwrap();
    writer.send(Arc::new(vec![1])).unwrap();
    assert_eq!(read.recv().unwrap(), 1);
    for n in 2..=5 {
        writer.send(Arc::new(vec![n])).unwrap();
    }
    drop(writer.signal);
    resume.send(()).unwrap();
    writer.thread.join().unwrap();
    assert_eq!(read.into_iter().collect::<Vec<_>>(), [5]);
}

#[test]
fn a_persistent_save_error_is_reported_once_until_success() {
    let dir = std::env::temp_dir().join(format!("world-retry-{}", std::process::id()));
    let file = dir.join("world.save");
    let partial = dir.join("world.save.partial");
    let status = Arc::new(Status::default());
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    status.opened(
        Some(SaveStore::open(&dir, "world").unwrap()),
        AppleClocks::new(),
    );
    let flush = |bytes: &[u8]| status.envelope(bytes, None, &*wake);
    flush(b"one");
    std::fs::create_dir(&partial).unwrap();
    status.enqueue(b"two".to_vec(), &wake).unwrap();
    flush(b"three");
    assert_eq!(std::fs::read(&file).unwrap(), b"one");
    assert_eq!(status.saved().unwrap(), b"three");
    assert!(status.take_refusal().is_some());
    assert!(status.take_refusal().is_none());
    std::fs::remove_dir(&partial).unwrap();
    flush(b"three");
    assert_eq!(std::fs::read(&file).unwrap(), b"three");
    std::fs::create_dir(&partial).unwrap();
    flush(b"four");
    assert!(status.take_refusal().is_some());
    status.finish_saves();
    std::fs::remove_dir_all(dir).unwrap();
}
