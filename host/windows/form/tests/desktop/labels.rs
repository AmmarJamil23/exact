use super::*;

#[test]
fn seeded_color_label_keeps_the_card_and_clips_to_one_line() -> Result<()> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let surface = factory
            .GetGdiInterop()?
            .CreateBitmapRenderTarget(None, 200, 120)?;
        let dc = surface.GetMemoryDC();
        let target = Line::software_target()?;
        let view = Viewport {
            pixels: (200, 120),
            dpi: 144,
            contrast: None,
        };
        let mut item = Label {
            area: Rect {
                x: 8,
                y: 8,
                w: 108,
                h: 48,
            },
            text: "🟩".into(),
            size: 28.,
            color: 0x122c37ff,
        };
        let area = view.physical(item.area);
        let paper = COLORREF(0xe3edde);
        let brush = CreateSolidBrush(paper);
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 120,
        };
        assert_ne!(FillRect(dc, &bounds, brush), 0);
        DeleteObject(brush.into()).ok()?;
        label(dc, &item, view, &factory, &target)?;
        let mut green = 0;
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let [r, g, b, _] = GetPixel(dc, x, y).0.to_le_bytes();
                if g.saturating_sub(r) > 40 && g.saturating_sub(b) > 40 {
                    green += 1;
                }
            }
        }
        assert_eq!(GetPixel(dc, area.right - 1, area.top), paper);
        assert!(
            green > 100,
            "expected a green square, found {green} green pixels"
        );

        let compare = |item: &Label| -> Result<Vec<COLORREF>> {
            let brush = CreateSolidBrush(paper);
            assert_ne!(FillRect(dc, &bounds, brush), 0);
            DeleteObject(brush.into()).ok()?;
            label(dc, item, view, &factory, &target)?;
            Ok((area.top..area.bottom)
                .flat_map(|y| (area.left..area.right).map(move |x| GetPixel(dc, x, y)))
                .collect())
        };
        item.text = "A B".into();
        let plain = compare(&item)?;
        assert!(plain.iter().any(|p| *p != paper));
        item.text = "A\nB".into();
        assert!(compare(&item)? == plain);
        item.text = "M".repeat(64);
        label(dc, &item, view, &factory, &target)?;
        for x in 0..bounds.right {
            assert_eq!(GetPixel(dc, x, area.bottom), paper);
        }
        for y in 0..bounds.bottom {
            assert_eq!(GetPixel(dc, area.right, y), paper);
        }
        item.area.x = -15;
        item.area.w = 512;
        let _ = compare(&item)?;
        let size = target.GetPixelSize();
        assert_eq!(size.width, 200);
        Ok(())
    }
}

#[test]
fn seeded_contrast_replaces_the_page_and_visible_label_colors() -> Result<()> {
    unsafe {
        let colors = Contrast {
            paper: COLORREF(0x231a0e),
            text: COLORREF(0x51f3ff),
        };
        let view = Viewport {
            pixels: (540, 620),
            dpi: 96,
            contrast: Some(colors),
        };
        let form = exact_windows_form::Form::open(view.size()).unwrap();
        let mut page = form.stage().unwrap();
        page.labels.truncate(1);
        let first = &mut page.labels[0];
        first.area = Rect {
            x: 5,
            y: 5,
            w: 80,
            h: 36,
        };
        first.text = "██".into();
        first.size = 24.;
        first.color = 0x100200ff;

        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let surface = factory
            .GetGdiInterop()?
            .CreateBitmapRenderTarget(None, 1, 1)?;
        let target = Line::software_target()?;
        for visible in [true, false] {
            if !visible {
                page.labels[0].color = 0;
            }
            let dc = compose(&page, view, &surface, &factory, &target)?;
            assert_eq!(GetPixel(dc, 0, 0), colors.paper);
            assert_eq!(
                GetPixel(dc, 12, 23),
                if visible { colors.text } else { colors.paper }
            );
        }
        Ok(())
    }
}
