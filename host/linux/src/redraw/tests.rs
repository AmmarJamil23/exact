use super::*;
use crate::Rect;

fn block(y: i32, color: u32) -> Quad {
    let rect = Rect {
        x: 2,
        y,
        w: 12,
        h: 4,
    };
    Quad {
        rect,
        clip: rect,
        radius: 1,
        glyph: None,
        rgba: color,
    }
}

fn image(commands: &[Quad]) -> Frame {
    let mut frame = Frame::new(24, 32, GROUND);
    for q in commands {
        q.rasterize(&mut frame);
    }
    frame
}

fn update(
    rows: &mut Rows,
    slots: &mut [Vec<u32>; 2],
    slot: usize,
    commands: &[Quad],
) -> std::ops::Range<u32> {
    let mut strip = Frame {
        width: 24,
        height: 32,
        pixels: Vec::new(),
    };
    rows.next.clear();
    rows.next.extend_from_slice(commands);
    let y = rows.paint(slot, &mut strip);
    assert_eq!(strip.pixels.len(), 24 * strip.height as usize);
    let offset = y as usize * 24;
    slots[slot][offset..offset + strip.pixels.len()].copy_from_slice(&strip.pixels);
    assert_eq!(slots[slot], image(commands).pixels);
    y..y + strip.height
}

#[test]
fn seeded_released_slot_catches_up_after_skipping_multiple_commits() {
    let mut rows = Rows::default();
    let mut slots = [vec![0; 768], vec![0; 768]];
    let mut commands = [
        block(2, 0x112233ff),
        block(12, 0x445566ff),
        block(25, 0x778899ff),
    ];
    assert_eq!(update(&mut rows, &mut slots, 0, &commands), 0..32);
    assert_eq!(update(&mut rows, &mut slots, 1, &commands), 0..32);
    commands[0].rgba = 0x994422ff;
    assert_eq!(update(&mut rows, &mut slots, 1, &commands), 2..6);
    commands[1].rect.y = 18;
    commands[1].clip = commands[1].rect;
    assert_eq!(update(&mut rows, &mut slots, 1, &commands), 12..22);
    let only_latest = image(&commands);
    let mut wrong = slots[0].clone();
    wrong[12 * 24..22 * 24].copy_from_slice(&only_latest.pixels[12 * 24..22 * 24]);
    assert_ne!(wrong, only_latest.pixels);
    assert_eq!(update(&mut rows, &mut slots, 0, &commands), 2..22);
    assert!(update(&mut rows, &mut slots, 0, &commands).is_empty());
}

#[test]
fn seeded_insert_remove_overlap_and_cpu_fallback_match_full_paint() {
    let mut slots = [vec![0; 768], vec![0; 768]];
    let mut rows = Rows::default();
    let bounds = image(&[]).bounds();
    let background = Quad {
        rect: bounds,
        clip: bounds,
        radius: 0,
        ..block(0, 0x123456ff)
    };
    let overlay = block(10, 0x996633ff);
    let inserted = block(8, 0x445566ff);
    let base = [background, overlay];
    let extra = [background, inserted, overlay];
    update(&mut rows, &mut slots, 0, &base);
    assert_eq!(update(&mut rows, &mut slots, 0, &extra), 8..12);
    assert_ne!(image(&[background, inserted]).pixels, slots[0]);
    assert_eq!(update(&mut rows, &mut slots, 0, &base), 8..12);
    let mut cpu = image(&[inserted]);
    let original = cpu.clone();
    assert_eq!(rows.paint(0, &mut cpu), 0);
    assert_eq!(cpu.pixels, original.pixels);
    slots[0] = cpu.pixels;
    assert_eq!(update(&mut rows, &mut slots, 0, &base), 0..32);
}

#[test]
fn seeded_presented_frame_and_scaled_slots_match_the_scene() {
    let plan=contract::compile(r##"component App:
  state count = 0
  action add:
    count = count + 1
  view:
    column(width="100%", height="100%", align-items="center", justify-content="center", background-color="#dddddd"):
      button(press=add, width=100, height=32, appearance="none", background-color=(count == 0 ? "#886622" : "#1144bb"), testId="add"):
        text(`Value ${count}`, color="#ffffff")
"##).unwrap();
    let mut host: crate::Host = crate::Host::boot(plan, "/", (), (), (120, 80)).unwrap();
    for (width, height, scale) in [(120, 80, 1), (164, 104, 2), (164, 104, 1)] {
        host.resize((width, height)).unwrap();
        let mut rows = Rows::default();
        let mut slots = [
            vec![0; (width * height * scale * scale) as usize],
            vec![0; (width * height * scale * scale) as usize],
        ];
        for (i, slot) in [0, 0, 1, 1, 0, 1].into_iter().enumerate() {
            if i != 0 {
                let (x, y) = (width as f32 / 2., height as f32 / 2.);
                host.pointer_down(x, y).unwrap();
                host.pointer_up(x, y).unwrap();
                assert!(host.stale());
            }
            let full = host.stage();
            let mut painted =
                host.stage_layers::<true>(vec![], &mut rows.next, |_| Default::default());
            assert_eq!(painted.controls, full.controls);
            let top = rows.paint(slot, &mut painted.frame);
            assert_eq!(painted.frame.height == height, i == 0 || i == 2);
            let strip = painted.frame.scaled(scale);
            let start = (top * scale * strip.width) as usize;
            slots[slot][start..start + strip.pixels.len()].copy_from_slice(&strip.pixels);
            assert_eq!(slots[slot], full.frame.scaled(scale).pixels);
            if top != 0 {
                let mut wrong = slots[slot].clone();
                wrong[..strip.pixels.len()].copy_from_slice(&strip.pixels);
                assert_ne!(wrong, slots[slot]);
            }
            host.present_rows(painted, top).unwrap();
            assert_eq!(host.presented().unwrap().frame.pixels, full.frame.pixels);
        }
    }
}
