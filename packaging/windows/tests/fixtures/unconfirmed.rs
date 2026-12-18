#![windows_subsystem = "windows"]

use std::{env, fs, process};

fn main() {
    let mut args = env::args().skip(1);
    assert_eq!(args.next().as_deref(), Some("--updated"));
    let marker = env::current_exe().unwrap().with_extension("attempted");
    fs::write(marker, args.next().unwrap()).unwrap();
    process::exit(13);
}
