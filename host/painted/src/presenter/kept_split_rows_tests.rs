//! A feed card walked for its carousel's group keeps the rest of it in rows
//! (`Painter::splits_rows`), and a page the stage keeps a drawing of takes
//! those rows by reference instead of walking them a second time.
use super::*;
use crate::image::Bitmap;
use crate::paint::Shape;
use crate::text::{Paragraph, RunPaint};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use tiny_skia::Transform;

/// Keeps rows, carousels' too, draws nothing, and counts the rows it draws.
struct Sideways {
    drawn: Rc<RefCell<usize>>,
    row: u32,
}
impl Backend for Sideways {
    crate::paints_nothing!();
    fn name(&self) -> &'static str {
        "keeps-sideways-rows"
    }
    fn begin(&mut self, _: f32, _: f32, _: f32) {}
    fn fill(&mut self, _: &Shape, _: [u8; 4], _: Transform) {}
    fn fill_gradient(&mut self, _: &Shape, _: &crate::paint::GradientPaint, _: Transform) {}
    fn fill_border(&mut self, _: &crate::paint::border::BorderFill, _: Transform) {}
    fn image(
        &mut self,
        _: &Arc<Bitmap>,
        _: Rect4,
        _: &[Shape],
        _: Transform,
        _: Option<[u8; 4]>,
        _: exact_kernel::ImageRendering,
    ) {
    }
    fn text(
        &mut self,
        _: &mut TextEngine,
        _: &Paragraph,
        _: &[RunPaint],
        _: (f32, f32),
        _: Transform,
    ) {
    }
    fn push_clip(&mut self, _: &Shape, _: Transform) {}
    fn pop_clip(&mut self) {}
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn pointer(&mut self, _: f32, _: f32) {}
    fn finish(&mut self) -> Result<Pixmap, String> {
        Pixmap::new(400, 500).ok_or_else(|| "no pixmap".into())
    }
    fn rows(&self) -> bool {
        true
    }
    fn sideways_rows(&self) -> bool {
        true
    }
    fn rows_through(&self) -> bool {
        true
    }
    fn row_begin(&mut self, id: u32, _: (f32, f32), _: Option<u32>) {
        self.row = id;
    }
    fn row_end(&mut self, _: Rect4) -> u32 {
        self.row
    }
    fn row_draw(&mut self, _: u32, _: (f32, f32), _: Rect4) {
        *self.drawn.borrow_mut() += 1;
    }
    fn row_draw_through(&mut self, _: u32, _: Transform, _: Rect4) {
        *self.drawn.borrow_mut() += 1;
    }
}

/// Two tabs, home's page a feed of cards that each hold a carousel.
fn feed() -> String {
    let cards: String = (0..3)
        .map(|i| {
            format!(
                r##"                column testId="card-{i}" background-color="#eeeeee"
                  column testId="header-{i}"
                    text "Header {i}"
                    text "Second line"
                  scroll testId="strip-{i}" overflow-x="scroll" overflow-y="hidden"
                    row gap=8
                      for t in [0, 1, 2, 3, 4, 5] key=t
                        box width=130 height=80 flex-shrink=0 background-color="#445566"
"##
            )
        })
        .collect();
    format!(
        r##"routes nav
  tab home "/"
  tab people "/people"
component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${{top(nav).id}}` viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${{e.id}}` testId=`route-${{e.name}}` position="absolute" inset=0 background-color="#ffffff"
          button press=pick("people") testId=`people-${{e.name}}` height=40
            text "People"
          scroll testId=`feed-${{e.name}}` width=360 height=400
            column
{cards}"##
    )
}

/// While the feed scrolls, the page's kept drawing takes every row the
/// frame drew by reference: the cards' headers, split out of the cards the
/// walk enters for their carousels, are never walked a second time.
#[test]
fn a_kept_page_takes_a_carousel_cards_rows_by_reference() {
    let mut p = stage::tests::phone_source(&feed());
    let drawn = Rc::new(RefCell::new(0));
    p.brush.replace_backend(Box::new(Sideways {
        drawn: drawn.clone(),
        row: 0,
    }));
    stage::tests::after(&mut p, 16.0);
    let list = stage::tests::id(&p, "feed-home");
    for step in 1..=5 {
        *drawn.borrow_mut() = 0;
        let (referred, _) = p.brush.rows_referred();
        p.scroll_to(list, (0.0, step as f32 * 20.0));
        stage::tests::after(&mut p, 16.0);
        let rows = *drawn.borrow();
        // Each card's header, and each tile of each carousel.
        assert!(rows >= 3 * 7, "the cards' headers are rows: {rows}");
        assert_eq!(
            p.brush.rows_referred().0 - referred,
            rows,
            "every row the frame drew, by reference"
        );
    }
}
