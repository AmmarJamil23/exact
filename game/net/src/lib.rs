//! Ordered control streams for two to four players (LLP 1183.022).
//!
//! The host assigns the slots of a [Room], receives one stream per player
//! and advances the clock. Send all players the same [Frame]s. A client
//! advances immediately using [Prediction::push] and [Prediction::latest].
//! [Prediction::reconcile] confirms a batch and replays any remaining inputs
//! once if a prediction differed. Deliver irreversible effects on confirmation.
//!
//! To reconnect one player, retire the old stream and use [Room::reset].
//! Send a host checkpoint at [Room::tick] and start that player's prediction
//! at the same tick. To restart all streams together, use [Room::new].
//! The transport owns authentication, build agreement and room lifetime.
#![forbid(unsafe_code)]

use exact_game_core::{data, data::Seq, Data, Player};

/// Maximum lead in ticks. Stop predicting while full, then resume on confirmation.
pub const WINDOW: usize = 32;

/// A room freezes its roster at the initial checkpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub enum Seats {
    Two,
    Three,
    Four,
}

impl Seats {
    pub fn new(count: usize) -> Result<Self, Error> {
        match count {
            2 => Ok(Self::Two),
            3 => Ok(Self::Three),
            4 => Ok(Self::Four),
            _ => Err(Error::Invalid),
        }
    }

    pub fn count(self) -> usize {
        self as usize + 2
    }

    /// The tick, the sequence length and one canonical sample per player.
    pub fn frame_bytes(self) -> usize {
        8 + self.count() * 18
    }

    fn index(self, slot: Player) -> Result<usize, Error> {
        let i = usize::from(slot.0);
        (i < self.count()).then_some(i).ok_or(Error::Invalid)
    }
}

pub const MAX_PLAYERS: usize = 4;
/// Indexed by server slot. Entries past [Seats::count] are always neutral.
pub type Inputs = [Controls; MAX_PLAYERS];

/// A game's action bits, movement stick and relative look in game-defined units.
/// Each stick component spans -127 to 127. Look and presses last one tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Data)]
pub struct Controls {
    pub held: u32,
    pub pressed: u32,
    pub movement: [i8; 2],
    pub look: [i16; 2],
}

impl Controls {
    fn held_only(self) -> Self {
        Self {
            held: self.held,
            movement: self.movement,
            ..Self::default()
        }
    }

    fn valid(self, allowed: u32) -> bool {
        (self.held | self.pressed) & !allowed == 0 && !self.movement.contains(&i8::MIN)
    }
}

/// The only client packet. The first sequence is one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Data)]
pub struct Sample {
    pub sequence: u32,
    pub controls: Controls,
}

/// The inputs applied by the host. The tick is the count *after* stepping.
/// For a simulation started at zero, frame 1 completes Exact tick 0. Pass
/// `frame.tick - 1` to the simulation's confirmation API. Each sequence
/// acknowledges all samples from that player through that number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Data)]
pub struct Frame {
    pub tick: u32,
    pub players: Seq<Sample, MAX_PLAYERS>,
}

impl Frame {
    pub fn controls(&self) -> Inputs {
        let mut controls = Inputs::default();
        for (dst, sample) in controls.iter_mut().zip(self.players.iter()) {
            *dst = sample.controls;
        }
        controls
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Sequence,
    Full,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invalid => {
                "invalid roster or controls; fix: agree on 2 to 4 seats and send 18-byte samples with the assigned slot, axes and actions"
            }
            Self::Sequence => "input stream out of order; fix: resume from a fresh host checkpoint",
            Self::Full => "input window full; fix: wait for the next host frame",
        })
    }
}

impl std::error::Error for Error {}

type Queue = Seq<Sample, WINDOW>;

fn discard(queue: &mut Queue, count: usize) {
    if count == 0 {
        return;
    }
    if count == queue.len() {
        return queue.clear();
    }
    let mut tail = Queue::new();
    for &sample in &queue[count..] {
        tail.push(sample)
            .expect("suffix fits the original capacity");
    }
    *queue = tail;
}

/// The host and the confirming client must apply exactly the same prefix.
#[derive(Debug, Default, Clone, Copy, PartialEq, Data)]
struct Applied {
    last: Sample,
    missing: u8,
}

impl Applied {
    fn advance(&mut self, ready: &[Sample]) -> usize {
        let Some((&first, tail)) = ready.split_first() else {
            self.missing = self.missing.saturating_add(1);
            self.last.controls = if self.missing <= 3 {
                self.last.controls.held_only()
            } else {
                Controls::default()
            };
            return 0;
        };
        self.last = first;
        self.missing = 0;
        let mut consumed = 1;
        for next in tail {
            let controls = &mut self.last.controls;
            let input = next.controls;
            if input.pressed != 0
                || input.held_only() != controls.held_only()
                || (controls.pressed != 0 && input.look != [0, 0])
            {
                break;
            }
            let [x, y] = controls.look;
            let [dx, dy] = input.look;
            let (Some(x), Some(y)) = (x.checked_add(dx), y.checked_add(dy)) else {
                break;
            };
            controls.look = [x, y];
            self.last.sequence = next.sequence;
            consumed += 1;
        }
        consumed
    }
}

/// A single ordered, reliable input stream. [Room] owns one per player.
#[derive(Debug, Default)]
pub struct Commands {
    queued: Queue,
    applied: Applied,
}

impl Commands {
    /// Accept one canonical 18-byte sample, checking before queuing.
    pub fn receive(&mut self, bytes: &[u8], allowed: u32) -> Result<(), Error> {
        let input: Sample = data::decode(bytes).map_err(|_| Error::Invalid)?;
        if !input.controls.valid(allowed) {
            return Err(Error::Invalid);
        }
        let previous = self.queued.last().unwrap_or(&self.applied.last);
        if previous.sequence.checked_add(1) != Some(input.sequence) {
            return Err(Error::Sequence);
        }
        self.queued.push(input).map_err(|_| Error::Full)
    }

    /// Advance once on the host clock. After three missing ticks, release all
    /// controls. Combine a backlog of identical holds to avoid accumulating lag.
    pub fn step(&mut self) -> Sample {
        let available = ready(self.queued.len());
        let consumed = self.applied.advance(&self.queued[..available]);
        discard(&mut self.queued, consumed);
        self.applied.last
    }
}

// Only combine a backlog when two samples will still be available.
fn ready(len: usize) -> usize {
    if len > 3 {
        len - 2
    } else {
        len.min(1)
    }
}

/// Client input history. Its size depends only on the unconfirmed lead.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Prediction {
    seats: Seats,
    slot: Player,
    allowed: u32,
    tick: u32,
    sent: u32,
    applied: Applied,
    queued: Queue,
    levels: Inputs,
}

impl Prediction {
    /// Start at a host checkpoint with the same action mask as [Room::new].
    pub fn new(seats: Seats, slot: Player, tick: u32, allowed: u32) -> Result<Self, Error> {
        seats.index(slot)?;
        Ok(Self {
            seats,
            slot,
            allowed,
            tick,
            sent: 0,
            applied: Applied::default(),
            queued: Queue::new(),
            levels: Inputs::default(),
        })
    }

    pub fn tick(&self) -> u32 {
        self.tick
    }

    pub fn push(&mut self, controls: Controls) -> Result<Sample, Error> {
        self.seats.index(self.slot)?;
        if !controls.valid(self.allowed) {
            return Err(Error::Invalid);
        }
        let sequence = self.sent.checked_add(1).ok_or(Error::Sequence)?;
        let sample = Sample { sequence, controls };
        self.queued.push(sample).map_err(|_| Error::Full)?;
        self.sent = sequence;
        Ok(sample)
    }

    fn predict(&self, local: Controls) -> Inputs {
        std::array::from_fn(|i| {
            if i == usize::from(self.slot.0) {
                local
            } else {
                self.levels[i]
            }
        })
    }

    /// Controls for the latest predicted step, in player order.
    pub fn latest(&self) -> Option<Inputs> {
        self.queued
            .last()
            .map(|sample| self.predict(sample.controls))
    }

    /// Low-level single-frame check used by [Self::reconcile]. Returns true
    /// when the predicted timeline needs rebuilding.
    pub fn confirm(&mut self, frame: Frame) -> Result<bool, Error> {
        if frame.players.len() != self.seats.count()
            || frame
                .players
                .iter()
                .any(|p| !p.controls.valid(self.allowed))
        {
            return Err(Error::Invalid);
        }
        let local = self.seats.index(self.slot)?;
        let ack = frame.players[local].sequence;
        let pending = self.sent.checked_sub(ack).ok_or(Error::Sequence)? as usize;
        if self.tick.checked_add(1) != Some(frame.tick) || pending > self.queued.len() {
            return Err(Error::Sequence);
        }
        let count = self.queued.len() - pending;
        let mut applied = self.applied;
        if count > ready(self.queued.len())
            || applied.advance(&self.queued[..count]) != count
            || applied.last != frame.players[local]
            || frame
                .players
                .iter()
                .any(|p| p.sequence == 0 && p.controls != Controls::default())
        {
            return Err(Error::Sequence);
        }
        self.applied = applied;
        let controls = frame.controls();
        let changed = count != 1 || self.predict(self.queued[0].controls) != controls;
        discard(&mut self.queued, count);
        self.tick = frame.tick;
        self.levels = controls.map(Controls::held_only);
        Ok(changed)
    }

    /// The local suffix after the last host acknowledgment, oldest first.
    pub fn pending(&self) -> impl ExactSizeIterator<Item = Inputs> + '_ {
        self.queued
            .iter()
            .map(|sample| self.predict(sample.controls))
    }

    /// Validate the whole batch before advancing either state. On a correction,
    /// return the number of outstanding steps replayed, otherwise return None.
    /// For a Sim use `|sim| sim.checkpoint().open()` as the fork function.
    pub fn reconcile<S>(
        &mut self,
        confirmed: &mut S,
        live: &mut S,
        frames: &[Frame],
        mut step: impl FnMut(&mut S, Inputs),
        fork: impl FnOnce(&mut S) -> S,
    ) -> Result<Option<usize>, Error> {
        let mut next = *self;
        let mut corrected = false;
        for &frame in frames {
            corrected |= next.confirm(frame)?;
        }
        *self = next;
        for frame in frames {
            step(confirmed, frame.controls());
        }
        if !corrected {
            return Ok(None);
        }
        *live = fork(confirmed);
        for input in self.pending() {
            step(live, input);
        }
        Ok(Some(self.queued.len()))
    }
}

/// Independent input queues and one host clock. The transport supplies
/// the authenticated player separately from the packet.
#[derive(Debug)]
pub struct Room {
    tick: u32,
    allowed: u32,
    seats: Seats,
    streams: [Commands; MAX_PLAYERS],
}

impl Room {
    /// All players share one action mask for the lifetime of the room.
    pub fn new(seats: Seats, tick: u32, allowed: u32) -> Self {
        Self {
            seats,
            tick,
            allowed,
            streams: Default::default(),
        }
    }

    /// The tick to pair with a checkpoint taken between steps.
    pub fn tick(&self) -> u32 {
        self.tick
    }

    /// Drop one player's queued and held controls. The replacement starts at
    /// sequence one. The transport must first stop accepting the old stream.
    pub fn reset(&mut self, slot: Player) -> Result<(), Error> {
        self.streams[self.seats.index(slot)?] = Commands::default();
        Ok(())
    }

    pub fn receive(&mut self, slot: Player, bytes: &[u8]) -> Result<(), Error> {
        self.streams[self.seats.index(slot)?].receive(bytes, self.allowed)
    }

    pub fn step(&mut self) -> Result<Frame, Error> {
        self.tick = self.tick.checked_add(1).ok_or(Error::Sequence)?;
        let mut players = Seq::new();
        for stream in &mut self.streams[..self.seats.count()] {
            players.push(stream.step()).expect("one sample per seat");
        }
        Ok(Frame {
            tick: self.tick,
            players,
        })
    }
}
