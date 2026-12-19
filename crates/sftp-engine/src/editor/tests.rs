use super::*;

fn open(bytes: &[u8]) -> Result<Document> {
    Document::decode(
        "/srv",
        "test",
        Stamp {
            size: bytes.len() as u64,
            modified: Some(50),
            mode: 0o640,
            uid: Some(1),
            gid: Some(2),
        },
        bytes.to_vec(),
    )
}

#[test]
fn local_text_checks_the_listing_and_uses_the_same_decoder() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("draft.txt");
    std::fs::write(&path, b"\xef\xbb\xbftext\r\n")?;
    let meta = path.metadata()?;
    let mut item = Entry {
        name: "draft.txt".into(),
        hidden: false,
        stamp: Some(meta.modified()?),
        directory: false,
        size: meta.len(),
    };
    assert_eq!(read_local_text(dir.path(), &item)?, "text\n");
    std::fs::write(&path, b"replaced")?;
    assert!(read_local_text(dir.path(), &item).is_err());
    item.name = "../draft.txt".into();
    assert!(read_local_text(dir.path(), &item).is_err());
    Ok(())
}

#[test]
fn unchanged_text_round_trips_byte_for_byte() -> Result<()> {
    for text in [
        "",
        "no final newline",
        "текст\n",
        "列\tα\r\n\r\n",
        "\u{feff}service\r\nstart",
    ] {
        let doc = open(text.as_bytes())?;
        assert_eq!(doc.encode(doc.text())?, text.as_bytes());
    }
    let doc = open("\u{feff}один\r\nдва".as_bytes())?;
    assert_eq!(doc.text(), "один\nдва");
    assert_eq!(
        doc.encode("раз\nдва\n")?,
        "\u{feff}раз\r\nдва\r\n".as_bytes()
    );
    assert!(doc.encode(&"\n".repeat(LIMIT)).is_err());
    Ok(())
}

#[test]
fn reject_binary_mixed_lines_and_special_modes() {
    for bytes in [
        b"abc\0def".as_slice(),
        b"\xff",
        b"a\rb",
        b"x\ny\r\n",
        b"\x1b[30m",
        "a\u{202e}".as_bytes(),
    ] {
        assert!(open(bytes).is_err());
    }
    assert!(open(&vec![b'a'; LIMIT + 1]).is_err());
    let mut stamp = open(b"a").unwrap().stamp;
    assert!(stamp.can_replace());
    for mode in [0o444, 0o4666, 0o2666, 0o1666] {
        stamp.mode = mode;
        assert!(!stamp.can_replace());
    }
    stamp.mode = 0o600;
    stamp.uid = None;
    assert!(!stamp.can_replace());
}
