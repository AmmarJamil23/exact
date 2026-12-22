//! A held run hands its caller each tick's picture with the samples of that tick,
//! through a [`Display`] and a [`Recorder`] of the caller's own. A `seeded_` test is
//! a failure a check refuses.
//!
//! To write a video, use [`Film`] as in `film`. Encode each shot as it arrives
//! to avoid keeping the whole video in memory.
//!
//! - Make a [`Recorder`] for each run and set `tape().keep`. Capture a clone in the
//!   closure given to [`Start::consumer`].
//! - Make the inner display at the view's size in pixels. A `size` line in the script
//!   changes the size of the pictures after it.
//! - Write `<tick> draw 1` in the script for each tick after the start except the
//!   last, which the run draws itself. A second draw at one tick has no samples.
//! - Use the samples as they come. A tick's length varies where the rate is not a
//!   multiple of the tick rate, so a fixed count drifts.
//! - Check that `Tape::new_play` is there and its tick is the one the run starts at.
//!   Otherwise the recording missed part of the run.
//! - Keep the sender of the events until the run ends. Without it, a run that has to
//!   draw a frame again can stop as if its window closed.
mod common;

use common::*;
use exact_game_audio::tick_length;
use exact_game_core::{data, InputEvent, InputKind, Player, Tick};
use exact_game_native::{held, Command, Display, Event, Gpu, Options, Session, Shown, Start};
use exact_game_native_sound::{Format, Heard, Recorder, Seed, HELD};
use exact_game_web_sounding::{Args, Sounding};
use exact_gpu_device::{Command as GpuCommand, Frame};
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::mpsc::{channel, Sender};
use std::task::{Context, Poll, Waker};
use std::time::Instant;

/// A picture after a tick and the samples that tick added.
struct Shot {
    tick: u64,
    rgba: Vec<u8>,
    samples: Vec<f32>,
}

/// Shows frames on `screen` and sends each picture with the samples recorded since
/// the one before.
struct Film {
    screen: Box<dyn Display>,
    recorder: Recorder,
    shots: Sender<Shot>,
    /// The expected start until the first picture with sound.
    start: Option<u64>,
}

impl Display for Film {
    fn show(&mut self, frame: Frame, read: bool) -> Result<Shown, String> {
        self.show_for(frame, read, None)
    }
    fn show_for(
        &mut self,
        frame: Frame,
        read: bool,
        session: Option<&Session>,
    ) -> Result<Shown, String> {
        let shown = self.screen.show_for(frame, true, session)?;
        // An upload has no picture, and a lost device's frame is drawn again.
        let Shown::Done(Some(rgba)) = shown else {
            return Ok(shown);
        };
        let sim = session
            .and_then(Session::sim)
            .ok_or("a frame of no world")?;
        let tick = sim.tick().0;
        let mut tape = self.recorder.tape();
        let mut samples = std::mem::take(&mut tape.kept);
        // A run from a paused save has no samples until the script resumes it.
        if let Some(from) = self
            .start
            .filter(|&from| tick > from || !samples.is_empty())
        {
            let new = tape.new_play.ok_or("the recording has no start tick")?;
            ensure!(
                new.tick.0 == from,
                "the recording starts at tick {} but the run starts at tick {from}",
                new.tick.0
            );
            let format = tape.format.ok_or("the recording has no format")?;
            let repeated = new.frames as usize * usize::from(format.channels);
            ensure!(repeated <= samples.len(), "the repeated tick is incomplete");
            samples.drain(..repeated);
            self.start = None;
        }
        drop(tape);
        let kept = read.then(|| rgba.clone());
        let shot = Shot {
            tick,
            rgba,
            samples,
        };
        self.shots.send(shot).map_err(|e| e.to_string())?;
        Ok(Shown::Done(kept))
    }
    fn ready(&mut self) -> Result<bool, String> {
        self.screen.ready()
    }
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String> {
        self.screen.resize(pixels)
    }
    fn paced(&self) -> bool {
        self.screen.paced()
    }
    fn describe(&self) -> String {
        self.screen.describe()
    }
    fn compiles_source(&self) -> bool {
        self.screen.compiles_source()
    }
    fn register_shaders(&mut self, manifest: &[u8]) -> Result<(), String> {
        self.screen.register_shaders(manifest)
    }
}

/// A screen that signals a picture without keeping pixels or upload data.
struct Commands;

impl Display for Commands {
    fn show(&mut self, frame: Frame, read: bool) -> Result<Shown, String> {
        let present = frame
            .commands
            .iter()
            .any(|c| matches!(c, GpuCommand::Present { .. }));
        Ok(Shown::Done((read && present).then(Vec::new)))
    }
    fn resize(&mut self, _: [u32; 2]) -> Result<(), String> {
        Ok(())
    }
    fn paced(&self) -> bool {
        false
    }
    fn describe(&self) -> String {
        "commands".into()
    }
    fn compiles_source(&self) -> bool {
        true
    }
}

/// An odd width, whose rows a readback pads.
const SIZE: [u32; 2] = [321, 181];

fn options(start: Start<Sounding>) -> Options<Sounding> {
    Options {
        title: "Sounding",
        start,
        bindings: None,
        size: SIZE.map(|v| v as f32),
    }
}

fn recorded(recorder: &Recorder, seed: Option<Seed>) -> Start<Sounding> {
    let recorder = recorder.clone();
    recorder.tape().keep = true;
    start().consumer(move |_, reader| {
        let mut heard = Heard::held(&one_shots(), reader, recorder.clone());
        heard.seed = seed;
        Box::new(heard)
    })
}

fn command(ticks: u64) -> Command {
    Command {
        held: true,
        ticks,
        ..Command::default()
    }
}

/// A file of this test's, removed when dropped.
struct Temporary(PathBuf);

impl Temporary {
    fn new(kind: &str, bytes: &[u8]) -> Result<Temporary, String> {
        let name = format!(
            "exact-pictures-{}-{:?}.{kind}",
            std::process::id(),
            std::thread::current().id()
        );
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(Temporary(path))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        drop(std::fs::remove_file(&self.0));
    }
}

fn arguments(paused: bool) -> Vec<u8> {
    data::encode(&Args {
        bodies: 64,
        paused,
        ..Args::default()
    })
}

/// A save of the world at `tick`, which its arguments may have paused there.
fn save_at(tick: u64, paused: bool) -> Result<Temporary, String> {
    let mut world = world()?;
    let _reader = world.reader();
    world.session.advance(tick)?;
    if paused {
        world.session.input(InputEvent {
            at: Tick(tick),
            player: Player(0),
            kind: InputKind::Arguments(arguments(true)),
        })?;
        world.session.advance(1)?;
    }
    ensure!(
        (world.sim().tick().0, world.sim().is_paused()) == (tick, paused),
        "the save is of another tick, or its pause is not {paused}"
    );
    Temporary::new("save", &world.session.save()?)
}

/// Films ticks `from` to `to`, starting from `save` if one is given. The script
/// resumes a save, which may be paused, and draws every tick but the last, which a
/// held run draws itself.
fn film(
    screen: Box<dyn Display>,
    format: Format,
    [from, to]: [u64; 2],
    save: Option<&Temporary>,
    seed: Option<Seed>,
) -> Result<(Vec<Shot>, held::Drawn), String> {
    let mut lines = String::new();
    if save.is_some() {
        let resume = arguments(false);
        let resume: String = resume.iter().map(|b| format!("{b:02x}")).collect();
        lines += &format!("{from} args {resume}\n");
    }
    lines.extend((from + 1..to).map(|t| format!("{t} draw 1\n")));
    let script = Temporary::new("script", lines.as_bytes())?;
    let command = Command {
        input: Some(script.0.clone()),
        load: save.map(|save| save.0.clone()),
        ..command(to - from)
    };
    let recorder = Recorder::new(Some(format));
    let options = options(recorded(&recorder, seed));
    let (shots, taken) = channel();
    let film = Box::new(Film {
        screen,
        recorder,
        shots,
        start: Some(from),
    });
    // A sender dropped before the run ends would read as a closed window.
    let (_open, events) = channel::<Event>();
    let window = Some((film as Box<dyn Display>, &events));
    let (world, drawn) = held::run_on(&options, &command, window, &mut Instant::now())?;
    drop(world);
    Ok((taken.iter().collect(), drawn))
}

/// Each tick has one picture and exactly its own samples: its length by the mixer's
/// rounding, and the blip that tick 30 plays in the picture after it. A run from a
/// save has the same samples once its repeated tick is dropped.
fn matched(format: Format, seed: Option<Seed>) -> Check {
    let (whole, drawn) = film(Box::new(Commands), format, [0, 120], None, seed)?;
    let ticks = |shots: &[Shot]| shots.iter().map(|s| s.tick).collect::<Vec<_>>();
    ensure!(
        ticks(&whole) == (1..=120).collect::<Vec<_>>(),
        "the pictures are of ticks {:?}",
        ticks(&whole)
    );
    for shot in &whole {
        let length = tick_length(Tick(shot.tick - 1), format.rate, 60) as usize;
        ensure!(
            shot.samples.len() == length * usize::from(format.channels),
            "picture {} has {} samples for {length} frames at {format:?}",
            shot.tick,
            shot.samples.len()
        );
    }
    let loud = |shot: &Shot| shot.samples.iter().any(|x| x.abs() > 0.01);
    let heard: Vec<u64> = whole
        .iter()
        .filter(|s| s.tick > 10 && loud(s))
        .map(|s| s.tick)
        .collect();
    ensure!(
        heard.first() == Some(&31),
        "the blip of tick 30 is heard in the pictures {heard:?}"
    );
    let (mut plain, unfilmed) = held::run(&options(start()), &command(120))?;
    ensure!(
        drawn.hash == unfilmed.hash && plain.finish().is_none(),
        "filming changed the world"
    );
    for paused in [false, true] {
        let save = save_at(20, paused)?;
        let (part, _) = film(Box::new(Commands), format, [20, 120], Some(&save), seed)?;
        ensure!(
            ticks(&part) == (21..=120).collect::<Vec<_>>(),
            "from a save, paused {paused}, the pictures are of ticks {:?}",
            ticks(&part)
        );
        for (part, whole) in part.iter().zip(&whole[20..]) {
            ensure!(
                part.samples == whole.samples,
                "from a save, paused {paused}, tick {} has other samples",
                part.tick
            );
        }
    }
    Ok(())
}

/// At 22,050 frames a second a tick is 367 or 368 frames long.
const FORMATS: [Format; 2] = [
    HELD,
    Format {
        rate: 22_050,
        channels: 1,
    },
];

#[test]
fn each_picture_comes_with_its_ticks_samples() -> Check {
    for format in FORMATS {
        matched(format, None)?;
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_late_recording_is_refused_before_the_first_picture() {
    for format in FORMATS {
        let error = film(Box::new(Commands), format, [0, 2], None, Some(Seed::Late))
            .err()
            .expect("a late recording was accepted");
        assert!(error.contains("starts at tick 1"), "{error}");
    }
}

/// Keeping the repeated tick shifts the samples even at a whole number of frames per tick.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_repeated_tick_in_the_first_picture_is_refused() {
    for format in FORMATS {
        let error = matched(format, Some(Seed::Unmarked)).expect_err("the seed was not refused");
        assert!(error.contains("tick 21 has other samples"), "{error}");
    }
}

/// The pixels are those of a run that ends at the picture's tick.
#[test]
fn a_filmed_picture_is_the_picture_a_run_to_its_tick_draws() -> Check {
    let Poll::Ready(adapter) =
        pin!(exact_gpu_wgpu::find_adapter()).poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("an adapter request is pending; fix: run on a native backend")
    };
    if adapter.is_none() {
        eprintln!("NOT RUN: a_filmed_picture_is_the_picture_a_run_to_its_tick_draws: this machine has no adapter");
        return Ok(());
    }
    let (shots, _) = film(Box::new(Gpu::offscreen(SIZE)?), HELD, [0, 40], None, None)?;
    for tick in [1, 31, 40] {
        let command = Command {
            screenshot: Some("not written".into()),
            ..command(tick)
        };
        let picture = held::run(&options(start()), &command)?.1.picture;
        let shot = &shots[tick as usize - 1];
        ensure!(
            shot.rgba.len() == (SIZE[0] * SIZE[1] * 4) as usize
                && picture.as_ref() == Some(&shot.rgba),
            "the picture of tick {tick} is not the one a run to it draws"
        );
    }
    ensure!(shots[0].rgba != shots[39].rgba, "the picture never changes");
    Ok(())
}
