use rusterm_terminal::{Screen, Size};

#[test]
fn literal_search_wraps_from_the_viewport_and_follows_live_output() {
    let mut screen = Screen::default();
    screen.resize(Size { cols: 16, rows: 2 });
    screen.feed(b"1 [x].\r\n2 [x].\r\n3 [x].\r\n4 [x].");
    assert_eq!(screen.find("[x].", false), (3, 4));
    assert_eq!(screen.find("[x].", false), (4, 4));
    assert_eq!(screen.find("[x].", false), (1, 4));
    assert!(
        screen
            .runs(false)
            .iter()
            .any(|r| r.row == 0 && r.text.starts_with('1'))
    );
    screen.feed(b"\r\n5 [x].");
    assert_eq!(screen.find("[x].", true), (5, 5));
    assert_eq!(screen.find("[x].", true), (4, 5));
    assert_eq!(screen.find("", true), (0, 0));
    assert_eq!(screen.selected().as_deref(), Some("[x]."));
    assert_eq!(screen.find("4.*", false), (0, 0));
    assert!(!screen.has_selection());
}

#[test]
fn wrapped_unicode_belongs_to_one_line_but_hidden_output_and_newlines_do_not() {
    let mut screen = Screen::default();
    screen.resize(Size { cols: 7, rows: 4 });
    screen.feed("12345界e\u{301}я\r\nab\x1b[8mcd\x1b[28mef\r\ngh".as_bytes());
    assert_eq!(screen.find("界e\u{301}я", false), (1, 1));
    assert_eq!(screen.selected().as_deref(), Some("界e\u{301}я"));
    assert_eq!(screen.find("界", false), (1, 1));
    assert_eq!(screen.selected().as_deref(), Some("界"));
    for text in ["яab", "cd", "abef", "efgh"] {
        assert_eq!(screen.find(text, true), (0, 0), "{text}");
    }
}

#[test]
fn repeated_search_tracks_the_selection_and_never_uses_an_old_grid() {
    let mut screen = Screen::default();
    let mut search = rusterm_terminal::Search::default();
    screen.feed(b"a a a");
    for (prev, index) in [(false, 1), (true, 3), (true, 2), (false, 3), (false, 1)] {
        assert_eq!(screen.find_cached("a", prev, &mut search), (index, 3));
    }
    assert_eq!(screen.find_cached("z", false, &mut search), (0, 0));
    screen.feed(b"zz");
    assert_eq!(screen.find_cached("z", false, &mut search), (1, 2));
    screen.resize(Size { cols: 4, rows: 4 });
    assert_eq!(screen.find_cached("z", true, &mut search).1, 2);
    let mut other = Screen::default();
    assert_eq!(other.find_cached("z", false, &mut search), (0, 0));
    screen.feed(&b"z".repeat(17_000));
    assert_eq!(screen.find_cached("z", true, &mut search).1, 17_002);
    assert_eq!(screen.find_cached("z", false, &mut search).1, 17_002);
}

#[test]
fn switching_case_modes_reindexes_without_changing_original_cells() {
    let mut screen = Screen::default();
    let mut search = rusterm_terminal::Search::default();
    screen.feed("ОШИБКА ошибка Error eRRor İ".as_bytes());
    assert_eq!(screen.find_cached("ошибка", false, &mut search), (1, 1));
    search.set_ignore_case(true);
    assert_eq!(screen.find_cached("ошибка", false, &mut search), (1, 2));
    assert_eq!(screen.selected().as_deref(), Some("ОШИБКА"));
    assert_eq!(screen.find_cached("ошибка", true, &mut search), (2, 2));
    assert_eq!(screen.find_cached("error", false, &mut search), (1, 2));
    assert_eq!(screen.find_cached("i\u{307}", false, &mut search), (1, 1));
    assert_eq!(screen.selected().as_deref(), Some("İ"));
    search.set_ignore_case(false);
    assert_eq!(screen.find_cached("i\u{307}", false, &mut search), (0, 0));
}

#[test]
fn retain_only_the_latest_ten_thousand_lines_and_the_viewport() {
    let mut screen = Screen::default();
    screen.resize(Size {
        cols: 120,
        rows: 24,
    });
    screen.feed(b"expired\r\n");
    screen.feed(&b"aaaaaab\r\n".repeat(10_050));
    assert_eq!(screen.find("expired", false), (0, 0));
    assert_eq!(screen.find("aaaab", true), (10_023, 10_023));
    assert_eq!(screen.find("aaaab", false), (1, 10_023));
    assert_eq!(screen.selected().as_deref(), Some("aaaab"));
}
