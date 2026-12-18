use super::{Device, Status};
use anyhow::Result;
use rusterm_i18n as tr;
use std::{
    io::{BufWriter, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use zip::{ZipWriter, write::SimpleFileOptions};

pub struct Report {
    headers: [&'static str; 4],
    rows: Vec<(String, String, Option<SystemTime>, String)>,
}

impl Report {
    /// Freeze the visible rows and language before opening the save dialog.
    pub fn snapshot<'a>(
        rows: impl Iterator<Item = (&'a Device, Status, Option<SystemTime>)>,
    ) -> Self {
        Self {
            headers: [
                "IP",
                tr::report_name(),
                tr::report_time(),
                tr::report_result(),
            ],
            rows: rows
                .map(|(device, status, changed)| {
                    (
                        device.ip.to_string(),
                        device.name.clone(),
                        changed,
                        status.label(),
                    )
                })
                .collect(),
        }
    }

    pub fn save(self, path: &Path) -> Result<usize> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        let mut zip = ZipWriter::new(BufWriter::new(file.as_file_mut()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, xml) in PARTS {
            zip.start_file(*name, options)?;
            zip.write_all(xml.as_bytes())?;
        }
        zip.start_file("xl/worksheets/sheet1.xml", options)?;
        zip.write_all(SHEET.as_bytes())?;
        for (col, title) in ['A', 'B', 'C', 'D'].into_iter().zip(self.headers) {
            text(&mut zip, col, 1, title)?;
        }
        zip.write_all(b"</row>")?;
        let count = self.rows.len();
        for (i, (ip, name, changed, result)) in self.rows.into_iter().enumerate() {
            let row = i + 2;
            write!(zip, r#"<row r="{row}">"#)?;
            text(&mut zip, 'A', row, &ip)?;
            text(&mut zip, 'B', row, &name)?;
            if let Some(time) = changed {
                // In the default Excel calendar 1970-01-01 is day 25569.
                let serial = 25_569.0 + time.duration_since(UNIX_EPOCH)?.as_secs_f64() / 86_400.0;
                write!(zip, r#"<c r="C{row}" s="1"><v>{serial}</v></c>"#)?;
            }
            text(&mut zip, 'D', row, &result)?;
            zip.write_all(b"</row>")?;
        }
        write!(
            zip,
            r#"</sheetData><autoFilter ref="A1:D{}"/></worksheet>"#,
            count + 1
        )?;
        zip.finish()?.flush()?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|error| error.error)?;
        Ok(count)
    }
}

fn text(out: &mut impl Write, col: char, row: usize, value: &str) -> std::io::Result<()> {
    // An inline string preserves leading zeros and formula-like device names.
    let mut raw = String::with_capacity(value.len());
    for (i, c) in value.char_indices() {
        match c {
            '&' => raw.push_str("&amp;"),
            '<' => raw.push_str("&lt;"),
            '>' => raw.push_str("&gt;"),
            '\u{fffe}' | '\u{ffff}' => raw.push('\u{fffd}'),
            '_' if value.as_bytes().get(i..i + 7).is_some_and(|s| {
                s[1] == b'x' && s[6] == b'_' && s[2..6].iter().all(u8::is_ascii_hexdigit)
            }) =>
            {
                raw.push_str("_x005F_")
            }
            _ => raw.push(c),
        }
    }
    write!(
        out,
        r#"<c r="{col}{row}" t="inlineStr"><is><t xml:space="preserve">{raw}</t></is></c>"#
    )
}

const SHEET: &str = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>
  <cols>
    <col min="1" max="1" width="40" customWidth="1"/>
    <col min="2" max="2" width="36" customWidth="1"/>
    <col min="3" max="3" width="24" customWidth="1"/>
    <col min="4" max="4" width="44" customWidth="1"/>
  </cols>
  <sheetData><row r="1">"#;

const PARTS: &[(&str, &str)] = &[
    (
        "[Content_Types].xml",
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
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
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="SSH" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#,
    ),
    (
        "xl/_rels/workbook.xml.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#,
    ),
    (
        "xl/styles.xml",
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy-mm-dd hh:mm:ss"/></numFmts>
  <fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>
  <fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
  <borders count="1"><border/></borders>
  <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
  <cellXfs count="2">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
    <xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>
  </cellXfs>
  <cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"#,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{Data, Reader, Xlsx};
    use std::{fs, time::Duration};

    #[test]
    fn report_round_trips_as_text_and_never_clobbers_a_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("devices.xlsx");
        let labels = ["=1+1", "00042", "Офис <3 & A>", "_x000A_", "</t><f>2+2</f>"];
        let devices: Vec<_> = labels
            .iter()
            .enumerate()
            .map(|(i, label)| Device {
                ip: std::net::Ipv6Addr::from(i as u128 + 1).into(),
                name: label.to_string(),
            })
            .collect();
        let snapshot = || {
            Report::snapshot(devices.iter().enumerate().map(|(i, device)| {
                if i == 0 {
                    (device, Status::Pending, None)
                } else {
                    (
                        device,
                        Status::Checked,
                        Some(UNIX_EPOCH + Duration::from_secs(43_200)),
                    )
                }
            }))
        };
        assert_eq!(snapshot().save(&path)?, devices.len());
        let bytes = fs::read(&path)?;
        assert!(snapshot().save(&path).is_err());
        assert_eq!(fs::read(&path)?, bytes);
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        let mut book = Xlsx::new(std::io::Cursor::new(&bytes))?;
        let sheet = book.worksheet_range("SSH")?;
        assert_eq!(sheet.get_size(), (6, 4));
        assert_eq!(sheet[(1, 2)], Data::Empty);
        assert!(matches!(sheet[(2,2)], Data::DateTime(time) if time.as_f64() == 25_569.5));
        assert_eq!(sheet[(2, 3)], Data::String(Status::Checked.label()));
        assert!(book.worksheet_formula("SSH")?.is_empty());
        for (i, name) in labels.into_iter().enumerate() {
            assert_eq!(sheet[(i + 1, 1)], Data::String(name.into()));
        }
        let imported = super::super::import(&path)?;
        assert_eq!(imported.len(), devices.len());
        for (expected, actual) in devices.iter().zip(imported) {
            assert_eq!(expected.ip, actual.ip);
            assert_eq!(expected.name, actual.name);
        }
        Ok(())
    }
}
