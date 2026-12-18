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
fn excel_preserves_numeric_device_names_and_ignores_extra_columns() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("devices.xlsx");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path)?);
    let options = zip::write::SimpleFileOptions::default();
    for (name, xml) in [
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Devices" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>192.0.2.1</t></is></c><c r="B1"><v>53452</v></c><c r="C1"><v>42</v></c></row></sheetData></worksheet>"#,
        ),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(xml.as_bytes())?;
    }
    drop(zip.finish()?);
    let list = import(&path)?;
    assert_eq!(list[0].ip.to_string(), "192.0.2.1");
    assert_eq!(list[0].name, "53452");
    Ok(())
}

#[test]
fn manual_resume_does_not_repeat_completed_or_ambiguous_commands() {
    for status in [
        Status::Checked,
        Status::ChangedKey,
        Status::Executing(1),
        Status::Uncertain(1),
    ] {
        assert!(!status.eligible());
    }
    assert!(Status::Offline.eligible());
}
