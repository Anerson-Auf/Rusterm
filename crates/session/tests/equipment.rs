use rusterm_session::equipment::{Status, import};
use std::io::Write;

#[test]
fn text_lists_support_russian_names_and_reject_duplicates() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("devices.txt");
    std::fs::write(
        &path,
        "\u{feff}IP Название\r\n192.0.2.1  53452\r\n2001:db8::1\tУзел 2",
    )?;
    let list = import(&path)?;
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].name, "Узел 2");
    let (encoded, _, _) = encoding_rs::WINDOWS_1251.encode("192.0.2.1;Офис");
    std::fs::write(&path, encoded)?;
    assert_eq!(import(&path)?[0].name, "Офис");
    for invalid in [
        "192.0.2.1 A\n192.0.2.1 B",
        "192.0.2.0/24 A",
        "not-ip test",
        "192.0.2.1",
        "",
    ] {
        std::fs::write(&path, invalid)?;
        assert!(import(&path).is_err());
    }
    Ok(())
}

#[test]
fn text_and_spreadsheet_exports_keep_the_second_field() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for (file, input, name) in [
        (
            "devices.txt",
            "192.0.2.1  Офис, стойка 3; этаж 2",
            "Офис, стойка 3; этаж 2",
        ),
        (
            "devices.tsv",
            "192.0.2.1\tОфис, 1; склад\tрезерв",
            "Офис, 1; склад",
        ),
        (
            "devices.csv",
            "IP address,Name,Note\n\"192.0.2.1\",\"Узел, \"\"А\"\"\",note",
            "Узел, \"А\"",
        ),
        ("devices.csv", "192.0.2.1 ; \"Цех; 02\" ; x", "Цех; 02"),
        ("devices.csv", "192.0.2.1,00042,ignored", "00042"),
    ] {
        let path = dir.path().join(file);
        std::fs::write(&path, input)?;
        let devices = import(&path)?;
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, name);
    }

    let path = dir.path().join("devices.csv");
    for invalid in [
        ",skipped",
        "\"192.0.2.1,name",
        "192.0.2.1\",name",
        "\t192.0.2.1\twrong",
        "192.0.2.1,,extra",
        "192.0.2.1\t\twrong",
        "192.0.2.1,\"missing",
        "192.0.2.1,\"a\"b",
    ] {
        std::fs::write(&path, format!("IP,Name\n{invalid}"))?;
        assert!(
            import(&path).unwrap_err().to_string().contains("Строка 2"),
            "{invalid}"
        );
    }
    Ok(())
}

#[test]
fn excel_preserves_numeric_device_names_and_ignores_extra_columns() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("devices.xlsx");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path)?);
    let options = zip::write::SimpleFileOptions::default();
    for (name, xml) in [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
              <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
              <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
              <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
            </Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
              <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
            </Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Devices" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
              <row r="1"><c r="A1" t="inlineStr"><is><t>192.0.2.1</t></is></c><c r="B1"><v>53452</v></c><c r="C1"><v>42</v></c></row>
              <row r="2"><c r="A2" t="inlineStr"><is><t>192.0.2.2</t></is></c><c r="B2" t="inlineStr"><is><t>00042</t></is></c></row>
            </sheetData></worksheet>"#,
        ),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(xml.as_bytes())?;
    }
    drop(zip.finish()?);
    let list = import(&path)?;
    assert_eq!(list[0].ip.to_string(), "192.0.2.1");
    assert_eq!(list[0].name, "53452");
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].name, "00042");
    Ok(())
}

#[test]
fn manual_resume_does_not_repeat_completed_or_ambiguous_commands() {
    for status in [
        Status::Checked,
        Status::ChangedKey,
        Status::HandshakeFailed,
        Status::CommandFailed(1, 42),
        Status::ExecRejected(1),
        Status::Executing(1),
        Status::Uncertain(1),
    ] {
        assert!(!status.eligible());
    }
    assert!(Status::Offline.eligible());
}

#[test]
fn retry_only_transport_errors_before_login() {
    use rusterm_ssh_engine::SshError;
    use std::io::ErrorKind;
    let io = |kind: ErrorKind| SshError::ConnectionFailed(russh::Error::IO(kind.into()));
    assert!(io(ErrorKind::ConnectionRefused).is_network_connect_error());
    assert!(io(ErrorKind::UnexpectedEof).is_network_connect_error());
    assert!(SshError::ConnectionTimeout.is_network_connect_error());
    assert!(!io(ErrorKind::InvalidData).is_network_connect_error());
    assert!(!io(ErrorKind::PermissionDenied).is_network_connect_error());
    assert!(!SshError::ConnectionFailed(russh::Error::Disconnect).is_network_connect_error());
    assert!(!SshError::AuthenticationTimeout.is_network_connect_error());
    assert!(!SshError::AuthenticationRejected.is_network_connect_error());
}
