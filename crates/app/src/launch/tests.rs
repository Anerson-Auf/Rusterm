use super::Request;

fn parse<const N: usize>(args: [&str; N]) -> Option<Request> {
    Request::parse(args.map(Into::into))
}

#[test]
fn command_line_accepts_one_endpoint_or_one_saved_name() {
    let Some(Request::Address(ssh)) = parse(["ssh://deploy@[2001:db8::1]:2200/"]) else {
        panic!()
    };
    assert_eq!(
        (&*ssh.host, &*ssh.user, ssh.port),
        ("2001:db8::1", "deploy", 2200)
    );
    assert!(ssh.key.is_none());
    let Some(Request::Address(ssh)) = parse(["--ssh", "edge.lab"]) else {
        panic!()
    };
    assert_eq!((&*ssh.host, &*ssh.user, ssh.port), ("edge.lab", "", 22));
    assert_eq!(
        parse(["--server", "Стенд 1"]),
        Some(Request::Saved("Стенд 1".into()))
    );
}

#[test]
fn links_never_supply_commands_passwords_key_paths_or_extra_arguments() {
    for s in [
        "ssh://",
        "ssh://root:pw@host",
        "ssh://user%3Apass@host",
        "ssh://foo@bar@host",
        "ssh://a/command",
        "ssh://a//",
        "ssh://user@a?key=x",
        "ssh://a#command",
        "ssh://[::1]:",
        "ssh://::1",
        "ssh://host:0",
        "ssh://host:+22",
        "ssh://host:65536",
        "ssh://-p",
        "ssh://a b",
        "ssh://a\r\nb",
        "ssh://u@h;ls",
        "ssh://h\\path",
        "http://host",
    ] {
        assert!(parse([s]).is_none(), "{s}");
    }
    assert!(parse(["--server", ""]).is_none());
    assert!(parse(["--server", "--apply-update"]).is_none());
    assert!(parse(["--server", "name", "command"]).is_none());
    assert!(parse(["--ssh", "user@host", "id"]).is_none());
    assert!(parse(["--server", &"A".repeat(1025)]).is_none());
    assert!(parse(["--server", "abc\u{202e}def"]).is_none());
}

#[cfg(windows)]
#[test]
fn wire_format_revalidates_inputs() {
    for args in [
        vec!["ssh://server"],
        vec!["--server", "Лаборатория"],
        vec!["--ssh", "admin@[::1]:222"],
    ] {
        let request = Request::parse(args.into_iter().map(Into::into)).unwrap();
        assert_eq!(Request::decode(&request.encode()), Some(request));
    }
    for value in [
        "s",
        "ahost?command",
        "afoo/bar",
        "as:pass@host",
        "rshell",
        "sbad\nname",
    ] {
        assert!(Request::decode(value).is_none());
    }
}
