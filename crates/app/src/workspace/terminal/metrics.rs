use super::*;
use rusterm_session::appearance::{Cursor, Typography};
use rusterm_terminal::CursorShape;

#[derive(Default)]
pub(super) struct Metrics {
    settings: Typography,
    pub family: SharedString,
    pub scale: f32,
    pub cell: f32,
    pub line: f32,
    pub size: f32,
}

impl Metrics {
    fn measure(settings: &Typography, w: &Window) -> Self {
        let scale = w.scale_factor();
        let size = f32::from(settings.size);
        let family = SharedString::from(settings.family.clone());
        let system = w.text_system();
        let id = system.resolve_font(&font(family.clone()));
        let width = system
            .advance(id, px(size), 'M')
            .map_or(size * 0.55, |s| s.width.into());
        let height =
            f32::from(system.ascent(id, px(size))) + f32::from(system.descent(id, px(size))).abs();
        // Keep cell edges on physical pixels, including at fractional Windows scales.
        let cell = (width * scale).round().max(1.) / scale;
        let line = ((height.max(size) + f32::from(settings.gap)) * scale).ceil() / scale;
        Self {
            settings: settings.clone(),
            family,
            scale,
            cell,
            line,
            size,
        }
    }

    fn physical(&self) -> (u16, u16) {
        (
            (self.cell * self.scale).round() as u16,
            (self.line * self.scale).round() as u16,
        )
    }
}

impl FrameCache {
    pub(super) fn configure(
        &mut self,
        screen: &Worker,
        settings: &Typography,
        bounds: Size<Pixels>,
        w: &Window,
    ) -> GridSize {
        if self.metrics.scale != w.scale_factor() || self.metrics.settings != *settings {
            self.metrics = Metrics::measure(settings, w);
            self.rows.clear();
            let shape = match settings.cursor {
                Cursor::Block => CursorShape::Block,
                Cursor::Beam => CursorShape::Beam,
                Cursor::Underline => CursorShape::Underline,
            };
            screen.with(|screen| screen.set_display(self.metrics.physical(), shape));
        }
        GridSize {
            cols: ((f32::from(bounds.width) / self.metrics.cell) as u16).clamp(2, 1000),
            rows: ((f32::from(bounds.height) / self.metrics.line) as u16).clamp(1, 500),
        }
    }
}
