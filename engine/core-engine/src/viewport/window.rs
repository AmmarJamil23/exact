use super::*;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> InsetViewport
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn resize_with_window_insets(
        &mut self,
        viewport: Viewport,
        insets: SafeAreaInsets,
        window: exact_engine_api::WindowInsets,
    ) -> Verdict {
        let mut next = self.viewport_sample();
        next.width = viewport.width;
        next.height = viewport.height;
        next.font = viewport.font;
        next.safe_area = insets;
        let gap = self.window.layout_env().keyboard_gap;
        self.resize_placed_at::<true>(next, gap, Some(window))
    }

    fn resize_with_insets(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict {
        if self.window.env.is_some() {
            let mut next = self.viewport_sample();
            next.width = viewport.width;
            next.height = viewport.height;
            next.font = viewport.font;
            next.safe_area = insets;
            return self.resize_with_sample(next);
        }
        self.log.resize_refused = None;
        let mut values = [0; 4];
        for (out, points) in
            values
                .iter_mut()
                .zip([insets.top, insets.right, insets.bottom, insets.left])
        {
            #[cfg(not(exact_core_no_std))]
            let units = (f64::from(points) * 64.).round();
            #[cfg(exact_core_no_std)]
            let units = libm::round(f64::from(points) * 64.);
            if points < 0. || !(0. ..=f64::from(i32::MAX)).contains(&units) {
                return Verdict::AppRefused;
            }
            *out = units as i32;
        }
        self.resize_viewport::<true>(viewport, Some(values))
    }
}
