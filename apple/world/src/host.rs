//! `exact-game-mount::FrameHost` adapters: Apple Metal (`HostLayer` +
//! `MetalFrameExecutor`), and a headless host for tests and non-Apple builds
//! (LLP 1187.000 A1, A2, A14, A15).
#![forbid(unsafe_code)]

use crate::clocks::AppleClocks;
use crate::store::SaveStore;
use exact_game_host::{Format, HostTime, Refusal, WallTime};
use exact_game_mount::{Closure, FrameHost, Output, Reading};
use exact_gpu_device::{Presentation, SurfaceId};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

type Pending = Arc<Mutex<Option<Arc<Vec<u8>>>>>;

struct Writer {
    pending: Pending,
    signal: mpsc::SyncSender<()>,
    thread: JoinHandle<()>,
}

impl Writer {
    fn new(write: impl Fn(&[u8]) + Send + 'static) -> Result<Self, Refusal> {
        let (signal, receiver) = mpsc::sync_channel(1);
        let pending = Pending::default();
        let latest = pending.clone();
        let thread = thread::Builder::new()
            .name("world-save".into())
            .spawn(move || {
                while receiver.recv().is_ok() {
                    let next = lock(&latest).take();
                    if let Some(bytes) = next {
                        write(&bytes);
                    }
                }
            })
            .map_err(|e| {
                Refusal(format!(
                    "cannot start save writer: {e}; free resources and retry"
                ))
            })?;
        Ok(Self {
            pending,
            signal,
            thread,
        })
    }

    fn send(&self, bytes: Arc<Vec<u8>>) -> Result<(), Refusal> {
        *lock(&self.pending) = Some(bytes);
        // A full channel already promises a read of the newest capture.
        if let Err(mpsc::TrySendError::Disconnected(_)) = self.signal.try_send(()) {
            return Err(Refusal("save writer stopped; reopen the world".into()));
        }
        Ok(())
    }
}

pub const SURFACE: SurfaceId = SurfaceId(1);

/// Capabilities requested of `MetalDevice` and `MetalFrameExecutor`:
/// physical Apple GPUs (macOS and iOS 16+ devices) grant `BASE_INSTANCE` for
/// `exact-game-render-core` instanced runs; Xcode's iOS Simulator GPU exposes
/// Apple1/Apple2 only and refuses `BASE_INSTANCE` (LLP 1221.000 D4.2).
#[cfg(not(target_abi = "sim"))]
pub const CAPABILITIES: exact_gpu_device::Capabilities =
    exact_gpu_device::Capabilities::BASE_INSTANCE;
#[cfg(target_abi = "sim")]
pub const CAPABILITIES: exact_gpu_device::Capabilities = exact_gpu_device::Capabilities(0);

/// Optional GPU capabilities negotiated at Apple device creation with clean
/// fallback to [`CAPABILITIES`] when the hardware refuses them (LLP 1226.001 D1, Z3).
#[cfg(not(target_abi = "sim"))]
pub const OPTIONAL_CAPABILITIES: exact_gpu_device::Capabilities = exact_gpu_device::Capabilities(
    exact_gpu_device::Capabilities::TEXTURE_COMPRESSION_ASTC.0
        | exact_gpu_device::Capabilities::INDIRECT_FIRST_INSTANCE.0,
);
#[cfg(target_abi = "sim")]
pub const OPTIONAL_CAPABILITIES: exact_gpu_device::Capabilities =
    exact_gpu_device::Capabilities::TEXTURE_COMPRESSION_ASTC;

/// Window token handed from the host thread to `exact-game-mount` on the frame thread.
pub enum AppleWindow {
    #[cfg(target_vendor = "apple")]
    Host(exact_gpu_metal::HostLayer),
    #[cfg(target_vendor = "apple")]
    Standalone,
    Headless,
}

fn lock<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(|e| e.into_inner())
}

/// Refusals kept for the view (LLP 1187.000 A14).
pub const MAX_PENDING_REFUSALS: usize = 8;

#[derive(Default)]
struct Refusals {
    pending: VecDeque<(Refusal, bool)>,
    latest: Option<Refusal>,
}

impl Refusals {
    // A save failure or the terminal reason must reach the view even after
    // ordinary refusals have filled the queue. Keep the others in order.
    fn push(&mut self, why: Refusal, required: bool) {
        if required && self.pending.len() == MAX_PENDING_REFUSALS {
            let victim = self.pending.iter().position(|(_, keep)| !keep).unwrap_or(0);
            self.pending.remove(victim);
        }
        if self.pending.len() < MAX_PENDING_REFUSALS {
            self.pending.push_back((why.clone(), required));
        }
        self.latest = Some(why);
    }
}

/// What a session's frame thread reports to its session: readiness, the
/// pictures shown, refusals, whether the mount has ended, and the stored save
/// (A14). The session owns it, so a save outlives the frame thread that wrote it.
#[derive(Default)]
pub(crate) struct Status {
    pub(crate) ready: AtomicBool,
    pub(crate) wants_gamepad: AtomicBool,
    /// Pictures the display showed or the system shows without a time.
    pub(crate) frames: AtomicU64,
    /// Pictures the executor answered, shown or withheld.
    pub(crate) pictures: AtomicU64,
    /// The frame thread has ended: the mount was refused, retired or closed.
    pub(crate) ended: AtomicBool,
    refusals: Mutex<Refusals>,
    saved: Mutex<Option<Arc<Vec<u8>>>>,
    store: Mutex<Option<Arc<SaveStore>>>,
    clocks: Mutex<Option<AppleClocks>>,
    writer: Mutex<Option<Writer>>,
    write_failed: AtomicBool,
    aside: Mutex<Option<Vec<u8>>>,
    #[cfg(all(target_vendor = "apple", exact_world_snapshot))]
    pub(crate) snapshot_sink: Arc<exact_gpu_metal::SnapshotSink>,
}

impl Status {
    /// Builds an already-ended status holding one synchronous mount refusal (LLP 1225.004 D3).
    pub(crate) fn ended_refused(reason: String) -> Self {
        let status = Self::default();
        status.ended.store(true, Ordering::SeqCst);
        status.refuse(Refusal(reason));
        status
    }
    pub(crate) fn refuse(&self, why: Refusal) {
        lock(&self.refusals).push(why, false);
    }
    pub(crate) fn refusal(&self) -> Option<Refusal> {
        lock(&self.refusals).latest.clone()
    }
    pub(crate) fn take_refusal(&self) -> Option<Refusal> {
        lock(&self.refusals).pending.pop_front().map(|(why, _)| why)
    }
    pub(crate) fn saved(&self) -> Option<Vec<u8>> {
        lock(&self.saved).as_deref().cloned()
    }
    pub(crate) fn aside(&self) -> Option<Vec<u8>> {
        lock(&self.aside).clone()
    }

    pub(super) fn opened(&self, store: Option<SaveStore>) {
        *lock(&self.store) = store.map(Arc::new);
    }

    pub(super) fn claim(&self, clocks: AppleClocks) -> Result<(), String> {
        let mut slot = lock(&self.clocks);
        if slot.is_some() {
            return Err("create fresh Sides for each world".into());
        }
        *slot = Some(clocks);
        Ok(())
    }

    fn written(&self, result: Result<(), Refusal>, wake: &dyn Fn()) {
        let failed = self.write_failed.swap(result.is_err(), Ordering::SeqCst);
        if let (false, Err(why)) = (failed, result) {
            lock(&self.refusals).push(why, true);
            wake();
        }
    }

    /// The frame thread owns the sender. Disconnect and join before a lifecycle
    /// write so an older turn can never replace it, even after a failed sync.
    fn flush(&self) {
        if let Some(writer) = lock(&self.writer).take() {
            drop(writer.signal);
            if writer.thread.join().is_err() {
                self.refuse(Refusal("save writer stopped; retry the save".into()));
            }
        }
    }

    /// Publish the terminal reason last, together with the end signal.
    pub(crate) fn finish(&self, failure: Option<Refusal>, marks: bool) {
        self.flush();
        lock(&self.store).take();
        let mut queue = lock(&self.refusals);
        if let Some(why) = failure {
            queue.push(why, true);
        }
        self.ended.store(marks, Ordering::SeqCst);
    }

    pub(crate) fn turn(
        self: &Arc<Self>,
        wake: &Arc<dyn Fn() + Send + Sync>,
        capture: impl FnOnce(WallTime) -> Result<Vec<u8>, Refusal>,
    ) -> bool {
        let Some(clock) = *lock(&self.clocks) else {
            return false;
        };
        if let Err(why) = capture(clock.wall()).and_then(|bytes| self.enqueue(bytes, wake)) {
            self.written(Err(why), &**wake);
            return false;
        }
        true
    }

    fn enqueue(
        self: &Arc<Self>,
        bytes: Vec<u8>,
        wake: &Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), Refusal> {
        let bytes = Arc::new(bytes);
        *lock(&self.saved) = Some(bytes.clone());
        let mut writer = lock(&self.writer);
        if writer.is_none() {
            let Some(store) = lock(&self.store).clone() else {
                return Ok(());
            };
            let status = self.clone();
            let notify = wake.clone();
            *writer = Some(Writer::new(move |bytes| {
                status.written(store.keep(bytes), &*notify);
            })?);
        }
        writer.as_ref().unwrap().send(bytes)
    }

    /// Replaces the stored save whole, or keeps each distinct refused envelope
    /// aside, and writes either to the session's store if it has one. If
    /// setting aside fails, the store inhibits replacing `world.save` so the
    /// refused bytes are not overwritten. A write that fails is a refusal; the
    /// save is still kept here.
    fn envelope(&self, bytes: &[u8], aside: Option<&Refusal>, wake: &(dyn Fn() + Send + Sync)) {
        self.flush();
        let store = lock(&self.store).clone();
        let written = match aside {
            Some(why) => {
                lock(&self.aside).get_or_insert_with(|| bytes.to_vec());
                self.refuse(why.clone());
                wake();
                store.map(|store| store.set_aside(bytes))
            }
            None => {
                *lock(&self.saved) = Some(Arc::new(bytes.to_vec()));
                store.map(|store| store.keep(bytes))
            }
        };
        if let Some(result) = written {
            self.written(result, wake);
        }
    }
    fn output(&self, value: Output, wake: &(dyn Fn() + Send + Sync)) {
        match value {
            Output::RecordReady => wake(),
            Output::FreshPresses if self.ready.load(Ordering::SeqCst) => wake(),
            Output::Reading(Reading::Picture { outcome, .. }) => {
                self.pictures.fetch_add(1, Ordering::Relaxed);
                if !matches!(outcome, Presentation::PresentSkipped) {
                    self.frames.fetch_add(1, Ordering::Relaxed);
                }
            }
            Output::Refused(why) => {
                self.refuse(why);
                wake();
            }
            Output::FreshPresses | Output::WindowTimeout(_) | Output::Reading(_) => {}
        }
    }
}

/// Frame-thread host running `exact-gpu-metal::MetalDevice` + `MetalFrameExecutor`
/// over a main-configured `HostLayer` or standalone offscreen `CAMetalLayer`.
#[cfg(target_vendor = "apple")]
pub struct AppleMetalHost {
    executor: exact_gpu_metal::MetalFrameExecutor,
    clocks: AppleClocks,
    status: Arc<Status>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

#[cfg(target_vendor = "apple")]
impl AppleMetalHost {
    pub(crate) fn new(
        clocks: AppleClocks,
        host: Option<exact_gpu_metal::HostLayer>,
        capabilities: exact_gpu_device::Capabilities,
        status: Arc<Status>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let mut executor =
            exact_gpu_metal::MetalFrameExecutor::new(SURFACE).with_capabilities(capabilities);
        if let Some(host_layer) = host {
            executor = executor.with_host(host_layer, capabilities);
        }
        #[cfg(exact_world_snapshot)]
        {
            executor = executor.with_snapshot_sink(status.snapshot_sink.clone());
        }
        Self {
            executor,
            clocks,
            status,
            wake,
        }
    }
}

#[cfg(target_vendor = "apple")]
impl FrameHost<exact_gpu_metal::MetalDevice> for AppleMetalHost {
    type Executor = exact_gpu_metal::MetalFrameExecutor;
    type Window = AppleWindow;

    fn executor(&mut self) -> &mut Self::Executor {
        &mut self.executor
    }

    fn format(&self) -> Format {
        exact_gpu_metal::WINDOW_FORMAT
    }

    fn monotonic(&self) -> HostTime {
        self.clocks.monotonic()
    }

    fn wall(&self) -> WallTime {
        self.clocks.wall()
    }

    fn attach(
        &mut self,
        d: &mut exact_gpu_metal::MetalDevice,
        window: &AppleWindow,
        pixels: [u32; 2],
    ) -> Result<SurfaceId, Refusal> {
        match window {
            AppleWindow::Host(layer) => d
                .attach_host_layer(SURFACE, layer, pixels, true)
                .map_err(Refusal)?,
            AppleWindow::Standalone => {
                let layer = objc2_quartz_core::CAMetalLayer::new();
                d.attach_metal_layer(
                    SURFACE,
                    layer,
                    exact_gpu_metal::MetalSurfaceConfig {
                        width: pixels[0],
                        height: pixels[1],
                        format: exact_gpu_metal::WINDOW_FORMAT,
                        allows_next_drawable_timeout: true,
                    },
                )
                .map_err(Refusal)?;
            }
            AppleWindow::Headless => {
                return Err(Refusal("Metal host requires a CAMetalLayer window".into()));
            }
        }
        self.executor.attach_and_pace(d, SURFACE).map_err(Refusal)?;
        #[cfg(exact_world_snapshot)]
        {
            d.set_surface_snapshot_sink(SURFACE, self.status.snapshot_sink.clone())
                .map_err(Refusal)?;
        }
        Ok(SURFACE)
    }

    fn resize(
        &mut self,
        d: &mut exact_gpu_metal::MetalDevice,
        pixels: [u32; 2],
    ) -> Result<(), Refusal> {
        d.resize_metal_layer(SURFACE, pixels[0], pixels[1])
            .map_err(Refusal)
    }

    fn fits(&mut self, d: &mut exact_gpu_metal::MetalDevice, pixels: [u32; 2]) -> bool {
        d.metal_surface(SURFACE)
            .is_some_and(|s| s.fits_pending(pixels))
    }

    fn detach(&mut self, d: &mut exact_gpu_metal::MetalDevice) -> Result<Closure, Refusal> {
        self.executor.unbind();
        d.detach_surface(SURFACE);
        Ok(if d.is_lost() {
            Closure::DeviceLost
        } else {
            Closure::Released
        })
    }

    fn close_lost(&mut self, device: &mut exact_gpu_metal::MetalDevice) {
        self.executor.unbind();
        device.detach_surface(SURFACE);
    }

    fn envelope(&mut self, bytes: &[u8], aside: Option<&Refusal>) -> Result<(), Refusal> {
        self.status.envelope(bytes, aside, &*self.wake);
        Ok(())
    }

    fn output(&mut self, value: Output) {
        self.status.output(value, &*self.wake);
    }
}

#[cfg(any(feature = "fixture", not(target_vendor = "apple")))]
pub use headless::{HeadlessHost, HeadlessPacer, NullDevice};

/// The headless host: the only host off Apple, and on Apple a test host linked
/// only with the `fixture` feature, so a shipping archive carries none of it.
#[cfg(any(feature = "fixture", not(target_vendor = "apple")))]
mod headless {
    use super::*;
    use exact_game_mount::{FrameExecutor, NoticeWake, TargetKind, Wait};
    use exact_gpu_device::{Capabilities, Device, Frame, Reply, ReplyBody, SubmissionId};
    use std::num::NonZeroU32;
    use std::time::Duration;

    /// Paces at 1 ms so headless tests stay quick while still exercising the
    /// mount's whole wait, update and ledger path.
    const INTERVAL_NS: u64 = 1_000_000;

    /// A device that executes nothing and keeps no frame: each submission is
    /// answered, and only the replies a poll has not taken are held.
    pub struct NullDevice {
        generation: u32,
        replies: Vec<Reply>,
    }

    impl NullDevice {
        pub fn new(generation: u32) -> Self {
            Self {
                generation,
                replies: Vec::new(),
            }
        }
    }

    impl Device for NullDevice {
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }
        fn generation(&self) -> u32 {
            self.generation
        }
        /// It accepts whatever a frame names, as it executes nothing.
        fn compiles_source(&self) -> bool {
            true
        }
        fn submit(&mut self, submission: SubmissionId, frame: &Frame) {
            let mut answer = |body| {
                self.replies.push(Reply {
                    submission,
                    generation: self.generation,
                    body,
                })
            };
            answer(ReplyBody::Committed);
            if frame.picture().is_some() {
                answer(ReplyBody::Presentation(Presentation::NotReported));
            }
        }
        fn poll(&mut self) -> Vec<Reply> {
            std::mem::take(&mut self.replies)
        }
    }

    /// Paces at a fixed interval on the session's own monotonic clock: the clock
    /// the host reports, so a deadline the mount computes from `monotonic()` is
    /// one this wait reads (A12).
    pub struct HeadlessPacer {
        clocks: AppleClocks,
        minimum: u64,
        asking: bool,
        /// The seed of a pacer on a clock of its own, which the clock check refuses.
        #[cfg(test)]
        pub(crate) own_origin: Option<std::time::Instant>,
    }

    impl HeadlessPacer {
        fn now(&self) -> u64 {
            #[cfg(test)]
            if let Some(origin) = self.own_origin {
                return u64::try_from(origin.elapsed().as_nanos()).unwrap_or(u64::MAX);
            }
            self.clocks.monotonic().0
        }
    }

    impl FrameExecutor<NullDevice> for HeadlessPacer {
        type Binding = ();
        fn wait(
            &mut self,
            wake: &NoticeWake,
            deadline: Option<u64>,
            bound_ns: u64,
        ) -> Result<Wait<()>, String> {
            let start = self.now();
            let period = INTERVAL_NS.max(self.minimum);
            let update = self
                .asking
                .then(|| start.saturating_add(period.min(bound_ns)));
            let due = update.into_iter().chain(deadline).min();
            loop {
                if wake.interrupted() {
                    return Ok(Wait::Wake);
                }
                let now = self.now();
                if deadline.is_some_and(|d| d <= now) {
                    return Ok(Wait::Deadline);
                }
                if let Some(target) = update.filter(|&d| d <= now) {
                    return Ok(if period <= bound_ns {
                        Wait::Update {
                            target,
                            period,
                            kind: TargetKind::Forecast,
                            binding: (),
                        }
                    } else {
                        Wait::Rest
                    });
                }
                match due {
                    Some(d) => std::thread::park_timeout(Duration::from_nanos(d - now)),
                    None => std::thread::park(),
                }
            }
        }
        fn updates(&mut self, enabled: bool) -> Result<(), String> {
            self.asking = enabled;
            Ok(())
        }
        fn poll_by(&self, _: &NullDevice) -> Option<u64> {
            None
        }
        fn expires(&self, _: &NullDevice, _: SubmissionId, began: u64) -> u64 {
            began
        }
        fn register(&mut self, _: &mut NullDevice, _: &[u8]) -> Result<(), String> {
            Err("the headless host registers no shader bundle; fix: mount on a CAMetalLayer".into())
        }
        fn visible(&mut self, _: &mut NullDevice, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn rate(&mut self, _: &mut NullDevice, _: SurfaceId, hz: NonZeroU32) -> Result<(), String> {
            self.minimum = 1_000_000_000u64.div_ceil(u64::from(hz.get()));
            Ok(())
        }
        fn end_generation(&mut self, device: &mut NullDevice) -> Vec<exact_gpu_device::Reply> {
            device.poll()
        }
        fn close_retained_generation(&mut self) -> Vec<exact_gpu_device::Reply> {
            Vec::new()
        }
        fn recover(
            &mut self,
            _: Option<NullDevice>,
            generation: u32,
        ) -> Result<NullDevice, String> {
            Ok(NullDevice::new(generation))
        }
    }

    /// The headless frame-thread host: [`NullDevice`] paced on the session's clock.
    pub struct HeadlessHost {
        pacer: HeadlessPacer,
        clocks: AppleClocks,
        status: Arc<Status>,
        wake: Arc<dyn Fn() + Send + Sync>,
    }

    impl HeadlessHost {
        pub(crate) fn new(
            clocks: AppleClocks,
            status: Arc<Status>,
            wake: Arc<dyn Fn() + Send + Sync>,
        ) -> Self {
            Self {
                pacer: HeadlessPacer {
                    clocks,
                    minimum: 0,
                    asking: false,
                    #[cfg(test)]
                    own_origin: None,
                },
                clocks,
                status,
                wake,
            }
        }
        #[cfg(test)]
        pub(crate) fn pacer(&mut self) -> &mut HeadlessPacer {
            &mut self.pacer
        }
    }

    impl FrameHost<NullDevice> for HeadlessHost {
        type Executor = HeadlessPacer;
        type Window = AppleWindow;

        fn executor(&mut self) -> &mut Self::Executor {
            &mut self.pacer
        }
        fn format(&self) -> Format {
            Format::Rgba8Unorm
        }
        fn monotonic(&self) -> HostTime {
            self.clocks.monotonic()
        }
        fn wall(&self) -> WallTime {
            self.clocks.wall()
        }
        fn attach(
            &mut self,
            _d: &mut NullDevice,
            _window: &AppleWindow,
            _pixels: [u32; 2],
        ) -> Result<SurfaceId, Refusal> {
            Ok(SURFACE)
        }
        fn resize(&mut self, _d: &mut NullDevice, _pixels: [u32; 2]) -> Result<(), Refusal> {
            Ok(())
        }
        fn fits(&mut self, _d: &mut NullDevice, pixels: [u32; 2]) -> bool {
            !pixels.contains(&0)
        }
        fn detach(&mut self, _d: &mut NullDevice) -> Result<Closure, Refusal> {
            Ok(Closure::Released)
        }
        fn close_lost(&mut self, _device: &mut NullDevice) {}
        fn envelope(&mut self, bytes: &[u8], aside: Option<&Refusal>) -> Result<(), Refusal> {
            self.status.envelope(bytes, aside, &*self.wake);
            Ok(())
        }
        fn output(&mut self, value: Output) {
            self.status.output(value, &*self.wake);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::mpsc;
        use std::time::Instant;

        const PERIOD_NS: u64 = INTERVAL_NS;

        /// The wait reads the clock the host reports: a deadline 20 ms after
        /// `monotonic()` ends the wait about 20 ms later, and an update's target
        /// lies between the readings around it. Answers in at most two seconds.
        fn waits_on_the_host_clock(own_origin: bool) -> Result<(), String> {
            let (tx, rx) = mpsc::channel();
            let wake = NoticeWake::default();
            let signal = wake.clone();
            std::thread::spawn(move || {
                wake.bind();
                let mut host = HeadlessHost::new(
                    AppleClocks::new(),
                    Arc::new(Status::default()),
                    Arc::new(|| {}),
                );
                if own_origin {
                    host.pacer().own_origin = Some(Instant::now());
                }
                let deadline = host.monotonic().0 + 20_000_000;
                let started = Instant::now();
                let armed = wake.arm();
                let waited = host.executor().wait(&armed, Some(deadline), u64::MAX);
                let took = started.elapsed();
                let deadline_ok =
                    matches!(waited, Ok(Wait::Deadline)) && (15..1_000).contains(&took.as_millis());
                host.executor().updates(true).unwrap();
                let before = host.monotonic().0;
                let armed = wake.arm();
                let update = host.executor().wait(&armed, None, u64::MAX);
                let after = host.monotonic().0;
                let target_ok = matches!(update, Ok(Wait::Update { target, .. })
                    if target >= before && target <= after + PERIOD_NS);
                let _ = tx.send((deadline_ok, target_ok, took));
            });
            let answer = rx.recv_timeout(Duration::from_secs(2));
            // A pacer parked on another clock is released so its thread ends.
            signal.signal();
            match answer {
                Ok((true, true, _)) => Ok(()),
                Ok((deadline, target, took)) => Err(format!(
                    "deadline answered in time: {deadline} ({took:?}); target on the host clock: {target}"
                )),
                Err(_) => Err("the wait did not end within two seconds of a 20 ms deadline".into()),
            }
        }

        #[test]
        fn the_headless_wait_reads_the_clock_the_host_reports() {
            waits_on_the_host_clock(false).unwrap();
        }

        /// Seed: a pacer on a clock of its own origin (the forecast clock it
        /// replaced) parks far past the host's deadline, and the check refuses it.
        #[cfg(target_vendor = "apple")]
        #[test]
        fn seeded_a_pacer_on_its_own_clock_is_refused() {
            let why = waits_on_the_host_clock(true).unwrap_err();
            assert!(
                why.contains("two seconds") || why.contains("deadline"),
                "{why}"
            );
        }

        #[test]
        fn the_null_device_keeps_no_frame() {
            let mut d = NullDevice::new(3);
            let frame = Frame {
                commands: Vec::new(),
                bytes: vec![0; 1024],
            };
            for id in 1..=100 {
                d.submit(SubmissionId(id), &frame);
                let replies = d.poll();
                assert_eq!(replies.len(), 1);
                assert!(matches!(replies[0].body, ReplyBody::Committed));
                assert_eq!(replies[0].generation, 3);
            }
            assert!(d.replies.is_empty() && d.replies.capacity() <= 4);
        }
    }
}

#[cfg(test)]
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

#[cfg(test)]
#[test]
fn a_persistent_save_error_is_reported_once_until_success() {
    let dir = std::env::temp_dir().join(format!("world-retry-{}", std::process::id()));
    let file = dir.join("world.save");
    let partial = dir.join("world.save.partial");
    let status = Arc::new(Status::default());
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    status.opened(Some(SaveStore::open(&dir, "world").unwrap()));
    let flush = |bytes: &[u8]| status.envelope(bytes, None, &*wake);
    flush(b"one");
    for n in 0..MAX_PENDING_REFUSALS {
        status.refuse(Refusal(n.to_string()));
    }
    std::fs::create_dir(&partial).unwrap();
    status.enqueue(b"two".to_vec(), &wake).unwrap();
    flush(b"three");
    assert_eq!(std::fs::read(&file).unwrap(), b"one");
    assert_eq!(status.saved().unwrap(), b"three");
    status.refuse(Refusal("later".into()));
    for n in 1..MAX_PENDING_REFUSALS {
        assert_eq!(status.take_refusal().unwrap().0, n.to_string());
    }
    let failure = status.take_refusal().unwrap().0;
    assert!(failure.contains("write a save whole"), "{failure}");
    flush(b"three");
    assert!(status.take_refusal().is_none());
    std::fs::remove_dir(&partial).unwrap();
    flush(b"three");
    assert_eq!(std::fs::read(&file).unwrap(), b"three");
    std::fs::create_dir(&partial).unwrap();
    flush(b"four");
    assert!(status.take_refusal().is_some());
    status.finish(None, true);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn the_view_keeps_the_terminal_reason_when_a_pending_save_fails() {
    let status = Status::default();
    let fail = |reason: &str| status.written(Err(Refusal(reason.into())), &|| {});
    fail("one");
    status.written(Ok(()), &|| {});
    fail("two");
    assert_eq!(status.take_refusal().unwrap().0, "one");
    assert_eq!(status.take_refusal().unwrap().0, "two");
    status.written(Ok(()), &|| {});
    for _ in 1..MAX_PENDING_REFUSALS {
        status.refuse(Refusal("input".into()));
    }
    fail("save");
    status.finish(Some(Refusal("fatal".into())), true);
    let last = std::iter::from_fn(|| status.take_refusal()).last().unwrap();
    assert_eq!(last.0, "fatal");
}

#[cfg(all(test, any(feature = "fixture", not(target_vendor = "apple"))))]
#[test]
fn a_full_queue_keeps_the_save_failure_and_the_reason_the_world_ended() {
    use crate::{view_facts, AppleWindow, Sides, WorldRow, WorldSession};
    let row = WorldRow {
        surface: "full",
        make: |_, _, _, sides| {
            for _ in 1..MAX_PENDING_REFUSALS {
                sides.status.refuse(Refusal("input".into()));
            }
            sides.status.written(Err(Refusal("save".into())), &|| {});
            Err(Refusal("fatal".into()))
        },
    };
    let sides = Sides::new(Arc::new(|| {}));
    let mut world = WorldSession::start_row_with(
        &row,
        AppleWindow::Headless,
        view_facts([64, 64], 1.0),
        sides,
        None,
    )
    .unwrap();
    world.thread.take().unwrap().join().unwrap();
    assert!(world.ended());
    let seen: Vec<_> = std::iter::from_fn(|| world.take_refusal().map(|r| r.0)).collect();
    assert_eq!(seen.len(), MAX_PENDING_REFUSALS);
    assert_eq!(&seen[seen.len() - 2..], ["save", "fatal"]);
}
