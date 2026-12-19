use super::*;
mod channel;
#[test]
fn command_paths_are_single_non_option_arguments() {
    let local = std::env::current_dir().unwrap().join("file");
    for path in [
        "a;whoami",
        "$(date)",
        "../b",
        "name\n",
        "'hi'",
        "ab\\c",
        "-p",
        "a/../z",
        "dir/",
        "//x",
        "/",
        "user@host:file",
        "a\0b",
    ] {
        assert!(Request::new(Direction::Download, local.clone(), path).is_none());
    }
    let down = Request::new(Direction::Download, local.clone(), "/var/log/db 2.txt").unwrap();
    assert_eq!(down.command, "cd '/var/log' && exec sz -b './db 2.txt'");
    let up = Request::new(Direction::Upload, local, "sub/log").unwrap();
    assert!(up.command.contains("test ! -L './log'"));
}
