//! A single MTA worker owns playback for one window. Never hold the
//! mailbox lock while calling a decoder or delivering a Contract event.
#[path = "../audio.rs"]
mod audio;
#[path = "video.rs"]
mod video;

use crate::{AudioEvent, AudioFiles, AudioTrack};
use audio::State;
pub(crate) use audio::Status;
pub(super) use audio::{button, media_key};
use std::{
    sync::{mpsc, Arc, Mutex},
    thread,
};
use windows::{
    core::{Error, Result, HSTRING},
    Foundation::TypedEventHandler,
    Media::{Core::MediaSource, Playback::MediaPlayer},
    Storage::Streams::IRandomAccessStream,
    Win32::{System::WinRT::*, UI::Shell::SHCreateMemStream},
};

pub(super) struct Playback {
    state: Arc<Mutex<State>>,
    signal: mpsc::SyncSender<()>,
}

impl Playback {
    pub(super) fn start<'scope>(
        scope: &'scope thread::Scope<'scope, '_>,
        files: AudioFiles,
        wake: impl Fn() + Send + Sync + 'static,
        publish: impl Fn(Option<bool>) + Send + 'scope,
    ) -> Self {
        let (signal, incoming) = mpsc::sync_channel(1);
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let wake = Arc::new(wake);
        scope.spawn(move || {
            let runtime = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
            let mut current = None;
            while incoming.recv().is_ok() {
                let (load, track, video) = {
                    let state = shared.lock().unwrap();
                    (state.load, state.track.clone(), state.video)
                };
                if current.as_ref().is_some_and(|p: &Player| p.load != load) {
                    current = None;
                }
                let Some(track) = track else {
                    publish(None);
                    continue;
                };
                let mailbox = shared.clone();
                let notify = wake.clone();
                let finish = Arc::new(move |event| {
                    if mailbox.lock().unwrap().complete(load, event) {
                        notify();
                    }
                });
                let latest =
                    |state: &State| state.load == load && state.track.as_ref() == Some(&track);
                let result = match &current {
                    Some(active) if track.paused => active.player.Pause(),
                    Some(active) => active.player.Play(),
                    None if track.paused => Ok(()),
                    None => runtime.clone().and_then(|_| {
                        let file = files.get(&track.source).ok_or_else(Error::empty)?;
                        if video != (file.mime == "video/mp4") {
                            return Err(Error::empty());
                        }
                        let active = Player::open(load, file, finish.clone(), |player| {
                            if video {
                                video::attach(
                                    player,
                                    load,
                                    shared.clone(),
                                    wake.clone(),
                                    finish.clone(),
                                )?;
                            }
                            Ok(())
                        })?;
                        if latest(&shared.lock().unwrap()) {
                            active.player.Play()?;
                            current = Some(active);
                        }
                        Ok(())
                    }),
                };
                if result.is_err() {
                    current = None;
                    finish(AudioEvent::Error);
                }
                let mut state = shared.lock().unwrap();
                if latest(&state) {
                    let status = state.session(current.is_some());
                    drop(state);
                    publish(status);
                }
            }
            drop(current);
            if runtime.is_ok() {
                unsafe { RoUninitialize() };
            }
        });
        Self { state, signal }
    }

    pub(super) fn pictures(&self) -> display::Pictures {
        let state = self.state.clone();
        Box::new(move |key| state.lock().unwrap().take_frame(key))
    }

    pub(super) fn update(
        &self,
        next: Option<&AudioTrack>,
        video: bool,
        minimized: bool,
    ) -> Option<AudioEvent> {
        let mut state = self.state.lock().unwrap();
        state.video = video;
        state.minimized = minimized;
        if state.update(next) {
            let _ = self.signal.try_send(());
        }
        state.event.take()
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.state.lock().unwrap().update(None);
    }
}

struct Player {
    load: u64,
    player: MediaPlayer,
    source: MediaSource,
}

impl Player {
    fn open(
        load: u64,
        file: &crate::AudioFile,
        finish: Arc<dyn Fn(AudioEvent) + Send + Sync>,
        configure: impl FnOnce(&MediaPlayer) -> Result<()>,
    ) -> Result<Self> {
        let bytes = unsafe { SHCreateMemStream(Some(&file.bytes)) }.ok_or_else(Error::empty)?;
        let stream: IRandomAccessStream =
            unsafe { CreateRandomAccessStreamOverStream(&bytes, BSOS_DEFAULT)? };
        let source = MediaSource::CreateFromStream(&stream, &HSTRING::from(file.mime))?;
        let active = Self {
            load,
            player: MediaPlayer::new()?,
            source,
        };
        let player = &active.player;
        player.SetAutoPlay(false)?;
        player.CommandManager()?.SetIsEnabled(false)?;
        configure(player)?;
        let ended = finish.clone();
        player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            ended(AudioEvent::Ended);
            Ok(())
        }))?;
        player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            finish(AudioEvent::Error);
            Ok(())
        }))?;
        player.SetSource(&active.source)?;
        Ok(active)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.player.Close();
        let _ = self.source.Close();
    }
}
