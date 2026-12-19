use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
const LOCAL: &[u8] =
    br#"{"rusterm_library":1,"entries":[{"Snippet":{"name":"Tools","group":"","body":"date"}}]}"#;
const OTHER: &str =
    r#"{"rusterm_library":1,"entries":[{"Snippet":{"name":"Work","group":"","body":"pwd"}}]}"#;

async fn fixture(
    status: &'static str,
    headers: &'static str,
    body: &'static str,
    write: Option<&'static str>,
) -> (Connection, tokio::task::JoinHandle<Vec<String>>) {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!(
        "http://{}/library.json",
        socket.local_addr().unwrap()
    ))
    .unwrap();
    let remote = Connection::at(
        Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap(),
        url,
        "test",
        "sample",
    );
    let handle = tokio::spawn(async move {
        let mut requests = vec![];
        let first = format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let next = write
            .map(|s| format!("HTTP/1.1 {s}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"));
        for response in std::iter::once(first).chain(next) {
            let (mut stream, _) = socket.accept().await.unwrap();
            let mut request = String::new();
            let mut buffer = [0; 4096];
            loop {
                let n = stream.read(&mut buffer).await.unwrap();
                assert!(n > 0);
                request.push_str(std::str::from_utf8(&buffer[..n]).unwrap());
                if let Some((head, data)) = request.split_once("\r\n\r\n") {
                    let len = head
                        .lines()
                        .find_map(|s| {
                            s.to_ascii_lowercase()
                                .strip_prefix("content-length: ")
                                .map(|s| s.parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if data.len() >= len {
                        break;
                    }
                }
            }
            requests.push(request);
            stream.write_all(response.as_bytes()).await.unwrap();
        }
        requests
    });
    (remote, handle)
}

#[test]
fn rejects_unsafe_addresses_before_sending_credentials() {
    for input in [
        "http://host/lib.json",
        "https://user@host/lib.json",
        "https://host/lib.json?t=a",
        "https://host/lib.json#x",
        "https://host/",
        "file:///tmp/x.json",
        "https://a\\@b/test.json",
    ] {
        assert!(Connection::new(input, "test", "sample").is_err());
    }
}

#[tokio::test]
async fn read_has_no_write_and_merge_keeps_remote_records_with_a_strong_validator() {
    let (source, requests) = fixture("200 OK", "", OTHER, None).await;
    let (plan, destination) = source.review(Bundle::default(), false).await.unwrap();
    assert_eq!(plan.len(), 1);
    assert!(destination.write.is_none());
    assert_eq!(requests.await.unwrap().len(), 1);
    let (source, requests) = fixture(
        "200 OK",
        "ETag: \"rev-7\"\r\n",
        OTHER,
        Some("204 No Content"),
    )
    .await;
    let (plan, remote) = source
        .review(Bundle::decode(LOCAL).unwrap(), true)
        .await
        .unwrap();
    remote.save(plan.encode(&[true]).unwrap()).await.unwrap();
    let requests = requests.await.unwrap();
    assert!(requests[0].starts_with("GET /library.json "));
    assert!(requests[1].starts_with("PUT /library.json "));
    assert!(
        requests
            .iter()
            .all(|r| r.to_ascii_lowercase().contains("authorization: basic "))
    );
    assert!(
        requests[1]
            .to_ascii_lowercase()
            .contains("if-match: \"rev-7\"")
    );
    let (_, bytes) = requests[1].split_once("\r\n\r\n").unwrap();
    let both = Bundle::default()
        .review(Bundle::decode(bytes.as_bytes()).unwrap())
        .unwrap();
    assert_eq!(both.len(), 2);
}

#[tokio::test]
async fn creation_race_redirect_and_weak_tags_do_not_overwrite() {
    let (source, requests) =
        fixture("404 Not Found", "", "", Some("412 Precondition Failed")).await;
    let (plan, remote) = source
        .review(Bundle::decode(LOCAL).unwrap(), true)
        .await
        .unwrap();
    assert_eq!(
        remote.save(plan.encode(&[true]).unwrap()).await,
        Err(tr::dav_changed())
    );
    assert!(
        requests.await.unwrap()[1]
            .to_ascii_lowercase()
            .contains("if-none-match: *")
    );
    for (status, headers, expected) in [
        (
            "307 Redirect",
            "Location: /wrong.json\r\n",
            tr::dav_failed(),
        ),
        ("200 OK", "ETag: W/\"weak\"\r\n", tr::dav_tag()),
        ("200 OK", "", tr::dav_tag()),
        ("403 Forbidden", "", tr::dav_denied()),
    ] {
        let (source, requests) = fixture(status, headers, OTHER, None).await;
        assert_eq!(
            source
                .review(Bundle::decode(LOCAL).unwrap(), true)
                .await
                .err(),
            Some(expected)
        );
        assert_eq!(requests.await.unwrap().len(), 1);
    }
}
