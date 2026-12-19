use rusterm_session::Profile;
use std::ffi::OsString;

#[cfg(windows)]
pub mod pipe;

#[cfg(test)]
mod tests;

pub const MAX_BYTES: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Address(Profile),
    Saved(String),
}

impl Request {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Option<Self> {
        let mut args = args.into_iter();
        let first = args.next()?.into_string().ok()?;
        let request = match first.as_str() {
            "--server" => Self::saved(args.next()?.into_string().ok()?)?,
            "--ssh" => Self::address(args.next()?.to_str()?)?,
            _ => {
                let address = first.strip_prefix("ssh://")?;
                Self::address(address.strip_suffix('/').unwrap_or(address))?
            }
        };
        args.next().is_none().then_some(request)
    }

    fn saved(name: String) -> Option<Self> {
        if name.trim() != name
            || name.is_empty()
            || name.len() > MAX_BYTES
            || name.starts_with('-')
            || name.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return None;
        }
        Some(Self::Saved(name))
    }

    fn address(s: &str) -> Option<Self> {
        if s.is_empty() || s.len() > 512 {
            return None;
        }
        let (user, host) = match s.split_once('@') {
            Some((user, host)) => {
                if user.len() > 128
                    || user.is_empty()
                    || user.starts_with('-')
                    || !user
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-$+".contains(&c))
                {
                    return None;
                }
                (user, host)
            }
            None => ("", s),
        };
        let (host, port) = if let Some(bracket) = host.strip_prefix('[') {
            let (literal, tail) = bracket.split_once(']')?;
            let ip = literal.parse::<std::net::Ipv6Addr>().ok()?;
            (
                ip.to_string(),
                if tail.is_empty() {
                    None
                } else {
                    Some(tail.strip_prefix(':')?)
                },
            )
        } else {
            let (name, port) = host
                .split_once(':')
                .map_or((host, None), |(n, p)| (n, Some(p)));
            if name.len() > 253
                || name.trim_end_matches('.').is_empty()
                || name
                    .strip_suffix('.')
                    .unwrap_or(name)
                    .split('.')
                    .any(|part| {
                        part.is_empty()
                            || part.len() > 63
                            || part.starts_with('-')
                            || part.ends_with('-')
                            || !part
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                    })
            {
                return None;
            }
            (name.to_owned(), port)
        };
        let port = match port {
            Some(port) if port.len() <= 5 && port.bytes().all(|c| c.is_ascii_digit()) => {
                port.parse::<std::num::NonZeroU16>().ok()?.get()
            }
            Some(_) => return None,
            None => 22,
        };
        Some(Self::Address(Profile {
            host,
            port,
            user: user.into(),
            key: None,
        }))
    }

    #[cfg(windows)]
    fn encode(&self) -> String {
        match self {
            Self::Saved(name) => format!("s{name}"),
            Self::Address(p) => {
                let host = if p.host.contains(':') {
                    format!("[{}]", p.host)
                } else {
                    p.host.clone()
                };
                let login = if p.user.is_empty() {
                    String::new()
                } else {
                    format!("{}@", p.user)
                };
                format!("a{login}{host}:{}", p.port)
            }
        }
    }

    #[cfg(windows)]
    fn decode(s: &str) -> Option<Self> {
        if let Some(name) = s.strip_prefix('s') {
            Self::saved(name.to_owned())
        } else {
            Self::address(s.strip_prefix('a')?)
        }
    }
}
