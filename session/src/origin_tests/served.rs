//! The counted law through the loop the product runs: a session begun as the product
//! begins one, served by `serve`, its writer behind a door that counts what reaches it
//! (given to `launch`), and driven through its client. Per kind of turn, at 200 and 1,600
//! notes (W10): an add posts one edit and the read its answer demands, and pumps the
//! writer once at each answer's wake (2 posts, 2 pumps). Two adds queued and admitted by
//! one drain before any answer post four: the first edit; at its answer the second edit and
//! the read the first demands, together; at the second's answer its read. Answers ready together
//! may share one wake, so they pump three or four times. The door is held over that run,
//! so both adds are shown admitted while their first edit waits unanswered. Two adds one
//! after the other, each answered first, are a row of their own (4 posts, 4 pumps). A turn
//! that touches no collection and a quiet second post nothing and pump nothing. The seed
//! is a door that pumps the writer after every post as well, which the same check refuses.

use super::closed::Gate;
use super::*;

impl Gate {
    /// The tally once it has reached `least` and then held still for 300 ms: what a turn
    /// caused, all of it, on a machine however loaded. More than the law shows as more.
    fn settled(&self, least: [u64; 2]) -> [u64; 2] {
        let began = Instant::now();
        let (mut last, mut still) = (self.read(), Instant::now());
        loop {
            std::thread::sleep(Duration::from_millis(25));
            let now = self.read();
            let reached = now[0] >= least[0] && now[1] >= least[1];
            if now != last {
                (last, still) = (now, Instant::now());
            } else if reached && still.elapsed() > Duration::from_millis(300) {
                return now;
            }
            assert!(
                began.elapsed() < BOUND,
                "the tally {now:?} never reached {least:?}"
            );
        }
    }
}

/// Each kind of turn's [posts, pumps] on a collection of `rows` notes, through `serve`:
/// an add, two adds in one run, two adds one after the other, a typed turn, and a quiet
/// second.
fn served(rows: usize, excess: bool) -> [[u64; 2]; 5] {
    let data = seeded(rows);
    let path = data.path().canonicalize().unwrap();
    let session = closed::served(&path, crate::origin::END, excess);
    let tally = &session.gate;
    let mut before = tally.settled([0, 0]);
    let mut turns = LAW.iter();
    let mut turn = |act: &dyn Fn()| {
        let (posts, fewest, _) = turns.next().expect("a law for each turn");
        act();
        let after = tally.settled([before[0] + posts, before[1] + fewest]);
        let cost = [after[0] - before[0], after[1] - before[1]];
        before = after;
        cost
    };
    let add = turn(&|| session.add("one"));
    let two = turn(&|| {
        tally.hold();
        session.typed("two");
        // Both presses wait in the queue for the one drain that runs them: a question
        // between them would drain the first, and `Op::Run` runs one event.
        let add = session.found("add");
        let posts = tally.read()[0];
        session.queue_press(add.clone());
        session.queue_press(add);
        let queued = (tally.holding(), tally.read()[0] - posts);
        assert_eq!(queued, (0, 0), "an add was admitted before the drain");
        session.found("draft");
        // Both adds are admitted and shown, the draft's and two rows, while the first
        // edit waits at the door: neither is answered.
        let screen = session.screen();
        let shown = screen.iter().filter(|t| *t == "two").count();
        assert_eq!((tally.holding(), shown), (1, 3), "{screen:?}");
        assert!(tally.release_all(), "the writer runs");
    });
    let serial = turn(&|| {
        let from = tally.read();
        session.add("three");
        tally.settled([from[0] + 2, from[1] + 2]);
        session.press("add");
    });
    let typing = turn(&|| session.typed("no collection"));
    let quiet = turn(&|| std::thread::sleep(Duration::from_secs(1)));
    session.client.call(Op::Close).unwrap();
    [add, two, serial, typing, quiet]
}

/// Per kind of turn: its posts, and the fewest and most pumps.
const LAW: [(u64, u64, u64); 5] = [(2, 2, 2), (4, 3, 4), (4, 4, 4), (0, 0, 0), (0, 0, 0)];

fn lawful(counts: [[u64; 2]; 5]) -> bool {
    (counts.iter().zip(LAW)).all(|([posts, pumps], (law, fewest, most))| {
        *posts == law && (fewest..=most).contains(pumps)
    })
}

fn law_holds(rows: usize) {
    let started = Instant::now();
    let counts = served(rows, false);
    println!("{rows} notes: {counts:?} in {:?}", started.elapsed());
    assert!(lawful(counts), "{rows} notes: {counts:?} against {LAW:?}");
}

/// 25 strict commits seed it.
#[test]
fn each_turn_through_serve_costs_the_law_at_200_notes() {
    law_holds(200);
}

/// 200 strict commits seed it.
#[test]
fn each_turn_through_serve_costs_the_law_at_1600_notes() {
    law_holds(1_600);
}

#[test]
fn a_pump_after_every_post_is_refused() {
    let counts = served(200, true);
    assert!(!lawful(counts), "{counts:?}");
}
