// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fills a project with made-up exchanges, to try the apps' history views
//! with a large history:
//!
//! ```sh
//! cargo run --release -p hiccup-store --example seed -- big.hiccup 100000
//! ```

use std::time::{Duration, SystemTime};

use bytes::Bytes;
use hiccup_http::{Limits, Request, Response};
use hiccup_proxy::Exchange;
use hiccup_store::Store;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(path), Some(count)) = (args.next(), args.next()) else {
        return Err("usage: seed PROJECT.hiccup COUNT".into());
    };
    let count: u32 = count.parse()?;
    let mut store = Store::open(path.as_ref())?;
    let limits = Limits::default();
    let hosts = ["app.example.com", "api.example.com", "cdn.example.net"];
    let methods = ["GET", "GET", "GET", "POST", "PUT", "DELETE"];
    let kinds = [
        (200, "text/html"),
        (200, "application/json"),
        (304, "image/png"),
        (404, "text/html"),
        (500, "application/json"),
    ];
    for i in 0..count {
        let i = usize::try_from(i)?;
        let (host, method, (status, mime)) = (
            hosts[i % hosts.len()],
            methods[i % methods.len()],
            kinds[i % kinds.len()],
        );
        let request = format!(
            "{method} /items/{i}?page={} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: seed\r\n\r\n",
            i % 7
        );
        let body = format!("{{\"item\":{i}}}");
        let response = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let received = Request::parse(request.as_bytes(), &limits, true)?.ok_or("request")?;
        let response =
            Response::parse(response.as_bytes(), received.head().method(), &limits, true)?
                .ok_or("response")?;
        store.insert(&Exchange {
            id: 0,
            started: SystemTime::now(),
            duration: Duration::from_millis(u64::try_from(i % 300)?),
            client: "127.0.0.1:50000".parse()?,
            upstream: format!("{host}:443"),
            tls: true,
            forwarded: Bytes::from(request.clone()),
            received,
            modifications: Vec::new(),
            request_truncated: false,
            interim: Vec::new(),
            response: Some(response),
            response_truncated: false,
            delivered: None,
            error: None,
        })?;
    }
    println!("{count} exchanges added to {path}");
    Ok(())
}
