use rusterm_terminal::{CursorShape, Screen, Size};

fn mark(screen: &Screen) -> Option<CursorShape> {
    screen.runs(true).iter().find_map(|r| r.style.cursor)
}

#[test]
fn application_cursor_overrides_the_preference_until_reset() {
    let mut screen = Screen::default();
    screen.set_display((16, 36), CursorShape::Beam);
    assert_eq!(mark(&screen), Some(CursorShape::Beam));
    screen.feed(b"\x1b[4 q");
    assert_eq!(mark(&screen), Some(CursorShape::Underline));
    screen.feed(b"\x1b[?25l");
    assert_eq!(mark(&screen), None);
    screen.feed(b"\x1b[?25h\x1b[2 q");
    assert_eq!(screen.runs(true)[0].style.bg, screen.colors().cursor);
    screen.new_shell();
    assert_eq!(mark(&screen), Some(CursorShape::Beam));
    assert_eq!(screen.feed(b"\x1b[14t"), b"\x1b[4;1080;1600t");
}

#[test]
fn measured_cells_apply_to_size_reports_and_redraw_the_cursor() {
    let mut screen = Screen::default();
    screen.resize(Size {
        cols: 120,
        rows: 24,
    });
    screen.update_rows(true, false, |_, _| {});
    screen.set_display((11, 25), CursorShape::Underline);
    let mut cursors = 0;
    screen.update_rows(true, false, |_, row| {
        cursors += row
            .iter()
            .filter(|r| r.style.cursor == Some(CursorShape::Underline))
            .count();
    });
    assert_eq!(cursors, 1);
    assert_eq!(screen.feed(b"\x1b[14t"), b"\x1b[4;600;1320t");
    screen.set_display((u16::MAX, u16::MAX), CursorShape::Beam);
    assert_eq!(screen.feed(b"\x1b[14t"), b"\x1b[4;65520;65520t");
}
