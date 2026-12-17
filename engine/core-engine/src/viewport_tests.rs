use super::measure_points;
use exact_core::layout_seam::{OwnedTextRun, TextRequest, TextRunSpan};
use exact_core::style_ir::{TextFace, TypographyRows};
use exact_scene::text::{Measurement, StyledPlatform};
use exact_scene::Metrics;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Recorded {
    runs: Vec<(String, f32, u16, f32)>,
}

struct SpyPlatform(Rc<RefCell<Recorded>>);

impl StyledPlatform for SpyPlatform {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let mut rec = self.0.borrow_mut();
        rec.runs.clear();
        let mut width = 0.0f32;
        let mut max_size = 0.0f32;
        for run in request.runs {
            rec.runs.push((
                run.text.to_string(),
                run.style.font_size,
                run.style.font_weight,
                run.style.letter_spacing,
            ));
            width += run.text.len() as f32 * run.style.font_size * 0.5;
            max_size = max_size.max(run.style.font_size);
        }
        Metrics {
            width,
            height: max_size * 1.2,
            baseline: max_size,
        }
    }
}

#[test]
fn measure_points_forwards_multi_run_styled_spans_to_styled_platform() {
    let log = Rc::new(RefCell::new(Recorded::default()));
    let f = measure_points(Box::new(SpyPlatform(Rc::clone(&log))));

    // Single-run request uses zero-alloc single run path.
    let single = TextRequest {
        text: "Hello",
        runs: &[],
        size: 16.0,
        weight: 400,
        direction: exact_core_plan::Direction::Ltr,
        alignment: 0,
        field: false,
        single_line_field: false,
        markdown: false,
        white_space: 0,
        text_overflow: 0,
        face: TextFace::default(),
        typography: TypographyRows::default(),
        leading: None,
        width: f32::INFINITY,
        min_content: false,
    };
    let [w_single, _, _] = f(&single);
    assert_eq!(w_single, 40.0);
    assert_eq!(log.borrow().runs, vec![("Hello".into(), 16.0, 400, 0.0)]);

    // Multi-run request projects each distinct styled run to StyledPlatform.
    let owned = [
        OwnedTextRun {
            text: "Bold ".into(),
            size: 24.0,
            weight: 700,
            face: TextFace::default(),
            leading: None,
            letter_spacing: 1.5,
            ..Default::default()
        },
        OwnedTextRun {
            text: "plain".into(),
            size: 12.0,
            weight: 400,
            face: TextFace::default(),
            leading: Some(18.0),
            letter_spacing: 0.0,
            ..Default::default()
        },
    ];
    let spans: Vec<TextRunSpan<'_>> = owned
        .iter()
        .map(|r| TextRunSpan {
            text: r.text.as_str(),
            size: r.size,
            weight: r.weight,
            face: r.face,
            leading: r.leading,
            letter_spacing: r.letter_spacing,
            color_rgba: r.color_rgba,
            decorations: r.decorations,
        })
        .collect();
    let multi = TextRequest {
        runs: &spans,
        ..single
    };
    let [w_multi, h_multi, _] = f(&multi);
    assert_eq!(w_multi, 5.0 * 12.0 + 5.0 * 6.0);
    assert!((h_multi - 24.0 * 1.2).abs() < 1e-4);
    assert_eq!(
        log.borrow().runs,
        vec![
            ("Bold ".into(), 24.0, 700, 1.5),
            ("plain".into(), 12.0, 400, 0.0),
        ]
    );
}
