// OSC 7 can span SSH packets. Keep the last directory per output batch, but
// never lose a pause when an inner shell and the original shell both report.
#[derive(Default)]
pub(in crate::workspace) struct Report {
    pub path: Option<String>,
    pub pause: bool,
}

pub(in crate::workspace) struct Folders {
    host: String,
    prefix: usize,
    escaped: bool,
    data: Vec<u8>,
    pub report: Option<Report>,
}

const START: &[u8] = b"\x1b]7;";
const LIMIT: usize = 16 * 1024;

impl Folders {
    pub fn new(host: &str) -> Self {
        Self {
            host: authority(host).to_owned(),
            prefix: 0,
            escaped: false,
            data: Vec::new(),
            report: None,
        }
    }

    pub fn feed(&mut self, packet: &[u8]) {
        if self.prefix == 0 && !packet.contains(&0x1b) {
            return;
        }
        for &byte in packet {
            if self.prefix < START.len() {
                self.prefix = if byte == START[self.prefix] {
                    self.prefix + 1
                } else {
                    usize::from(byte == 0x1b)
                };
                continue;
            }
            if self.escaped {
                self.finish(byte == b'\\');
                if byte == b']' {
                    self.prefix = 2
                }
            } else if byte == 0x1b {
                self.escaped = true;
            } else if byte == 7 {
                self.finish(true);
            } else if byte < 32 || self.data.len() >= LIMIT {
                self.finish(false);
            } else {
                self.data.push(byte);
            }
        }
    }

    fn finish(&mut self, complete: bool) {
        let path = if complete {
            decode(&self.host, &self.data)
        } else {
            None
        };
        let report = self.report.get_or_insert_with(Default::default);
        report.pause |= path.is_none();
        report.path = path;
        self.data.clear();
        self.escaped = false;
        self.prefix = 0;
    }
}

fn authority(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

fn decode(expected: &str, data: &[u8]) -> Option<String> {
    let uri = std::str::from_utf8(data).ok()?.strip_prefix("file://")?;
    let (host, path) = uri.split_once('/')?;
    if host.is_empty()
        || host.contains(['@', '?', '#', '%', '\\'])
        || !authority(host).eq_ignore_ascii_case(expected)
        || path.starts_with('/')
        || path.contains(['?', '#', '\\'])
    {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len() + 1);
    bytes.push(b'/');
    let mut input = path.bytes();
    while let Some(c) = input.next() {
        let byte = if c == b'%' {
            let hi = (input.next()? as char).to_digit(16)?;
            let lo = (input.next()? as char).to_digit(16)?;
            let byte = (hi * 16 + lo) as u8;
            if byte == b'/' {
                return None;
            }
            byte
        } else {
            c
        };
        bytes.push(byte);
    }
    let path = String::from_utf8(bytes).ok()?;
    if path.len() > 4096
        || path.chars().any(|c| {
            c.is_control() || matches!(c,'\\'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        || path.split('/').any(|p| matches!(p, "." | ".."))
    {
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_terminators_allow_every_packet_boundary() {
        for end in ["\x07", "\x1b\\"] {
            let payload = format!("log\x1b]0;title\x07\x1b]7;file://NODE/a%20b/%D0%AF{end}log");
            for i in 0..=payload.len() {
                let mut folders = Folders::new("node");
                folders.feed(&payload.as_bytes()[..i]);
                folders.feed(&payload.as_bytes()[i..]);
                let report = folders.report.unwrap();
                assert!(!report.pause);
                assert_eq!(report.path.as_deref(), Some("/a b/Я"));
            }
        }
        assert_eq!(decode("::1", b"file://[::1]/").as_deref(), Some("/"));
    }
    #[test]
    fn unverified_or_invalid_paths_pause_even_when_followed_by_a_valid_report() {
        for uri in [
            "file:///tmp",
            "file://inner/home",
            "file://user@node/home",
            "file://node/a%00",
            "file://node/a%",
            "file://node/%FF",
            "file://node/%2e./etc",
            "file://node/a%2Fb",
            "file://node//other/share",
            "file://node/a#b",
            "ssh://node/tmp",
        ] {
            let mut folders = Folders::new("node");
            folders.feed(format!("\x1b]7;{uri}\x07").as_bytes());
            assert!(folders.report.as_ref().unwrap().path.is_none(), "{uri}");
            folders.feed(b"\x1b]7;file://node/ok\x07");
            let report = folders.report.unwrap();
            assert!(report.pause, "{uri}");
            assert_eq!(report.path.as_deref(), Some("/ok"));
        }
        let mut folders = Folders::new("node");
        folders.feed(b"\x1b]7;");
        folders.feed(&vec![b'a'; LIMIT + 1]);
        assert!(folders.data.is_empty());
        assert!(folders.report.unwrap().pause);
    }
}
