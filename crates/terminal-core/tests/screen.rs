use rusterm_terminal::{Key, Screen, Size};

#[test]
fn vt_sequences_across_chunks_and_cursor_reports() {
    let mut screen = Screen::default();
    for b in "\x1b[38;2;1;2;3m界á".as_bytes() {
        screen.feed(&[*b]);
    }
    let runs = screen.runs(true);
    assert_eq!((runs[0].width, runs[0].style.fg), (2, 0x010203));
    assert_eq!(runs[1].text, "á");
    assert_eq!(screen.feed(b"\x1b[6n"), b"\x1b[1;4R");
}

#[test]
fn paste_plain_is_a_single_override_and_preserves_indentation() {
    let mut screen = Screen::default();
    assert!(!screen.bracketed_paste());
    screen.feed(b"\x1b[?2004h");
    let text = "echo 'a\r\n\tb~'\0\x1b";
    assert_eq!(screen.paste_plain(text), b"echo 'a\r\tb~'");
    assert_eq!(screen.paste(text), b"\x1b[200~echo 'a\n\tb~'\x1b[201~");
    screen.feed(b"\x1b[?2004l");
    assert_eq!(screen.paste(text), b"echo 'a\r\tb~'");
}

#[test]
fn full_screen_modes_and_keys() {
    let mut screen = Screen::default();
    screen.feed(b"original\x1b[?1049h\x1b[?1h\x1b[?2004h");
    assert_eq!(screen.paste("hi\x1b"), b"\x1b[200~hi\x1b[201~");
    assert_eq!(
        screen
            .key(Key {
                name: "up",
                ..Default::default()
            })
            .unwrap(),
        b"\x1bOA"
    );
    assert_eq!(
        screen
            .key(Key {
                name: "c",
                ctrl: true,
                ..Default::default()
            })
            .unwrap(),
        [3]
    );
    screen.feed(b"\x1b[?1049l");
    screen.resize(Size { cols: 80, rows: 24 });
    screen.select(0, 0, false, true, false);
    screen.select(7, 0, true, false, false);
    assert_eq!(screen.selected().as_deref(), Some("original"));
}

#[test]
fn mouse_reporting_obeys_application_mode() {
    use rusterm_terminal::Mouse;
    let mut screen = Screen::default();
    assert!(!screen.reports_mouse());
    screen.feed(b"\x1b[?1002h\x1b[?1006h");
    assert_eq!(
        screen.mouse(Mouse::Press, 0, 1, false, false).unwrap(),
        b"\x1b[<0;1;2M"
    );
    assert_eq!(
        screen.mouse(Mouse::Release, 0, 1, false, false).unwrap(),
        b"\x1b[<0;1;2m"
    );
    assert_eq!(
        screen.mouse(Mouse::Drag, 3, 7, true, false).unwrap(),
        b"\x1b[<48;4;8M"
    );
    assert_eq!(
        screen.mouse(Mouse::Wheel(-1), 3, 7, false, false).unwrap(),
        b"\x1b[<65;4;8M"
    );
    screen.feed(b"\x1b[?1002l");
    assert!(!screen.reports_mouse());
}

#[test]
fn utf8_mouse_encodes_both_axes_and_switches_back_to_legacy_or_sgr() {
    use rusterm_terminal::Mouse::*;
    let mut screen = Screen::default();
    screen.resize(Size {
        cols: 240,
        rows: 240,
    });
    screen.feed(b"\x1b[?1002h");
    assert_eq!(
        screen.mouse(Press, 222, 0, false, false).unwrap(),
        b"\x1b[M \xff!"
    );
    assert_eq!(screen.mouse(Press, 223, 0, false, false), None);
    screen.feed(b"\x1b[?1005h");
    assert_eq!(
        screen.mouse(Press, 94, 95, false, false).unwrap(),
        b"\x1b[M \x7f\xc2\x80"
    );
    assert_eq!(
        screen.mouse(Drag, 223, 222, true, true).unwrap(),
        b"\x1b[MX\xc4\x80\xc3\xbf"
    );
    assert_eq!(
        screen.mouse(Release, 223, 0, false, false).unwrap(),
        b"\x1b[M#\xc4\x80!"
    );
    assert_eq!(
        screen.mouse(Wheel(-2), 0, 223, false, false).unwrap(),
        b"\x1b[Ma!\xc4\x80".repeat(2)
    );
    screen.feed(b"\x1b[?1005l");
    assert_eq!(screen.mouse(Press, 223, 0, false, false), None);
    screen.feed(b"\x1b[?1005h\x1b[?1006h");
    assert_eq!(
        screen.mouse(Press, 223, 0, false, false).unwrap(),
        b"\x1b[<0;224;1M"
    );
}

#[test]
fn utf8_mouse_respects_the_two_byte_position_limit() {
    use rusterm_terminal::Mouse::*;
    let mut screen = Screen::default();
    screen.resize(Size {
        cols: 2016,
        rows: 2,
    });
    screen.feed(b"\x1b[?1000h\x1b[?1005h");
    assert_eq!(
        screen.mouse(Press, 2014, 0, false, false).unwrap(),
        b"\x1b[M \xdf\xbf!"
    );
    assert_eq!(screen.mouse(Press, 2015, 0, false, false), None);
    assert_eq!(screen.mouse(Drag, 0, 0, false, false), None);
    assert_eq!(screen.mouse(Wheel(0), 0, 0, false, false), None);
}

#[test]
fn reconnect_preserves_history_but_resets_modes_and_partial_sequences() {
    let mut screen = Screen::default();
    screen.resize(Size { cols: 80, rows: 24 });
    screen.feed(b"previous\x1b[?1049h\x1b[?2004h\x1b[?1002h\x1b[31");
    screen.new_shell();
    assert!(!screen.reports_mouse());
    assert_eq!(screen.paste("new"), b"new");
    assert_eq!(screen.feed(b"\x1b[6n"), b"\x1b[1;1R");
    screen.feed(b"new");
    screen.scroll(10);
    screen.select(0, 0, false, true, false);
    screen.select(7, 0, true, false, false);
    assert_eq!(screen.selected().as_deref(), Some("previous"));
    screen.select(0, 1, false, true, false);
    screen.select(30, 1, true, false, false);
    assert!(screen.selected().unwrap().contains("Новый сеанс"));
}

#[test]
fn custom_defaults_survive_reconnect_and_keep_explicit_terminal_colors() {
    let mut screen = Screen::default();
    let palette = rusterm_terminal::TerminalColors {
        foreground: 0xabcdef,
        background: 0x123456,
        cursor: 0xcc8855,
        selection: 0x345678,
    };
    screen.feed(b"a\x1b[38;2;1;2;3mb\x1b[0m");
    screen.set_colors(palette);
    let runs = screen.runs(true);
    assert_eq!(runs[0].style.fg, palette.foreground);
    assert_eq!(runs[0].style.bg, palette.background);
    assert_eq!(runs[1].style.fg, 0x010203);
    assert_eq!(runs[2].style.bg, palette.cursor);
    let reply = screen.feed(b"\x1b]11;?\x07");
    assert!(String::from_utf8_lossy(&reply).contains("1212/3434/5656"));
    screen.new_shell();
    assert_eq!(screen.colors(), palette);
}
