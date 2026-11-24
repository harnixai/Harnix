//! How a flow's webhooks go out in Harnix: [`HarnixWebhooks`], the extension's own HTTP client.
//! The flow library has none; it hands each delivery to the host's `HookTransport`. An
//! application changes where and how they go with `FlowBuilder::hook_transport` — its own egress
//! policy for hooks.

use crate::runner::{HookTransport, HOOK_TIMEOUT};

/// Webhooks over HTTP (`reqwest`): through the environment's proxy for the world, none for this
/// machine.
pub struct HarnixWebhooks {
    world: Result<reqwest::Client, String>,
    local: Result<reqwest::Client, String>,
}

impl Default for HarnixWebhooks {
    fn default() -> Self {
        Self::new()
    }
}

impl HarnixWebhooks {
    pub fn new() -> Self {
        Self {
            world: reqwest::Client::builder().timeout(HOOK_TIMEOUT).build().map_err(|e| e.without_url().to_string()),
            local: reqwest::Client::builder()
                .timeout(HOOK_TIMEOUT)
                .no_proxy()
                .build()
                .map_err(|e| e.without_url().to_string()),
        }
    }
}

#[async_trait::async_trait]
impl HookTransport for HarnixWebhooks {
    async fn post(&self, url: &str, headers: &[(String, String)], body: Vec<u8>) -> Result<u16, String> {
        let client = if is_loopback(url) { &self.local } else { &self.world };
        let client = client.as_ref().map_err(|e| format!("no HTTP client: {e}"))?;
        let mut req = client.post(url).header("content-type", "application/json");
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        // The error without the URL: it may carry a token.
        let res = req.body(body).send().await.map_err(|e| e.without_url().to_string())?;
        let code = res.status().as_u16();
        if res.status().is_success() {
            Ok(code)
        } else {
            Err(format!("HTTP {code}"))
        }
    }
}

/// Whether a URL is this machine's.
pub(crate) fn is_loopback(url: &str) -> bool {
    let host = url.split_once("://").map_or(url, |(_, r)| r).split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = if host.starts_with('[') {
        host.split(']').next().unwrap_or_default().trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or_default()
    };
    host == "localhost"
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_unspecified(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.is_unspecified() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_is_not_reached_through_a_proxy() {
        for url in ["http://127.0.0.1:4099/h", "http://localhost/x", "http://[::1]:80/", "http://u@127.0.0.2/"] {
            assert!(is_loopback(url), "{url}");
        }
        for url in ["https://erp.example.com/h", "http://10.0.0.1/", "http://localhost.example/"] {
            assert!(!is_loopback(url), "{url}");
        }
        assert!(is_loopback("http://[::ffff:127.0.0.1]:8/") && is_loopback("http://0.0.0.0:9/"));
    }

    /// A delivery to this machine: posted with its headers and body, the status code of a
    /// success; a failure says the status without the URL, which may hold a token.
    #[tokio::test]
    async fn a_delivery_is_posted_and_a_failure_carries_no_url() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = tokio::spawn(async move {
            let mut seen = vec![];
            for status in ["204 No Content", "500 Internal Server Error"] {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 8192];
                let mut got = String::new();
                while !got.contains("{\"n\":1}") {
                    let n = s.read(&mut buf).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    got.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
                seen.push(got);
                s.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes()).await.unwrap();
            }
            seen
        });
        let hooks = HarnixWebhooks::new();
        let url = format!("http://127.0.0.1:{port}/h?token=secret");
        let headers = vec![("x-harnix-event".to_string(), "run.created".to_string())];
        assert_eq!(hooks.post(&url, &headers, br#"{"n":1}"#.to_vec()).await, Ok(204));
        let failed = hooks.post(&url, &headers, br#"{"n":1}"#.to_vec()).await.unwrap_err();
        assert_eq!(failed, "HTTP 500");
        let seen = served.await.unwrap();
        let first = seen[0].to_ascii_lowercase();
        assert!(first.starts_with("post /h?token=secret http/1.1"), "{first}");
        assert!(first.contains("x-harnix-event: run.created") && first.contains("content-type: application/json"), "{first}");
        // Nobody there: the error does not carry the URL.
        let gone = hooks.post("http://127.0.0.1:9/h?token=secret", &headers, vec![]).await.unwrap_err();
        assert!(!gone.contains("secret"), "{gone}");
    }
}
