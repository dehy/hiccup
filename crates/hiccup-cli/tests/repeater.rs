// SPDX-License-Identifier: AGPL-3.0-or-later

//! `hiccup repeater` against a running instance: create, send, edit, send
//! again, go through the history, close; and `hiccup send` without one.

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::{Env, wait_exit};
use serde_json::Value;

/// An origin answering each request with its request line as the body.
fn origin() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { return };
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut chunk) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&buf);
                let line = text.lines().next().unwrap_or_default();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{line}",
                    line.len()
                );
                let _ = s.write_all(reply.as_bytes());
            });
        }
    });
    addr
}

/// Kills the instance if the test fails before stopping it.
struct Serving(std::process::Child);

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn text(env: &Env, args: &[&str]) -> String {
    let out = env.run(args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn refused(env: &Env, args: &[&str], expected: &str) {
    let out = env.run(args);
    assert!(!out.status.success(), "{args:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(expected), "{args:?}: {stderr}");
}

fn decode(v: &Value) -> Vec<u8> {
    data_encoding::BASE64
        .decode(v.as_str().unwrap().as_bytes())
        .unwrap()
}

#[test]
fn tabs_are_created_sent_edited_and_replayed() {
    let env = Env::new();
    let project = env.path("work.hiccup");
    let (serve, _stderr) = env.spawn(
        &["--project", project.to_str().unwrap(), "serve"],
        "is running",
    );
    let mut serve = Serving(serve);
    let origin = origin();
    let target = format!("http://{origin}");

    assert_eq!(text(&env, &["repeater", "list"]), "No repeater tab.\n");

    // A tab from a file, sent: the bytes exactly.
    let first = env.path("first.http");
    std::fs::write(&first, "GET /one HTTP/1.1\r\nHost: a.test\r\n\r\n").unwrap();
    let tab = env.json(&[
        "repeater",
        "new",
        "--target",
        &target,
        "--file",
        first.to_str().unwrap(),
    ]);
    assert_eq!(tab["name"], "GET /one");
    let id = tab["id"].as_u64().unwrap().to_string();
    let sent = env.json(&["repeater", "send", &id]);
    assert!(decode(&sent["sends"][0]["response"]).ends_with(b"GET /one HTTP/1.1"));
    let out = text(&env, &["repeater", "send", &id]);
    assert!(out.starts_with(&format!("# 200 {target} ")), "{out}");
    assert!(out.ends_with("GET /one HTTP/1.1"), "{out}");

    // Edit, then send again: the response goes to a file.
    let second = env.path("second.http");
    std::fs::write(&second, "GET /two HTTP/1.1\r\n\r\n").unwrap();
    text(
        &env,
        &["repeater", "edit", &id, "--file", second.to_str().unwrap()],
    );
    let raw = env.path("response.bin");
    let out = text(
        &env,
        &["repeater", "send", &id, "--raw-out", raw.to_str().unwrap()],
    );
    assert!(!out.contains("GET /two"), "written to the file only: {out}");
    assert!(std::fs::read(&raw).unwrap().ends_with(b"GET /two HTTP/1.1"));
    assert_eq!(
        text(&env, &["repeater", "show", &id, "--raw"]),
        "GET /two HTTP/1.1\r\n\r\n"
    );

    // Listed, renamed, and its history newest first.
    text(&env, &["repeater", "rename", &id, "second"]);
    let list = text(&env, &["repeater", "list"]);
    assert!(list.contains("second") && list.contains(&target), "{list}");
    let history = env.json(&["repeater", "history", &id]);
    let items = history["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["request_size"], 21);
    assert!(text(&env, &["repeater", "history", &id]).contains(" 200 "));

    // A target that refuses: recorded, and the send fails.
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed = format!("http://{}", free.local_addr().unwrap());
    drop(free);
    text(&env, &["repeater", "edit", &id, "--target", &closed]);
    let out = env.run(&["repeater", "send", &id]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("# failed: cannot connect"));
    assert_eq!(
        text(&env, &["repeater", "show", &id, "--raw"]),
        "GET /two HTTP/1.1\r\n\r\n",
        "a target change keeps the request"
    );

    // With helpers: described, and each send says which ones applied.
    let post = env.path("post.http");
    std::fs::write(&post, "POST /p HTTP/1.1\r\nContent-Length: 99\r\n\r\nhi").unwrap();
    let opened = text(
        &env,
        &[
            "repeater",
            "new",
            "--target",
            &target,
            "--file",
            post.to_str().unwrap(),
            "--update-content-length",
            "--follow-redirects",
            "always",
            "--reuse-connection",
        ],
    );
    assert!(opened.starts_with("Opened tab "), "{opened}");
    let helped = opened["Opened tab ".len()..]
        .split(':')
        .next()
        .unwrap()
        .to_owned();
    let shown = text(&env, &["repeater", "show", &helped]);
    assert!(
        shown.contains("(update content length, follow redirects, at most 10, reuse connection)"),
        "{shown}"
    );
    assert!(shown.ends_with("\r\n\r\nhi"), "{shown}");
    assert_eq!(
        text(&env, &["repeater", "history", &helped]),
        "Nothing sent.\n"
    );
    let out = text(&env, &["repeater", "send", &helped]);
    assert!(out.contains("(content_length_updated)"), "{out}");
    text(&env, &["repeater", "send", &helped]);
    let out = env.run(&["repeater", "history", &helped, "--limit", "1"]);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--before"),
        "{out:?}"
    );

    // From a recorded exchange: what was forwarded, to the same upstream.
    let started = env.json(&["proxy", "start", "--listen", "127.0.0.1:0"]);
    let proxy = started["proxy"]["listen"][0].as_str().unwrap().to_owned();
    let mut s = TcpStream::connect(&proxy).unwrap();
    s.write_all(format!("GET {target}/proxied HTTP/1.1\r\nConnection: close\r\n\r\n").as_bytes())
        .unwrap();
    s.read_to_end(&mut Vec::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let recorded = loop {
        let page = env.json(&["history", "list"]);
        if let Some(item) = page["items"].as_array().unwrap().first() {
            break item["id"].as_u64().unwrap().to_string();
        }
        assert!(Instant::now() < deadline, "nothing recorded");
        std::thread::sleep(Duration::from_millis(50));
    };
    let from = env.json(&["repeater", "new", "--from-history", &recorded]);
    let from_id = from["id"].as_u64().unwrap().to_string();
    let out = text(&env, &["repeater", "send", &from_id]);
    assert!(out.ends_with("GET /proxied HTTP/1.1"), "{out}");

    // Closed: gone, with its history.
    text(&env, &["repeater", "close", &id]);
    refused(&env, &["repeater", "show", &id], "no repeater tab");
    refused(
        &env,
        &["repeater", "new", "--file", first.to_str().unwrap()],
        "--target",
    );
    refused(
        &env,
        &["repeater", "new", "--target", &format!("{target}/x")],
        "the path is in the request",
    );

    assert!(env.run(&["instance", "stop"]).status.success());
    assert!(wait_exit(&mut serve.0).success());
}

#[test]
fn send_needs_no_instance() {
    let env = Env::new();
    let origin = origin();
    let mut child = env
        .command()
        .args(["send", "--target", &format!("http://{origin}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"POST /once HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("# 200 "), "{stdout}");
    assert!(stdout.ends_with("POST /once HTTP/1.1"), "{stdout}");

    let empty = env.path("empty.http");
    std::fs::write(&empty, "").unwrap();
    let out = env.run(&[
        "send",
        "--target",
        &format!("http://{origin}"),
        "--file",
        empty.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("the request is empty"));
}
