//! Only the latest track and the first completion of its current load matter.
use display::{AudioEvent, AudioTrack};

#[derive(Default)]
pub struct State {
    pub track: Option<AudioTrack>,
    pub load: u64,
    pub event: Option<AudioEvent>,
    finished: bool,
}

impl State {
    pub fn update(&mut self, next: Option<&AudioTrack>) -> bool {
        if self.track.as_ref() == next {
            return false;
        }
        let same = self.track.as_ref().zip(next).is_some_and(|(a, b)| {
            a.node == b.node && a.generation == b.generation && a.source == b.source
        });
        if !same || self.finished {
            self.load += 1;
            self.finished = false;
            self.event = None;
        }
        self.track = next.cloned();
        true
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
