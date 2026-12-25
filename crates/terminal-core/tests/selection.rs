use rusterm_terminal::{Screen, SelectionUnit, Size};

#[test]
fn words_follow_wrapped_lines_in_scrollback_and_extend_on_drag() {
    let mut screen = Screen::default();
    screen.resize(Size { cols: 8, rows: 2 });
    screen.feed("ab первый тест\r\nnext\r\nlast".as_bytes());
    screen.scroll(2);
    screen.select(4, 0, false, true, false);
    assert!(!screen.has_selection());
    screen.expand_selection(SelectionUnit::Word);
    assert!(screen.has_selection());
    assert_eq!(screen.selected().as_deref(), Some("первый"));
    screen.select(3, 1, true, false, false);
    assert_eq!(screen.selected().as_deref(), Some("первый тест"));
    screen.expand_selection(SelectionUnit::Line);
    assert_eq!(screen.selected().as_deref(), Some("ab первый тест\n"));
    screen.select_all();
    assert_eq!(
        screen.selected().as_deref(),
        Some("ab первый тест\nnext\nlast")
    );
    screen.bottom();
    assert!(!screen.has_selection());
}

#[test]
fn word_selection_preserves_wide_and_combining_characters() {
    let mut screen = Screen::default();
    screen.feed("界面 a\u{301}bc".as_bytes());
    for (column, expected) in [(1, "界面"), (6, "a\u{301}bc")] {
        screen.select(column, 0, true, true, false);
        screen.expand_selection(SelectionUnit::Word);
        assert_eq!(screen.selected().as_deref(), Some(expected));
    }
}
