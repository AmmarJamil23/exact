//! Only the latest track and the first completion of its current load matter.
use display::{AudioEvent, AudioTrack};

#[cfg(windows)]
pub fn button(value: windows::Media::SystemMediaTransportControlsButton) -> Option<&'static str> {
    use windows::Media::SystemMediaTransportControlsButton as Button;
    match value {
        Button::Play => Some("MediaPlay"),
        Button::Pause => Some("MediaPause"),
        _ => None,
    }
}

/// Share the latest worker result. A missing player retires the panel.
#[derive(Default)]
pub struct Status {
    paused: Option<bool>,
    posted: bool,
}

impl Status {
    pub fn publish(&mut self, paused: Option<bool>) -> bool {
        if self.paused == paused {
            return false;
        }
        self.paused = paused;
        !std::mem::replace(&mut self.posted, true)
    }

    pub fn take(&mut self) -> Option<Option<bool>> {
        std::mem::take(&mut self.posted).then_some(self.paused)
    }
}

#[cfg(windows)]
pub fn media_key(param: isize) -> Option<&'static str> {
    use windows_sys::Win32::{
        System::SystemServices::*, UI::WindowsAndMessaging::FAPPCOMMAND_MASK,
    };
    let command = (param as u32 >> 16) & !FAPPCOMMAND_MASK;
    Some(match command {
        APPCOMMAND_MEDIA_PLAY => "MediaPlay",
        APPCOMMAND_MEDIA_PAUSE => "MediaPause",
        APPCOMMAND_MEDIA_PLAY_PAUSE => "MediaPlayPause",
        APPCOMMAND_MEDIA_NEXTTRACK => "MediaTrackNext",
        APPCOMMAND_MEDIA_PREVIOUSTRACK => "MediaTrackPrevious",
        _ => return None,
    })
}

#[derive(Default)]
pub struct State {
    pub track: Option<AudioTrack>,
    pub load: u64,
    pub event: Option<AudioEvent>,
    pub video: bool,
    pub minimized: bool,
    picture: Option<display::Picture>,
    finished: bool,
    live: bool,
}

impl State {
    pub fn update(&mut self, next: Option<&AudioTrack>) -> bool {
        if self.track.as_ref() == next {
            return false;
        }
        let same = self.track.as_ref().zip(next).is_some_and(|(a, b)| {
            a.node == b.node && a.generation == b.generation && a.source == b.source
        });
        if next.is_none() || (same && self.finished) {
            self.live = false;
        }
        if !same || self.finished {
            self.load += 1;
            self.finished = false;
            self.event = None;
            self.picture = None;
        }
        self.track = next.cloned();
        true
    }

    pub fn wants_frame(&self, load: u64) -> bool {
        self.video
            && self.load == load
            && !self.finished
            && !self.minimized
            && self.track.is_some()
            && self.picture.is_none()
    }

    pub fn frame(&mut self, load: u64, picture: display::Picture) -> bool {
        if !self.wants_frame(load) {
            return false;
        }
        self.picture = Some(picture);
        true
    }

    pub fn take_frame(&mut self, key: &str) -> Option<display::Picture> {
        if self.track.as_ref()?.source != key {
            return None;
        }
        self.picture.take()
    }

    /// A pause between tracks keeps the window session without a decoder.
    pub fn session(&mut self, active: bool) -> Option<bool> {
        let track = self.track.as_ref()?;
        self.live = active || (self.live && track.paused && !self.finished);
        self.live.then_some(track.paused)
    }

    pub fn complete(&mut self, load: u64, event: AudioEvent) -> bool {
        if self.load != load || self.finished || self.track.is_none() {
            return false;
        }
        self.finished = true;
        self.event = Some(event);
        true
    }
}
