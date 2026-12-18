use rusterm_terminal::{Run, Screen, Size, TerminalColors};

#[derive(Default)]
struct View(Vec<Vec<Run>>);

impl View {
    fn update(&mut self, screen: &mut Screen, focused: bool) -> Vec<usize> {
        self.0.resize_with(screen.size().rows as usize, Vec::new);
        let mut changed = Vec::new();
        screen.update_rows(focused, false, |i, runs| {
            assert!(runs.iter().all(|run| run.row == i));
            self.0[i] = runs;
            changed.push(i);
        });
        let full = screen.runs(focused);
        assert!(
            self.0.iter().flatten().eq(&full),
            "incremental frame differs from full redraw, updated rows {changed:?}"
        );
        changed
    }
}

#[test]
fn unchanged_frames_skip_rows_and_typing_replaces_only_the_cursor_row() {
    let mut screen = Screen::default();
    let mut view = View::default();
    screen.feed(b"abc");
    assert_eq!(view.update(&mut screen, true).len(), 30);
    assert!(view.update(&mut screen, true).is_empty());
    screen.feed(b"d");
    assert_eq!(view.update(&mut screen, true), [0]);
    assert_eq!(view.update(&mut screen, false), [0]);
    screen.feed(b"\x1b[10;2H\x1b[1;31mred");
    assert_eq!(view.update(&mut screen, false), [0, 9]);
    screen.feed(b"\x1b[?25l\x1b[2K");
    view.update(&mut screen, false);
    assert!(view.0[9].is_empty());
    let mut refreshed = 0;
    screen.update_rows(false, true, |_, _| refreshed += 1);
    assert_eq!(refreshed, 30);
}

#[test]
fn incremental_frames_follow_modes_history_selection_and_reconnect() {
    let mut screen = Screen::default();
    let mut view = View::default();
    screen.resize(Size { cols: 24, rows: 5 });
    for input in [
        "abc\r\ndef\r\nghi\r\nlast",
        "\x1b[2;1H\x1b[4m界а́\x1b[0m",
        "\x1b[?1049h\x1b[Hnew screen",
        "\x1b[?25l\x1b[2;2Hhidden",
        "\x1b[?1049l\x1b[?25h",
        "\r\n5\r\n6\r\n7\r\n8",
    ] {
        screen.feed(input.as_bytes());
        view.update(&mut screen, true);
    }
    screen.scroll(2);
    view.update(&mut screen, true);
    screen.select(0, 0, false, true);
    screen.select(1, 2, true, false);
    view.update(&mut screen, true);
    screen.feed(b"\x1b[1;1Hchanged while scrolled");
    view.update(&mut screen, true);
    screen.bottom();
    view.update(&mut screen, true);
    screen.set_colors(TerminalColors {
        foreground: 0x123456,
        ..Default::default()
    });
    assert_eq!(view.update(&mut screen, true).len(), 5);
    screen.resize(Size { cols: 32, rows: 7 });
    assert_eq!(view.update(&mut screen, true).len(), 7);
    screen.new_shell();
    assert_eq!(view.update(&mut screen, true).len(), 7);
    for input in [
        b"\x1b[2J".as_slice(),
        b"\x1b[4m",
        b"\x1b[H",
        b" ",
        b"\r\n",
        b"\x1b[0m",
        b"\x1b[?25l",
    ] {
        screen.feed(input);
        view.update(&mut screen, false);
    }
}
