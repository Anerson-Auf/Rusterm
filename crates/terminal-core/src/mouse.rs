use crate::{Screen, TermMode};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mouse {
    Press,
    Drag,
    Release,
    Wheel(i32),
}

impl Screen {
    pub fn reports_mouse(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    pub fn mouse(
        &self,
        action: Mouse,
        col: usize,
        row: usize,
        ctrl: bool,
        alt: bool,
    ) -> Option<Vec<u8>> {
        let mode = self.term.mode();
        if !self.reports_mouse() {
            return None;
        }
        let size = self.size();
        let x = 1 + col.min(usize::from(size.cols.saturating_sub(1)));
        let y = 1 + row.min(usize::from(size.rows.saturating_sub(1)));
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        let (button, repeat) = match action {
            Mouse::Press => (0, 1),
            Mouse::Release => (if sgr { 0 } else { 3 }, 1),
            Mouse::Drag if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => {
                (32, 1)
            }
            Mouse::Drag => return None,
            Mouse::Wheel(lines) => (
                if lines > 0 { 64 } else { 65 },
                lines.unsigned_abs().min(20) as usize,
            ),
        };
        let code = button + u8::from(ctrl) * 16 + u8::from(alt) * 8;
        if repeat == 0 {
            return None;
        }
        let bytes = if sgr {
            let end = if action == Mouse::Release { 'm' } else { 'M' };
            format!("\x1b[<{code};{x};{y}{end}").into_bytes()
        } else if mode.contains(TermMode::UTF8_MOUSE) {
            // DECSET 1005 encodes each position plus 32 in at most two UTF-8 bytes.
            if x > 2015 || y > 2015 {
                return None;
            }
            let mut report = String::with_capacity(8);
            report.push_str("\x1b[M");
            report.push(char::from(code + 32));
            report.push(char::from_u32((x + 32) as u32)?);
            report.push(char::from_u32((y + 32) as u32)?);
            report.into_bytes()
        } else if x <= 223 && y <= 223 {
            vec![27, b'[', b'M', code + 32, x as u8 + 32, y as u8 + 32]
        } else {
            return None;
        };
        Some(if repeat == 1 {
            bytes
        } else {
            bytes.repeat(repeat)
        })
    }
}
