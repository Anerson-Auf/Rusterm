use super::{Bundle, Plan};
use reqwest::{Client, RequestBuilder, StatusCode, Url, header, redirect};
use rusterm_i18n as tr;
use rusterm_session::bundle::MAX_BYTES;
use std::time::Duration;

type Error = &'static str;

pub(super) struct Connection {
    read: RequestBuilder,
    write: RequestBuilder,
    label: String,
}

pub(in crate::workspace::settings::library) struct Remote {
    pub(in crate::workspace::settings::library) label: String,
    write: Option<RequestBuilder>,
}

fn client(tls: bool) -> Result<Client, Error> {
    Client::builder()
        .https_only(tls)
        .redirect(redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| tr::dav_failed())
}

fn strong_tag(response: &reqwest::Response) -> Option<header::HeaderValue> {
    let mut tags = response.headers().get_all(header::ETAG).iter();
    let tag = tags.next()?;
    let b = tag.as_bytes();
    if tags.next().is_some()
        || !(2..=1024).contains(&b.len())
        || b[0] != b'"'
        || b[b.len() - 1] != b'"'
        || b[1..b.len() - 1]
            .iter()
            .any(|&v| v == b'"' || v < 33 || v == 127)
    {
        return None;
    }
    Some(tag.clone())
}

impl Connection {
    pub(super) fn new(address: &str, user: &str, password: &str) -> Result<Self, Error> {
        let url = Url::parse(address).map_err(|_| tr::dav_url_error())?;
        if address.len() > 2048
            || address.contains(['\\', '\r', '\n', '\t'])
            || !address.starts_with("https://")
            || url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || address[8..]
                .split('/')
                .next()
                .is_some_and(|s| s.contains('@'))
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.path().to_ascii_lowercase().ends_with(".json")
            || user.contains(':')
            || user.chars().chain(password.chars()).any(char::is_control)
            || user.is_empty() != password.is_empty()
            || user.len() + password.len() > 8192
        {
            return Err(tr::dav_url_error());
        }
        Ok(Self::at(client(true)?, url, user, password))
    }

    fn at(client: Client, url: Url, user: &str, password: &str) -> Self {
        let auth = |req: RequestBuilder| {
            if user.is_empty() {
                req
            } else {
                req.basic_auth(user, Some(password))
            }
        };
        Self {
            read: auth(client.get(url.clone())).header(header::CACHE_CONTROL, "no-cache"),
            write: auth(client.put(url.clone())),
            label: url.to_string(),
        }
    }

    pub(super) async fn review(self, local: Bundle, push: bool) -> Result<(Plan, Remote), Error> {
        let mut response = self.read.send().await.map_err(|_| tr::dav_failed())?;
        let (remote, write) = match response.status() {
            StatusCode::NOT_FOUND if push => (
                Bundle::default(),
                Some(self.write.header(header::IF_NONE_MATCH, "*")),
            ),
            StatusCode::OK => {
                let write = if push {
                    let tag = strong_tag(&response).ok_or_else(tr::dav_tag)?;
                    Some(self.write.header(header::IF_MATCH, tag))
                } else {
                    None
                };
                if response
                    .content_length()
                    .is_some_and(|l| l > MAX_BYTES as u64)
                {
                    return Err(tr::bundle_invalid());
                }
                let mut bytes = vec![];
                while let Some(part) = response.chunk().await.map_err(|_| tr::dav_failed())? {
                    if part.len() > MAX_BYTES - bytes.len() {
                        return Err(tr::bundle_invalid());
                    }
                    bytes.extend_from_slice(&part);
                }
                (
                    Bundle::decode(&bytes).map_err(|_| tr::bundle_invalid())?,
                    write,
                )
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(tr::dav_denied()),
            _ => return Err(tr::dav_failed()),
        };
        let plan = if push {
            remote.review(local)
        } else {
            local.review(remote)
        }
        .map_err(|_| tr::bundle_invalid())?;
        Ok((
            plan,
            Remote {
                label: self.label,
                write,
            },
        ))
    }
}

impl Remote {
    pub(in crate::workspace::settings::library) async fn save(
        self,
        data: Vec<u8>,
    ) -> Result<(), Error> {
        let request = self.write.ok_or_else(tr::dav_failed)?;
        let result = request
            .header(header::CONTENT_TYPE, "application/json")
            .body(data)
            .send()
            .await
            .map_err(|_| tr::dav_failed())?;
        match result.status() {
            StatusCode::OK | StatusCode::CREATED | StatusCode::NO_CONTENT => Ok(()),
            StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT => Err(tr::dav_changed()),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(tr::dav_denied()),
            _ => Err(tr::dav_failed()),
        }
    }
}

#[cfg(test)]
mod tests;
