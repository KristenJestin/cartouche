//! A local server that stands for GitHub's releases.
#![allow(dead_code, reason = "each program of tests uses a part of it")]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

/// Answers what it is told to, and remembers what it was asked, head included.
#[derive(Clone)]
pub struct Server {
    pub address: String,
    pages: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    pub asked: Arc<Mutex<Vec<String>>>,
    /// Held by a test, no answer leaves.
    pub gate: Arc<Mutex<()>>,
    /// The time between two pieces of an answer: none by default.
    pub pause: Arc<Mutex<Duration>>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            address: format!("http://{}", listener.local_addr().unwrap()),
            pages: Arc::default(),
            asked: Arc::default(),
            gate: Arc::default(),
            pause: Arc::default(),
        };
        let shared = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let head: Vec<String> = lines
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let path = head[0].split(' ').nth(1).unwrap().to_owned();
                shared.asked.lock().unwrap().push(head.join("\n"));
                drop(shared.gate.lock());
                let page = shared.pages.lock().unwrap().get(&path).cloned();
                let status = if page.is_some() {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let body = page.unwrap_or_default();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let pause = *shared.pause.lock().unwrap();
                if pause.is_zero() {
                    let _ = stream.write_all(&body);
                    continue;
                }
                for piece in body.chunks(4) {
                    let _ = stream.write_all(piece);
                    thread::sleep(pause);
                }
            }
        });
        server
    }

    pub fn serve(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.pages.lock().unwrap().insert(path.into(), body.into());
    }

    /// Publishes these tags, each with this file, whose name ends with `suffix`.
    pub fn publish(&self, tags: &[&str], suffix: &str, file: &[u8]) {
        let sum = format!("{:x}", Sha256::digest(file));
        self.publish_with(tags, suffix, file, &format!("\"sha256:{sum}\""));
    }

    pub fn publish_with(&self, tags: &[&str], suffix: &str, file: &[u8], digest: &str) {
        let releases: Vec<String> = tags
            .iter()
            .map(|tag| {
                let name = format!("cartouche-{}{suffix}", tag.trim_start_matches('v'));
                format!(
                    r#"{{"tag_name":"{tag}","draft":false,"assets":[{{"name":"{name}","size":{},"digest":{digest},"browser_download_url":"{}/{tag}{suffix}"}}]}}"#,
                    file.len(),
                    self.address
                )
            })
            .collect();
        self.serve("/releases", format!("[{}]", releases.join(",")));
    }

    pub fn asked(&self, path: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        let start = format!("GET {path} ");
        asked.iter().filter(|head| head.starts_with(&start)).count()
    }
}

pub fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "no {what}");
        thread::sleep(Duration::from_millis(5));
    }
}
