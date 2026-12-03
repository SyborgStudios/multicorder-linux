//! Lokaler Treffpunkt für Tests (wie `php -S` mit `website/src/api/guest.php` am Mac): dasselbe
//! Protokoll im Speicher, dazu die Gastseite aus `website/src`. Nur für `127.0.0.1`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Room {
    secret: String,
    host: String,
    offer: Option<String>,
    generation: u64,
    answer: Option<(String, String)>,
}

type Rooms = Arc<Mutex<HashMap<String, Room>>>;

fn reply(s: &mut TcpStream, status: u16, ctype: &str, body: &[u8]) {
    let text = match status {
        200 => "OK",
        204 => "No Content",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Bad Request",
    };
    let _ = write!(s, "HTTP/1.1 {status} {text}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    let _ = s.write_all(body);
}

fn json(s: &mut TcpStream, status: u16, v: serde_json::Value) {
    reply(s, status, "application/json; charset=utf-8", v.to_string().as_bytes());
}

fn random(n: usize) -> String {
    let chars = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
    (0..n).map(|_| chars[(uuid::Uuid::new_v4().as_u128() % chars.len() as u128) as usize] as char).collect()
}

fn handle(mut s: TcpStream, rooms: Rooms, site: PathBuf) {
    let mut r = BufReader::new(s.try_clone().unwrap());
    let mut line = String::new();
    if r.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
            break;
        }
        if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; len];
    let _ = r.read_exact(&mut body);
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let q: HashMap<String, String> = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), urldecode(v)))
        .collect();
    eprintln!("[Treffpunkt] {method} {path} {}", q.get("action").map(String::as_str).unwrap_or(""));
    if path == "/api/guest.php" {
        let data: serde_json::Value = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
        let mut rooms = rooms.lock().unwrap();
        let room = q.get("room").cloned().unwrap_or_default();
        let secret_ok = |r: &Room| q.get("secret").is_some_and(|s| *s == r.secret);
        match (method.as_str(), q.get("action").map(String::as_str).unwrap_or("")) {
            ("POST", "create") => {
                let id = random(12);
                let secret = random(24);
                rooms.insert(id.clone(), Room { secret: secret.clone(), host: data["host"].as_str().unwrap_or("").into(), offer: data["offer"].as_str().map(str::to_string), generation: 1, answer: None });
                json(&mut s, 200, serde_json::json!({ "room": id, "secret": secret }));
            }
            ("GET", "offer") => match rooms.get(&room) {
                Some(r) => json(&mut s, 200, serde_json::json!({ "offer": r.offer, "host": r.host, "generation": r.generation })),
                None => json(&mut s, 404, serde_json::json!({ "error": "no-room" })),
            },
            ("POST", "answer") => match rooms.get_mut(&room) {
                Some(r) if r.offer.is_some() && data["generation"].as_u64() == Some(r.generation) => {
                    r.answer = Some((data["answer"].as_str().unwrap_or("").into(), data["name"].as_str().unwrap_or("").into()));
                    r.offer = None;
                    json(&mut s, 200, serde_json::json!({ "ok": true }));
                }
                Some(_) => json(&mut s, 409, serde_json::json!({ "error": "taken" })),
                None => json(&mut s, 404, serde_json::json!({ "error": "no-room" })),
            },
            ("GET", "answer") => match rooms.get_mut(&room) {
                Some(r) if secret_ok(r) => match r.answer.take() {
                    Some((a, n)) => json(&mut s, 200, serde_json::json!({ "answer": a, "name": n })),
                    None => reply(&mut s, 204, "application/json", b""),
                },
                _ => json(&mut s, 404, serde_json::json!({ "error": "no-room" })),
            },
            ("POST", "renew") => match rooms.get_mut(&room) {
                Some(r) if secret_ok(r) => {
                    r.offer = data["offer"].as_str().map(str::to_string);
                    r.generation += 1;
                    json(&mut s, 200, serde_json::json!({ "ok": true }));
                }
                _ => json(&mut s, 404, serde_json::json!({ "error": "no-room" })),
            },
            ("POST", "close") => {
                rooms.remove(&room);
                json(&mut s, 200, serde_json::json!({ "ok": true }));
            }
            _ => json(&mut s, 400, serde_json::json!({ "error": "bad-request" })),
        }
        return;
    }
    let rel = if path.ends_with('/') { format!("{path}index.html") } else { path.to_string() };
    // Only what lies in the site's folder: a path with ".." would serve any file of this user
    if std::path::Path::new(rel.trim_start_matches('/')).components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
        json(&mut s, 404, serde_json::json!({ "error": "not-found" }));
        return;
    }
    let file = site.join(rel.trim_start_matches('/'));
    match std::fs::read(&file) {
        Ok(bytes) => {
            let ctype = match file.extension().and_then(|e| e.to_str()).unwrap_or("") {
                "html" => "text/html; charset=utf-8",
                "js" => "text/javascript; charset=utf-8",
                "css" => "text/css; charset=utf-8",
                "svg" => "image/svg+xml",
                "png" => "image/png",
                "jpg" => "image/jpeg",
                "json" => "application/json",
                _ => "application/octet-stream",
            };
            reply(&mut s, 200, ctype, &bytes);
        }
        Err(_) => reply(&mut s, 404, "text/plain", b"not found"),
    }
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Startet den Treffpunkt auf `127.0.0.1:port` im Hintergrund.
pub fn start(port: u16, site: PathBuf) {
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("Port belegt");
    let rooms: Rooms = Arc::default();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let (rooms, site) = (rooms.clone(), site.clone());
            std::thread::spawn(move || handle(s, rooms, site));
        }
    });
}

#[allow(dead_code)]
fn main() {
    // The guest page is part of the website, not of this repository
    let site = std::env::args().nth(1).or_else(|| std::env::var("MULTICORDER_SITE").ok()).map(PathBuf::from).expect("usage: meeting_point <folder with the guest page, …/website/src>");
    start(8090, site);
    println!("Treffpunkt auf http://127.0.0.1:8090");
    loop {
        std::thread::park();
    }
}
