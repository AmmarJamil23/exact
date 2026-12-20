use exact_game_host::{
    Counts, Event, Format, Frame, FrameClock, HostTime, Input as HostInput, Made, Next,
    Origin as Caller, Refusal, ViewFacts, WallTime, World as HostWorld, MAX_POST_BYTES,
};
use exact_game_hosted::{DeviceEvent, Field, HostedWorld, ABSENCE_TOPIC, POST_TOPIC, VIEW};
use exact_game_session::{core::*, Origin, Renderer, Session};
use exact_gpu_device::{Command, Device, Recorder, ReplyBody, Submissions};

const PERIOD: u64 = 16_666_667;
const LABEL: Publication<String> = Publication::named("label");
const TOTAL: Publication<Option<u32>> = Publication::named("total");

#[derive(Clone, Data)]
struct Hud {
    #[data(owned)]
    label: String,
    total: u32,
}
components! { resources: [Hud] }

struct Example;
impl Game for Example {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(publish::list())
            .list(exact_game_2d::list())
    }
    fn setup(world: &mut World, _: &()) {
        world.insert_resource(Hud {
            label: "warm".into(),
            total: 0,
        });
    }
    fn tick(world: &mut World, input: &Input, _: &()) {
        for message in input.messages() {
            if message.topic != "app" && message.topic != "other" {
                continue;
            }
            let mut hud = world.resource_mut::<Hud>();
            hud.total = hud.total * 10 + u32::from(message.topic == "app") + 1;
            hud.label = message.value().unwrap();
        }
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(4.0)));
    }
    fn present(world: &Read, present: &mut Present, _: &Settings) {
        present.global(|out| {
            let hud = out.resource::<Hud>(world);
            if hud.label != "withdraw" {
                out.look(Publish::new(LABEL, &hud.label));
            }
            out.look(Publish::new(TOTAL, &(hud.total > 0).then_some(hud.total)));
        });
    }
}

fn post(caller: Caller, text: &str) -> Result<Inbound, Refusal> {
    Ok(Inbound {
        topic: match caller {
            Caller::App => "app",
            _ => "other",
        }
        .into(),
        payload: data::encode(&text.to_owned()),
    })
}

fn session() -> Session {
    let mut session = Session::new(0, 0);
    session
        .make(|| {
            Ok(Origin::of::<Example>(
                Identity::default(),
                vec![],
                0,
                |_| {},
            ))
        })
        .unwrap();
    session.devices(Default::default()).unwrap();
    session
}

fn world() -> HostedWorld {
    HostedWorld::new(session(), None)
        .unwrap()
        .with_posts(post)
        .with_fields([Field::of(LABEL), Field::of(TOTAL)])
}

fn attach(world: &mut dyn HostWorld<DeviceEvent>) {
    world
        .shaders(Format::Rgba8Unorm, 0, &mut |_| Ok(()))
        .unwrap();
    world
        .view(ViewFacts {
            points: [64.; 2],
            scale: 1.,
            safe: [0.; 4],
        })
        .unwrap();
}

fn draw(world: &mut dyn HostWorld<DeviceEvent>, n: u64) -> (exact_game_host::FrameAnswer, Frame) {
    let mut frame = Frame {
        commands: vec![],
        bytes: vec![],
    };
    let answer = world
        .frame(
            FrameClock {
                began: HostTime(n * PERIOD),
                target: HostTime((n + 1) * PERIOD),
                period: PERIOD,
            },
            &mut frame,
        )
        .unwrap();
    (answer, frame)
}

#[test]
fn restored_posts_are_delivered_before_live_posts_and_keep_their_origin() {
    let mut first = world();
    attach(&mut first);
    first
        .admit(HostInput::Post {
            at: HostTime(0),
            text: "\u{1}origin:tool\u{1}tool text",
        })
        .unwrap();
    let save = first.save(WallTime(12)).unwrap();
    assert!(first
        .save(WallTime(11))
        .unwrap_err()
        .0
        .contains("newer envelope"));
    let Made::Ready {
        mut world,
        occupancy,
    } = world().into_made(Some(&save), WallTime(8)).unwrap()
    else {
        panic!("saved post refused")
    };
    assert_eq!(occupancy.entries, 1);
    assert_eq!(occupancy.post_bytes, "\u{1}origin:tool\u{1}tool text".len());
    attach(world.as_mut());
    world
        .admit(HostInput::Post {
            at: HostTime(PERIOD),
            text: "live",
        })
        .unwrap();
    assert_eq!(draw(world.as_mut(), 0).0.occupancy.entries, 2);
    let answer = draw(world.as_mut(), 1).0;
    assert_eq!(
        answer.inputs,
        Counts {
            admitted: 1,
            clamped: 0
        }
    );
    assert_eq!(answer.occupancy, Default::default());
    let mut record = String::new();
    assert_eq!(world.record(&mut record).unwrap().sequence, Some(1));
    assert_eq!(record, r#"{"label":"live","total":12}"#);
}

#[test]
fn plain_records_retain_a_refused_field_through_cold_restore() {
    let mut first = world();
    attach(&mut first);
    draw(&mut first, 0);
    let mut record = String::new();
    assert_eq!(first.record(&mut record).unwrap().sequence, Some(1));
    assert_eq!(record, r#"{"label":"warm","total":null}"#);
    let too_long = "x".repeat(4097);
    first
        .admit(HostInput::Post {
            at: HostTime(PERIOD),
            text: &too_long,
        })
        .unwrap();
    assert!(first
        .admit(HostInput::Post {
            at: HostTime(PERIOD),
            text: &"x".repeat(MAX_POST_BYTES)
        })
        .unwrap_err()
        .0
        .contains("post bytes"));
    draw(&mut first, 1);
    let answer = first.record(&mut record).unwrap();
    assert_eq!(answer.sequence, Some(2));
    assert_eq!(answer.refused.len(), 1);
    assert!(answer.refused[0].0.starts_with("label."));
    assert_eq!(record, r#"{"label":"warm","total":2}"#);
    assert!(first.record(&mut record).unwrap().refused.is_empty());
    let kept = first.save(WallTime(4)).unwrap();
    let Made::Ready { mut world, .. } = world().into_made(Some(&kept), WallTime(5)).unwrap() else {
        panic!("valid record envelope refused")
    };
    attach(world.as_mut());
    assert_eq!(world.record(&mut record).unwrap().sequence, Some(1));
    assert_eq!(record, r#"{"label":"warm","total":2}"#);
}

#[test]
fn keyed_shader_registration_is_retried_and_repeated_after_loss() {
    use exact_game_drift as drift;
    let mut renderer = Renderer::new(Default::default(), 0, 0);
    renderer.record_selections().unwrap();
    drift::interactive::producers(&mut renderer);
    let mut bundle = renderer
        .shader_table(exact_game_render_core::text_key)
        .unwrap()
        .encode();
    bundle.extend(b"registered manifest");
    let Made::Ready { mut world, .. } =
        drift::make_hosted_with_bundle("{}", None, WallTime(0), Some(&bundle)).unwrap()
    else {
        panic!("fresh Drift constructor set a save aside");
    };
    let mut attempts = 0;
    let mut register = |manifest: &[u8]| {
        assert_eq!(manifest, b"registered manifest");
        attempts += 1;
        if attempts == 1 {
            Err("executor refused the manifest".into())
        } else {
            Ok(())
        }
    };
    assert!(world.shaders(Format::Rgba8Unorm, 3, &mut register).is_err());
    let facts = ViewFacts {
        points: [64.; 2],
        scale: 1.,
        safe: [0.; 4],
    };
    assert!(world.view(facts).is_err());
    world.shaders(Format::Rgba8Unorm, 3, &mut register).unwrap();
    world.view(facts).unwrap();
    for generation in 3..=4 {
        let (_, frame) = draw(world.as_mut(), u64::from(generation));
        assert!(frame.commands.iter().any(|c| matches!(c, Command::CreateBakedShaderModule(handle, ..) if handle.generation == generation)));
        assert!(!frame
            .commands
            .iter()
            .any(|c| matches!(c, Command::CreateShaderModule(..))));
        if generation == 3 {
            world.state(Event::Lose, WallTime(10)).unwrap();
            world.state(Event::Recover, WallTime(11)).unwrap();
            world.shaders(Format::Rgba8Unorm, 4, &mut register).unwrap();
        }
    }
    assert_eq!(attempts, 3);
}

#[test]
fn arrival_submits_uploads_without_claiming_a_picture_or_running_ticks() {
    use exact_game_asset::Missed;
    use exact_game_render_core::Filter;
    use exact_game_session::Arrives;

    struct Arrival;
    impl Arrives for Arrival {
        fn wanted(&self) -> Vec<u64> {
            Vec::new()
        }
        fn record(&mut self, digest: u64, _: Vec<u8>) -> Result<(), Missed> {
            Err((exact_game_asset::Refused::Digest, digest))
        }
        fn missing(&self) -> Option<u64> {
            None
        }
        fn step(&mut self, renderer: &mut Renderer, _: u32) -> Result<bool, Missed> {
            exact_game_2d::write(
                renderer,
                Filter::Nearest,
                0,
                [0, 0, 1, 1],
                &[31, 63, 127, 255],
            );
            Ok(true)
        }
    }

    let mut session = session();
    session
        .shelve_with(vec![], |renderer, _, _| {
            renderer.add(exact_game_drift::sprites().layers(Filter::Nearest, 1, [1; 2]));
            Ok(Arrival)
        })
        .unwrap();
    let mut world = HostedWorld::new(session, None).unwrap();
    attach(&mut world);
    let mut device = Recorder::new(0, Default::default());
    let mut ids = Submissions::default();
    let (answer, upload) = draw(&mut world, 0);
    assert_eq!(answer.picture, None);
    assert_eq!(answer.inputs, Counts::default());
    assert!(upload
        .commands
        .iter()
        .any(|c| matches!(c, Command::WriteTexture(..))));
    ids.submit(&mut device, &upload);
    let replies = device.poll();
    assert!(
        matches!(replies[0].body, ReplyBody::Committed),
        "{replies:?}"
    );
    assert_eq!(draw(&mut world, 1).0.picture, None);
    let (picture, drawn) = draw(&mut world, 2);
    assert!(picture.picture.is_some());
    assert_eq!(picture.inputs, Counts::default());
    ids.submit(&mut device, &drawn);
    let replies = device.poll();
    assert!(
        matches!(replies[0].body, ReplyBody::Committed),
        "{replies:?}"
    );
}

#[test]
fn cold_record_omits_a_field_withdrawn_since_the_last_poll() {
    let mut first = world();
    attach(&mut first);
    draw(&mut first, 0);
    let mut record = String::new();
    first.record(&mut record).unwrap();
    assert_eq!(record, r#"{"label":"warm","total":null}"#);
    first
        .admit(HostInput::Post {
            at: HostTime(PERIOD),
            text: "withdraw",
        })
        .unwrap();
    draw(&mut first, 1);
    let save = first.save(WallTime(1)).unwrap();
    first.record(&mut record).unwrap();
    assert_eq!(record, r#"{"total":2}"#);
    let Made::Ready { mut world, .. } = world().into_made(Some(&save), WallTime(2)).unwrap() else {
        panic!("valid save set aside")
    };
    attach(world.as_mut());
    world.record(&mut record).unwrap();
    assert_eq!(record, r#"{"total":2}"#);
}

#[test]
fn paused_greybox_keeps_inputs_waiting_without_acknowledging() {
    let Made::Ready { mut world, .. } =
        exact_game_greybox::make_hosted(r#"{"paused": true}"#, None, WallTime(0)).unwrap()
    else {
        panic!("fresh paused Grey Box set a save aside");
    };
    attach(world.as_mut());
    draw(world.as_mut(), 0);
    world
        .admit(HostInput::Device {
            at: HostTime(PERIOD),
            event: DeviceEvent::Key("KeyW".into(), true),
        })
        .unwrap();
    world
        .admit(HostInput::Focus {
            at: HostTime(PERIOD),
            focused: false,
        })
        .unwrap();
    for index in 1..=3 {
        let answer = draw(world.as_mut(), index).0;
        assert_eq!(answer.inputs, Counts::default());
        assert_eq!(answer.occupancy.entries, 2);
        assert_eq!(answer.next, Next::Rest);
    }
}

#[test]
fn focus_loss_save_matches_continuing_and_cold_restored_drift() {
    use exact_game_drift as drift;

    let mut live = drift::hosted(drift::Args::default()).unwrap();
    attach(&mut live);
    draw(&mut live, 0);
    live.admit(HostInput::Device {
        at: HostTime(PERIOD),
        event: DeviceEvent::Key("Space".into(), true),
    })
    .unwrap();
    live.admit(HostInput::Focus {
        at: HostTime(PERIOD),
        focused: false,
    })
    .unwrap();
    let saved = live.save(WallTime(10)).unwrap();

    let Made::Ready {
        world: mut cold, ..
    } = drift::make_hosted("{}", Some(&saved), WallTime(10)).unwrap()
    else {
        panic!("valid focus-loss save set aside");
    };
    attach(cold.as_mut());
    draw(cold.as_mut(), 0);

    let mut baseline = drift::hosted(drift::Args::default()).unwrap();
    attach(&mut baseline);
    draw(&mut baseline, 0);
    baseline
        .admit(HostInput::Focus {
            at: HostTime(PERIOD),
            focused: false,
        })
        .unwrap();

    for index in 1..=3 {
        draw(&mut live, index);
        draw(cold.as_mut(), index);
        draw(&mut baseline, index);
    }
    let live_after = live.save(WallTime(20)).unwrap();
    let cold_after = cold.save(WallTime(20)).unwrap();
    let baseline_after = baseline.save(WallTime(20)).unwrap();
    assert_eq!(live_after, cold_after);
    assert_eq!(live_after, baseline_after);
}

#[test]
fn cold_restore_remembers_committed_focus_loss() {
    use exact_game_drift as drift;

    let mut first = drift::hosted(drift::Args::default()).unwrap();
    attach(&mut first);
    draw(&mut first, 0);
    first
        .admit(HostInput::Focus {
            at: HostTime(PERIOD),
            focused: false,
        })
        .unwrap();
    draw(&mut first, 1);
    let saved = first.save(WallTime(10)).unwrap();

    let Made::Ready {
        world: mut restored,
        ..
    } = drift::make_hosted("{}", Some(&saved), WallTime(10)).unwrap()
    else {
        panic!("valid unfocused save set aside");
    };
    attach(restored.as_mut());
    draw(restored.as_mut(), 0);

    let mut untouched = drift::hosted(drift::Args::default()).unwrap();
    attach(&mut untouched);
    draw(&mut untouched, 0);
    untouched
        .admit(HostInput::Focus {
            at: HostTime(PERIOD),
            focused: false,
        })
        .unwrap();
    draw(&mut untouched, 1);

    for target in [
        &mut first as &mut dyn HostWorld<DeviceEvent>,
        restored.as_mut(),
    ] {
        target
            .admit(HostInput::Device {
                at: HostTime(2 * PERIOD),
                event: DeviceEvent::Key("Space".into(), true),
            })
            .unwrap();
        target
            .admit(HostInput::Device {
                at: HostTime(2 * PERIOD),
                event: DeviceEvent::Key("ArrowRight".into(), true),
            })
            .unwrap();
    }
    for index in 2..=4 {
        draw(&mut first, index);
        draw(&mut untouched, index);
    }
    for index in 1..=3 {
        draw(restored.as_mut(), index);
    }
    assert_eq!(
        first.save(WallTime(20)).unwrap(),
        restored.save(WallTime(20)).unwrap()
    );
    assert_eq!(
        restored.save(WallTime(20)).unwrap(),
        untouched.save(WallTime(20)).unwrap()
    );

    // Regaining focus re-enables device input.
    restored
        .admit(HostInput::Focus {
            at: HostTime(4 * PERIOD),
            focused: true,
        })
        .unwrap();
    restored
        .admit(HostInput::Device {
            at: HostTime(4 * PERIOD),
            event: DeviceEvent::Key("ArrowRight".into(), true),
        })
        .unwrap();
    draw(restored.as_mut(), 4);
    draw(&mut untouched, 5);
    assert_ne!(
        restored.save(WallTime(30)).unwrap(),
        untouched.save(WallTime(30)).unwrap()
    );
}

#[test]
fn view_safe_area_reaches_game_on_attach_and_inset_only_resize() {
    struct SafeAreaGame;
    impl Game for SafeAreaGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(_: &Read, _: &mut Present, _: &Settings) {}
        fn view(_: &Read, view: &mut ViewTick) {
            let safe = view.safe_area();
            view.camera(Camera::new(
                math::Pose {
                    translation: math::Vec3::new(safe.top, safe.right, safe.bottom),
                    ..math::Pose::IDENTITY
                },
                Lens::orthographic(safe.left + 1.0),
            ));
        }
    }

    let mut session = Session::new(0, 0);
    session
        .make(|| {
            Ok(Origin::of::<SafeAreaGame>(
                Identity::default(),
                vec![],
                0,
                |_| {},
            ))
        })
        .unwrap();
    let mut world = HostedWorld::new(session, None).unwrap();
    world
        .shaders(Format::Rgba8Unorm, 0, &mut |_| Ok(()))
        .unwrap();

    let observed = |world: &HostedWorld| {
        let camera = world.session().view(VIEW).unwrap().camera().unwrap().0;
        let left = match camera.lens {
            Lens::Orthographic { height, .. } => height - 1.0,
            _ => panic!("expected orthographic lens"),
        };
        [
            camera.pose.translation.x,
            camera.pose.translation.y,
            camera.pose.translation.z,
            left,
        ]
    };

    world
        .view(ViewFacts {
            points: [390.0, 844.0],
            scale: 3.0,
            safe: [59.0, 12.0, 34.0, 8.0],
        })
        .unwrap();
    assert_eq!(observed(&world), [59.0, 12.0, 34.0, 8.0]);

    // Inset-only resize: points and scale stay identical while insets change.
    world
        .view(ViewFacts {
            points: [390.0, 844.0],
            scale: 3.0,
            safe: [0.0, 0.0, 0.0, 0.0],
        })
        .unwrap();
    assert_eq!(observed(&world), [0.0, 0.0, 0.0, 0.0]);

    world
        .view(ViewFacts {
            points: [390.0, 844.0],
            scale: 3.0,
            safe: [44.0, 0.0, 34.0, 0.0],
        })
        .unwrap();
    assert_eq!(observed(&world), [44.0, 0.0, 34.0, 0.0]);
}

#[test]
fn first_resumed_tick_observes_absence_and_second_observes_zero() {
    #[derive(Clone, Default, Data)]
    struct AbsenceLog {
        #[data(owned)]
        per_tick: Vec<u64>,
    }
    components! { resources: [AbsenceLog] }

    const AWAY_PUB: Publication<Vec<u64>> = Publication::named("away");

    struct AbsenceGame;
    impl Game for AbsenceGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list()).list(publish::list())
        }
        fn setup(w: &mut World, _: &()) {
            w.insert_resource(AbsenceLog::default());
        }
        fn tick(w: &mut World, input: &Input, _: &()) {
            let away = input
                .messages()
                .iter()
                .filter(|m| m.topic == ABSENCE_TOPIC)
                .filter_map(|m| m.value::<u64>().ok())
                .sum();
            w.resource_mut::<AbsenceLog>().per_tick.push(away);
        }
        fn present(read: &Read, out: &mut Present, _: &Settings) {
            out.global(|out| {
                let log = out.resource::<AbsenceLog>(read);
                out.look(Publish::new(AWAY_PUB, &log.per_tick));
            });
        }
        fn view(_: &Read, view: &mut ViewTick) {
            view.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(4.0)));
        }
    }

    let make = || {
        let mut session = Session::new(0, 0);
        session
            .make(|| {
                Ok(Origin::of::<AbsenceGame>(
                    Identity::default(),
                    vec![],
                    0,
                    |_| {},
                ))
            })
            .unwrap();
        HostedWorld::new(session, None)
            .unwrap()
            .with_fields([Field::of(AWAY_PUB)])
    };

    let mut world = make();
    attach(&mut world);
    draw(&mut world, 0);
    draw(&mut world, 1); // tick 1: no absence -> 0
    world.state(Event::Hide, WallTime(100)).unwrap();
    world.state(Event::Show, WallTime(250)).unwrap();
    draw(&mut world, 2); // primes clock after Show (0 ticks)
    draw(&mut world, 3); // tick 2: first resumed tick -> 150
                         // Wake the resting clock so tick 3 runs and observes zero absence.
    world
        .admit(HostInput::Focus {
            at: HostTime(5 * PERIOD),
            focused: true,
        })
        .unwrap();
    draw(&mut world, 4); // primes clock (0 ticks)
    draw(&mut world, 5); // tick 3: second resumed tick -> 0
    let mut record = String::new();
    world.record(&mut record).unwrap();
    assert_eq!(record, r#"{"away":[0,150,0]}"#);

    // Cold restore delivers accrued absence on tick 1 and zero on tick 2.
    let saved = world.save(WallTime(300)).unwrap();
    let Made::Ready {
        world: mut restored,
        ..
    } = make().into_made(Some(&saved), WallTime(700)).unwrap()
    else {
        panic!("valid absence save set aside");
    };
    attach(restored.as_mut());
    draw(restored.as_mut(), 0); // primes clock
    draw(restored.as_mut(), 1); // first resumed tick -> 400
    restored
        .admit(HostInput::Focus {
            at: HostTime(3 * PERIOD),
            focused: true,
        })
        .unwrap();
    draw(restored.as_mut(), 2); // primes clock
    draw(restored.as_mut(), 3); // second resumed tick -> 0
    restored.record(&mut record).unwrap();
    assert_eq!(record, r#"{"away":[0,150,0,400,0]}"#);
}

#[test]
fn silent_hosted_greybox_drains_confirmed_outbox_with_digest_parity() {
    use exact_game_greybox as greybox;

    let mut hosted = greybox::hosted(greybox::Args::default()).unwrap();
    attach(&mut hosted);
    draw(&mut hosted, 0);

    let mut direct = Session::new(0, 0);
    direct
        .make_with(
            || {
                Ok(Origin::of::<greybox::Greybox>(
                    greybox::IDENTITY,
                    data::encode(&greybox::Args::default()),
                    greybox::SEED,
                    greybox::host::producers,
                ))
            },
            |generation, lifetime| Renderer::for_post(Default::default(), generation, lifetime),
        )
        .unwrap();
    direct.devices(greybox::bindings()).unwrap();
    let reader = direct.reader();
    direct.attach(VIEW, [64.0, 64.0], 1.0).unwrap();

    hosted
        .admit(HostInput::Device {
            at: HostTime(PERIOD),
            event: DeviceEvent::Key("KeyA".into(), true),
        })
        .unwrap();
    direct
        .device(DeviceEvent::Key("KeyA".into(), true))
        .unwrap();

    let mut save_at_30 = 0usize;
    let mut total_cues = 0usize;
    for index in 1..=200 {
        draw(&mut hosted, index);
        direct.advance(1).unwrap();
        direct
            .take(&reader, &mut |_, unread| {
                total_cues += unread.entries.len();
            })
            .unwrap();
        if index == 30 {
            save_at_30 = hosted.session().sim().unwrap().save().len();
        }
    }
    let save_at_200 = hosted.session().sim().unwrap().save().len();
    assert!(
        total_cues >= 20,
        "expected Grey Box footsteps to emit cues, got {total_cues}"
    );
    assert!(
        save_at_200 <= save_at_30 + 64,
        "silent hosted Grey Box save grew with undelivered cues: at 30={save_at_30}, at 200={save_at_200}"
    );
    assert_eq!(
        hosted.session().next_tick(),
        direct.next_tick(),
        "tick counts should match"
    );
    assert_eq!(
        hosted.session().sim().unwrap().emitted_digest(),
        direct.sim().unwrap().emitted_digest()
    );
    assert_eq!(
        hosted.session().sim().unwrap().hash(),
        direct.sim().unwrap().hash()
    );
}

/// Draws from frame `from` until the world rests: the next frame's index.
fn settle(world: &mut dyn HostWorld<DeviceEvent>, from: u64) -> u64 {
    for index in from..from + 600 {
        if draw(world, index).0.next == Next::Rest {
            return index + 1;
        }
    }
    panic!("the world never rested");
}

#[test]
fn a_save_wakes_a_resting_world_to_release_held_controls_as_a_cold_restore_does() {
    use exact_game_drift as drift;

    let resting = drift::Args {
        movers: 0,
        ..drift::Args::default()
    };
    let mut live = drift::hosted(resting).unwrap();
    attach(&mut live);
    draw(&mut live, 0);
    live.admit(HostInput::Device {
        at: HostTime(PERIOD),
        event: DeviceEvent::Key("Space".into(), true),
    })
    .unwrap();
    let index = settle(&mut live, 1);
    let held = live.session().sim().unwrap().holding();
    live.capture(WallTime(11)).unwrap();
    let index = settle(&mut live, index);
    assert_eq!(live.session().sim().unwrap().holding(), held);
    assert!(!held.is_empty());
    let saved = live.save(WallTime(10)).unwrap();

    let Made::Ready {
        world: mut cold, ..
    } = drift::make_hosted(r#"{"rest": true}"#, Some(&saved), WallTime(10)).unwrap()
    else {
        panic!("a resting Drift's save was set aside");
    };
    attach(cold.as_mut());
    settle(&mut live, index);
    settle(cold.as_mut(), index);
    assert!(live.session().sim().unwrap().holding().is_empty());
    assert_eq!(
        live.save(WallTime(20)).unwrap(),
        cold.save(WallTime(20)).unwrap()
    );
}

#[test]
fn a_tick_that_pauses_ends_its_frame_and_later_inputs_wait() {
    use exact_game_greybox as greybox;

    let mut session = Session::new(0, 0);
    session
        .make_with(
            || {
                Ok(Origin::of::<greybox::Greybox>(
                    greybox::IDENTITY,
                    data::encode(&greybox::Args::default()),
                    greybox::SEED,
                    greybox::host::producers,
                ))
            },
            |generation, lifetime| Renderer::for_post(Default::default(), generation, lifetime),
        )
        .unwrap();
    session.devices(greybox::bindings()).unwrap();
    let paused = greybox::Args {
        paused: true,
        ..greybox::Args::default()
    };
    session
        .input(InputEvent {
            at: Tick(5),
            player: Player(0),
            kind: InputKind::Arguments(data::encode(&paused)),
        })
        .unwrap();
    let mut world = HostedWorld::new(session, None).unwrap();
    attach(&mut world);
    let mut index = 0;
    while world.session().next_tick() != Some(Tick(4)) {
        draw(&mut world, index);
        index += 1;
        assert!(index < 20, "Grey Box ran no ticks");
    }
    // Two periods are skipped, so the next frame is due three ticks; its first
    // tick, the fifth, starts the pause.
    let began = index + 2;
    for (age, key) in [(2, "KeyW"), (1, "KeyA"), (0, "KeyD")] {
        world
            .admit(HostInput::Device {
                at: HostTime((began - age) * PERIOD),
                event: DeviceEvent::Key(key.into(), true),
            })
            .unwrap();
    }
    let (answer, _) = draw(&mut world, began);
    assert_eq!(world.session().next_tick(), Some(Tick(5)));
    assert!(world.session().sim().unwrap().is_paused());
    assert_eq!(
        answer.inputs,
        Counts {
            admitted: 1,
            clamped: 0
        }
    );
    assert_eq!(answer.occupancy.entries, 2);
    assert_eq!(answer.next, Next::Rest);
    let (resting, _) = draw(&mut world, began + 1);
    assert_eq!(resting.inputs, Counts::default());
    assert_eq!(resting.occupancy.entries, 2);
}

#[test]
fn a_supplied_origin_without_content_reopens_its_own_save() {
    use exact_game_drift::{interactive, SEED};

    let supplied = || {
        let mut args = data::Writer::new();
        args.u32(0);
        args.raw(&data::encode(&interactive::Args::default()));
        let args = args.into_bytes();
        let mut session = Session::new(0, 0);
        session
            .make(|| {
                Ok(Origin::supplied::<interactive::Drift>(
                    interactive::IDENTITY,
                    args,
                    SEED,
                    interactive::producers,
                ))
            })
            .unwrap();
        HostedWorld::new(session, None).unwrap()
    };
    let mut first = supplied();
    attach(&mut first);
    for index in 0..4 {
        draw(&mut first, index);
    }
    let saved = first.save(WallTime(1)).unwrap();
    let Made::Ready {
        world: mut reopened,
        ..
    } = supplied().into_made(Some(&saved), WallTime(1)).unwrap()
    else {
        panic!("a supplied world's own save was set aside");
    };
    assert!(first.session().next_tick().unwrap().0 > 0);
    assert_eq!(
        reopened.save(WallTime(2)).unwrap(),
        first.save(WallTime(2)).unwrap()
    );
}

fn picky(caller: Caller, text: &str) -> Result<Inbound, Refusal> {
    match text {
        "refuse" => Err(Refusal("this world refuses the command".into())),
        _ => post(caller, text),
    }
}

#[test]
fn restore_sets_aside_an_empty_or_refused_saved_post() {
    let silent = || HostedWorld::new(session(), None).unwrap();
    let cases = [
        ("", silent(), "register its handler"),
        (
            "\u{1}origin:tool\u{1}refuse",
            silent().with_posts(picky),
            "refuses the command",
        ),
    ];
    for (text, restored, why) in cases {
        let mut writer = world();
        attach(&mut writer);
        writer
            .admit(HostInput::Post {
                at: HostTime(0),
                text,
            })
            .unwrap();
        let saved = writer.save(WallTime(1)).unwrap();
        let Made::SetAside { why: refused, .. } =
            restored.into_made(Some(&saved), WallTime(2)).unwrap()
        else {
            panic!("{text:?} was restored into a world that refuses it");
        };
        assert!(refused.0.contains(why), "{}", refused.0);
        let Made::Ready {
            mut world,
            occupancy,
        } = world().into_made(Some(&saved), WallTime(2)).unwrap()
        else {
            panic!("{text:?} was set aside by the world that took it");
        };
        assert_eq!(occupancy.entries, 1);
        attach(world.as_mut());
        for index in 0..3 {
            draw(world.as_mut(), index);
        }
    }
}

#[test]
fn posts_are_recorded_as_posted_beside_the_game_message() {
    let mut world = world();
    attach(&mut world);
    let recording = world.session().sim().unwrap().record_inputs();
    let marked = ["\u{1}origin:tool\u{1}same", "\u{1}origin:wake\u{1}same"];
    for text in marked {
        world
            .admit(HostInput::Post {
                at: HostTime(0),
                text,
            })
            .unwrap();
    }
    for index in 0..3 {
        draw(&mut world, index);
    }
    let events = world.session().sim().unwrap().inputs_queued(0).unwrap();
    drop(recording);
    let messages: Vec<_> = events
        .iter()
        .filter_map(|(_, event)| match &event.kind {
            InputKind::Message(message) => Some((
                event.at,
                message.topic.clone(),
                data::decode::<String>(&message.payload).unwrap(),
            )),
            _ => None,
        })
        .collect();
    let at = messages[0].0;
    let expected = [
        (POST_TOPIC, marked[0]),
        ("other", "same"),
        (POST_TOPIC, marked[1]),
        ("other", "same"),
    ];
    assert_eq!(
        messages,
        expected.map(|(topic, text)| (at, topic.to_owned(), text.to_owned()))
    );
    assert_eq!(world.post_origin(), Caller::Wake);
}

mod sized {
    use super::*;

    pub const ALPHA: Publication<Vec<String>> = Publication::named("alpha");
    pub const OMEGA: Publication<Vec<String>> = Publication::named("omega");
    const PAIR: Publication<Pair> = Publication::named("pair");
    const MIXED: Publication<Mixed> = Publication::named("mixed");

    #[derive(Clone, Copy, Data)]
    struct Pair(u32, u32);

    #[derive(Clone, Copy, Data)]
    enum Mixed {
        Dot,
        Line(u32),
    }

    #[derive(Clone, Copy, Data)]
    struct Sizes {
        alpha: u32,
        omega: u32,
    }
    components! { resources: [Sizes] }

    struct Sized;
    impl Game for Sized {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .list(publish::list())
                .list(exact_game_2d::list())
        }
        fn setup(world: &mut World, _: &()) {
            world.insert_resource(Sizes { alpha: 1, omega: 1 });
        }
        fn tick(world: &mut World, input: &Input, _: &()) {
            for message in input.messages() {
                let topic = message.topic.as_str();
                if topic == "alpha" || topic == "omega" {
                    let count = data::decode::<u32>(&message.payload).unwrap();
                    let mut sizes = world.resource_mut::<Sizes>();
                    match topic {
                        "alpha" => sizes.alpha = count,
                        _ => sizes.omega = count,
                    }
                }
            }
        }
        fn view(_: &Read, view: &mut ViewTick) {
            view.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(4.0)));
        }
        fn present(world: &Read, present: &mut Present, _: &Settings) {
            present.global(|out| {
                let sizes = *out.resource::<Sizes>(world);
                let strings = |n: u32| vec!["x".repeat(4000); n as usize];
                out.look(Publish::new(ALPHA, &strings(sizes.alpha)));
                out.look(Publish::new(OMEGA, &strings(sizes.omega)));
                out.look(Publish::new(PAIR, &Pair(1, 2)));
                let mixed = [Mixed::Dot, Mixed::Line(3)][usize::from(sizes.alpha > 1)];
                out.look(Publish::new(MIXED, &mixed));
            });
        }
    }

    fn command(_: Caller, text: &str) -> Result<Inbound, Refusal> {
        let (topic, count) = text.split_once(' ').unwrap();
        Ok(Inbound {
            topic: topic.into(),
            payload: data::encode(&count.parse::<u32>().unwrap()),
        })
    }

    pub fn world() -> HostedWorld {
        let mut session = Session::new(0, 0);
        session
            .make(|| Ok(Origin::of::<Sized>(Identity::default(), vec![], 0, |_| {})))
            .unwrap();
        session.devices(Default::default()).unwrap();
        HostedWorld::new(session, None)
            .unwrap()
            .with_posts(command)
            .with_fields([
                Field::of(ALPHA),
                Field::of(OMEGA),
                Field::of(PAIR),
                Field::of(MIXED),
            ])
    }

    /// Posts `commands` at frame `index`, draws it and the next, and polls the
    /// record, kept in `last` while unchanged: the items of each field present,
    /// and the refusals.
    pub fn poll(
        world: &mut HostedWorld,
        last: &mut String,
        index: u64,
        commands: &[&str],
    ) -> (Vec<(String, usize)>, Vec<String>) {
        for text in commands {
            world
                .admit(HostInput::Post {
                    at: HostTime(index * PERIOD),
                    text,
                })
                .unwrap();
        }
        draw(world, index);
        draw(world, index + 1);
        let mut out = String::new();
        let answer = world.record(&mut out).unwrap();
        if answer.sequence.is_some() {
            *last = out;
        }
        assert!(last.len() < exact_game_host::MAX_RECORD_BYTES);
        let record: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(last).unwrap();
        let items = record
            .iter()
            .map(|(name, value)| (name.clone(), value.as_array().map_or(0, Vec::len)))
            .collect();
        let refused = answer.refused.into_iter().map(|why| why.0).collect();
        (items, refused)
    }
}

fn fields(pairs: &[(&str, usize)]) -> Vec<(String, usize)> {
    pairs.iter().map(|&(name, n)| (name.into(), n)).collect()
}

#[test]
fn publications_without_a_plain_form_are_refused_by_name() {
    let (mut world, mut last) = (sized::world(), String::new());
    attach(&mut world);
    let (items, refused) = sized::poll(&mut world, &mut last, 0, &[]);
    assert_eq!(items, fields(&[("alpha", 1), ("omega", 1)]));
    let mut refused = refused;
    refused.sort();
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(refused[0].starts_with("mixed has no plain form"));
    assert!(refused[1].starts_with("pair has no plain form"));
    // A fieldless variant of an enum that has a field-bearing one is refused too.
    let (_, refused) = sized::poll(&mut world, &mut last, 2, &["alpha 2"]);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].starts_with("mixed has no plain form"));
}

#[test]
fn a_shrink_makes_room_for_a_growth_in_the_same_poll() {
    let (mut world, mut last) = (sized::world(), String::new());
    attach(&mut world);
    sized::poll(&mut world, &mut last, 0, &[]);
    let (items, refused) = sized::poll(&mut world, &mut last, 2, &["omega 15"]);
    assert_eq!(items, fields(&[("alpha", 1), ("omega", 15)]));
    assert!(refused.is_empty(), "{refused:?}");
    let (items, refused) = sized::poll(&mut world, &mut last, 4, &["alpha 15", "omega 1"]);
    assert_eq!(items, fields(&[("alpha", 15), ("omega", 1)]));
    assert!(!refused.iter().any(|why| why.contains("whole record")));
}

#[test]
fn a_value_the_record_bound_refused_is_taken_when_the_record_shrinks() {
    let (mut world, mut last) = (sized::world(), String::new());
    attach(&mut world);
    sized::poll(&mut world, &mut last, 0, &[]);
    sized::poll(&mut world, &mut last, 2, &["omega 15"]);
    let (items, refused) = sized::poll(&mut world, &mut last, 4, &["alpha 15"]);
    assert_eq!(items, fields(&[("alpha", 1), ("omega", 15)]));
    assert!(refused
        .iter()
        .any(|why| why.starts_with("alpha exceeds the whole record bound")));
    // Alpha does not change again; the room omega frees takes its current value.
    let (items, refused) = sized::poll(&mut world, &mut last, 6, &["omega 1"]);
    assert_eq!(items, fields(&[("alpha", 15), ("omega", 1)]));
    assert!(!refused.iter().any(|why| why.contains("whole record")));
    let (items, refused) = sized::poll(&mut world, &mut last, 8, &["omega 15"]);
    assert_eq!(items, fields(&[("alpha", 15), ("omega", 1)]));
    assert!(refused
        .iter()
        .any(|why| why.starts_with("omega exceeds the whole record bound")));
    // Too little room: omega is tried again and waits, refused only once.
    let (items, refused) = sized::poll(&mut world, &mut last, 10, &["alpha 14"]);
    assert_eq!(items, fields(&[("alpha", 14), ("omega", 1)]));
    assert!(!refused.iter().any(|why| why.contains("whole record")));
    let (items, _) = sized::poll(&mut world, &mut last, 12, &["alpha 1"]);
    assert_eq!(items, fields(&[("alpha", 1), ("omega", 15)]));
}
