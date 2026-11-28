// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a history view needs: an event once an exchange is recorded, the new
//! rows since the newest one shown, and the parts of a message.

use std::net::SocketAddr;
use std::time::Duration;

use hiccup_control::Handler;
use hiccup_control::api::{method, notification};
use hiccup_core::Instance;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn origin() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                let _ = s.read(&mut [0u8; 4096]).await;
                let _ = s
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .await;
            });
        }
    });
    addr
}

async fn call(instance: &Instance, name: &str, params: Value) -> Value {
    instance.call(name, params).await.unwrap()
}

#[tokio::test]
async fn a_recorded_exchange_is_announced_listed_and_parsed() {
    let dir = tempfile::tempdir().unwrap();
    let instance = Instance::new("t", dir.path());
    instance.open_project(&dir.path().join("p.hiccup")).unwrap();
    let mut events = instance.notifier().subscribe();
    let started = call(
        &instance,
        method::PROXY_START,
        json!({"listen": ["127.0.0.1:0"]}),
    )
    .await;
    let proxy = started["proxy"]["listen"][0].as_str().unwrap().to_owned();
    let origin = origin().await;

    let mut ids = Vec::new();
    for path in ["/one", "/two"] {
        let mut client = tokio::net::TcpStream::connect(&proxy).await.unwrap();
        let request = format!("GET http://{origin}{path} HTTP/1.1\r\nConnection: close\r\n\r\n");
        client.write_all(request.as_bytes()).await.unwrap();
        client.read_to_end(&mut Vec::new()).await.unwrap();
        let id = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let event = events.recv().await.unwrap();
                if event.method == notification::HISTORY_RECORDED {
                    return event.params["id"].as_u64().unwrap();
                }
            }
        })
        .await
        .expect("history.recorded");
        ids.push(id);
    }

    // Catching up: only what is newer than the newest row shown.
    let page = call(&instance, method::HISTORY_LIST, json!({"after": ids[0]})).await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], ids[1]);
    assert_eq!(items[0]["target"], format!("http://{origin}/two"));

    // The viewer locates the parts of the recorded response.
    let shown = call(&instance, method::HISTORY_SHOW, json!({"id": ids[1]})).await;
    let parts = call(
        &instance,
        method::MESSAGE_PARSE,
        json!({"raw": shown["response"], "kind": "response"}),
    )
    .await;
    assert_eq!(
        parts["start_line"][1],
        json!({"start": 9, "end": 12}),
        "200"
    );
    assert_eq!(parts["headers"].as_array().unwrap().len(), 2);
    assert_eq!(parts["body"], json!({"start": 57, "end": 59}));
    assert!(parts.get("anomalies").is_none());
    instance.shutdown().await;
}

#[tokio::test]
async fn parsing_needs_no_project_and_checks_its_input() {
    let dir = tempfile::tempdir().unwrap();
    let instance = Instance::new("t", dir.path());
    let parts = call(
        &instance,
        method::MESSAGE_PARSE,
        json!({"raw": "R0VUIC8gSFRUUC8xLjENCg0K", "kind": "request"}),
    )
    .await;
    assert_eq!(parts["head_complete"], true);
    let bad = instance
        .call(
            method::MESSAGE_PARSE,
            json!({"raw": "%%", "kind": "request"}),
        )
        .await;
    assert!(bad.unwrap_err().message.contains("base64"));
}
