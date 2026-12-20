//! Operations supplied by the owner of the frame thread.
use crate::{FrameExecutor, Reading, TargetKind};
use exact_game_host::{Format, FrameClock, HostTime, Refusal, WallTime};
use exact_gpu_device::{Device, SurfaceId};

/// The frame-thread host owns its clock readings, surface and output destinations.
pub trait FrameHost<D: Device> {
    type Executor: FrameExecutor<D>;
    type Window: Send;
    fn executor(&mut self) -> &mut Self::Executor;
    fn format(&self) -> Format;
    fn monotonic(&self) -> HostTime;
    fn wall(&self) -> WallTime;
    /// Attach the owned surface at the requested pixels and return its submission target.
    fn attach(
        &mut self,
        d: &mut D,
        window: &Self::Window,
        pixels: [u32; 2],
    ) -> Result<SurfaceId, Refusal>;
    /// Apply the frame thread's target size before taking a frame.
    fn resize(&mut self, d: &mut D, pixels: [u32; 2]) -> Result<(), Refusal>;
    /// Say whether the current drawable can show these pixels without stretching.
    fn fits(&mut self, d: &mut D, pixels: [u32; 2]) -> bool;
    /// Close and release the surface, or identify a lost generation to drop.
    fn detach(&mut self, d: &mut D) -> Result<Closure, Refusal>;
    /// Close a failed generation and release its native resources before returning.
    fn close_lost(&mut self, device: &mut D);
    /// Store a whole save atomically or set refused original bytes aside before proceeding.
    fn envelope(&mut self, bytes: &[u8], aside: Option<&Refusal>) -> Result<(), Refusal>;
    /// Deliver a reading or notice, waking the record reader on RecordReady.
    fn output(&mut self, value: Output);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closure {
    Released,
    DeviceLost,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameTiming {
    pub clock: FrameClock,
    pub kind: TargetKind,
}

/// Request fresh presses at readiness, when a full queue drains and on return.
#[derive(Debug)]
pub enum Output {
    FreshPresses,
    RecordReady,
    /// Emitted once for a window whose holder reached its wait bound.
    WindowTimeout(crate::WindowId),
    Refused(Refusal),
    Reading(Reading),
}
