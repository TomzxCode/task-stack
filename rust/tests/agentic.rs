use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};
use task_stack::agentic::AgenticClient;
use task_stack::backend::{AgenticBackend, InsertPosition, StackBackend};

#[derive(Clone, Debug)]
struct Recorded {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

struct MockResponse {
    status: u16,
    body: String,
}

impl MockResponse {
    fn json(status: u16, value: Value) -> Self {
        MockResponse {
            status,
            body: value.to_string(),
        }
    }
    fn empty(status: u16) -> Self {
        MockResponse {
            status,
            body: String::new(),
        }
    }
}

struct MockServer {
    url: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn start(
        handler: impl Fn(&Recorded) -> MockResponse + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let reqs = Arc::clone(&requests);
        let stop_thread = Arc::clone(&stop);
        let handler = Arc::new(handler);
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        if let Some(recorded) = read_request(&mut stream) {
                            reqs.lock().unwrap().push(recorded.clone());
                            let response = handler(&recorded);
                            let reason = if response.status == 200 {
                                "OK"
                            } else if response.status == 201 {
                                "Created"
                            } else if response.status == 204 {
                                "No Content"
                            } else {
                                "Error"
                            };
                            let body = response.body;
                            let head = format!(
                                "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",
                                response.status,
                                reason,
                                body.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(body.as_bytes());
                            let _ = stream.flush();
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        MockServer {
            url: format!("http://{addr}"),
            requests,
            stop,
            handle: Some(handle),
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..n]);
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&data[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while data.len() < header_end + content_length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..n]);
    }
    let body = String::from_utf8_lossy(&data[header_end..header_end + content_length])
        .to_string();
    Some(Recorded {
        method,
        path,
        headers,
        body,
    })
}

fn entry_json(id: &str, title: &str, current: bool) -> Value {
    json!({
        "id": id,
        "task_id": format!("task-{id}"),
        "task": {
            "id": format!("task-{id}"),
            "title": title,
            "description": format!("notes for {title}"),
        },
        "position": 0,
        "is_current": current,
        "created_at": "2026-05-01T10:00:00+00:00",
        "deleted_at": null,
        "started_at": "2026-05-01T10:00:00+00:00",
        "last_current": "2026-05-01T10:05:00+00:00",
        "duration": 300.0,
        "execution_count": 2
    })
}

#[test]
fn client_sends_expected_requests_headers_and_parses_entries() {
    let server = MockServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/stack") => MockResponse::json(
            200,
            json!([entry_json("e1", "One", true), entry_json("e2", "Two", false)]),
        ),
        ("GET", "/api/stack/current") => MockResponse::json(200, entry_json("e1", "One", true)),
        ("POST", "/api/stack") => MockResponse::json(201, json!([entry_json("e1", "One", true)])),
        ("POST", "/api/stack/pop") => MockResponse::json(200, json!([])),
        ("POST", "/api/stack/reorder") => MockResponse::json(200, json!([entry_json("e2", "Two", true)])),
        ("POST", "/api/stack/e1/promote") => MockResponse::json(200, json!([entry_json("e1", "One", true)])),
        ("PATCH", "/api/stack/e1") => MockResponse::json(200, json!([entry_json("e1", "One", true)])),
        ("DELETE", "/api/stack/e1") => MockResponse::empty(204),
        _ => MockResponse::json(404, json!({"detail": "not found"})),
    });

    let client = AgenticClient::with_token(&server.url, Some("secret-token")).unwrap();
    assert_eq!(client.list_stack().unwrap().len(), 2);
    assert_eq!(client.current().unwrap().unwrap().id, "e1");
    assert_eq!(client.push("Three", "next", "").unwrap().len(), 1);
    assert_eq!(client.pop_stack().unwrap().len(), 0);
    assert_eq!(client.reorder("e2", 0).unwrap().len(), 1);
    assert_eq!(client.promote("e1").unwrap().len(), 1);
    assert_eq!(client.update_entry("e1", Some("New"), Some("Notes")).unwrap().len(), 1);
    client.remove("e1").unwrap();

    let requests = server.requests();
    assert_eq!(requests.len(), 8);
    for req in &requests {
        assert_eq!(req.headers.get("x-agentic-client").map(String::as_str), Some("cli"));
        assert_eq!(req.headers.get("x-agentic-actor").map(String::as_str), Some("human"));
        assert_eq!(
            req.headers.get("authorization").map(String::as_str),
            Some("Bearer secret-token")
        );
    }
    let push = &requests[2];
    let push_body: Value = serde_json::from_str(&push.body).unwrap();
    assert_eq!(push_body["title"], "Three");
    assert_eq!(push_body["position"], "next");
    let reorder = &requests[4];
    let reorder_body: Value = serde_json::from_str(&reorder.body).unwrap();
    assert_eq!(reorder_body["entry_id"], "e2");
    assert_eq!(reorder_body["position"], 0);
    let patch = &requests[6];
    let patch_body: Value = serde_json::from_str(&patch.body).unwrap();
    assert_eq!(patch_body["title"], "New");
    assert_eq!(patch_body["description"], "Notes");
}

#[test]
fn backend_maps_entries_and_routes_mutations_by_entry_id() {
    let server = MockServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/stack") => MockResponse::json(
            200,
            json!([entry_json("e1", "One", true), entry_json("e2", "Two", false)]),
        ),
        ("POST", "/api/stack") => {
            let body: Value = serde_json::from_str(&req.body).unwrap();
            assert_eq!(body["position"], "last");
            MockResponse::json(
                201,
                json!([
                    entry_json("e1", "One", true),
                    entry_json("e2", "Two", false),
                    entry_json("e3", "Three", false)
                ]),
            )
        }
        ("POST", "/api/stack/reorder") => {
            let body: Value = serde_json::from_str(&req.body).unwrap();
            assert_eq!(body["entry_id"], "e2");
            assert_eq!(body["position"], 0);
            MockResponse::json(
                200,
                json!([entry_json("e2", "Two", true), entry_json("e1", "One", false)]),
            )
        }
        ("POST", path) if path.ends_with("/promote") => MockResponse::json(
            200,
            json!([entry_json("e1", "One", true), entry_json("e2", "Two", false)]),
        ),
        ("PATCH", _) => {
            let body: Value = serde_json::from_str(&req.body).unwrap();
            assert!(
                body.get("title") == Some(&json!("Renamed"))
                    || body.get("description") == Some(&json!("A note"))
            );
            MockResponse::json(
                200,
                json!([entry_json("e1", "One", true), entry_json("e2", "Two", false)]),
            )
        }
        ("DELETE", _) => MockResponse::empty(204),
        ("POST", "/api/stack/pop") => {
            MockResponse::json(200, json!([entry_json("e2", "Two", true)]))
        }
        _ => MockResponse::json(404, json!({"detail": "not found"})),
    });

    let client = AgenticClient::with_token(&server.url, None).unwrap();
    let backend = AgenticBackend::new(client);
    let tasks = backend.load();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].text, "One");
    assert_eq!(tasks[0].description, "notes for One");
    assert_eq!(tasks[0].execution_count(), 2);
    assert_eq!(tasks[0].duration(), 300.0);
    assert_eq!(tasks[0].backend_id(), Some("e1"));

    let tasks = backend.push("Three", InsertPosition::Last);
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[2].text, "Three");

    let tasks = backend.reorder(1, 0);
    assert_eq!(tasks[0].text, "Two");
    assert_eq!(tasks[1].text, "One");

    let tasks = backend.promote(0);
    assert_eq!(tasks[0].text, "One");

    let _ = backend.update_text(0, "Renamed");
    let _ = backend.update_description(0, "A note");
    let _ = backend.remove_many(&HashSet::from([1]));
    let tasks = backend.pop();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].text, "Two");
}

#[test]
fn backend_reorder_group_moves_block_with_successive_reorders() {
    let server = MockServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/stack") => MockResponse::json(
            200,
            json!([
                entry_json("e1", "A", true),
                entry_json("e2", "B", false),
                entry_json("e3", "C", false)
            ]),
        ),
        ("POST", "/api/stack/reorder") => MockResponse::json(
            200,
            json!([
                entry_json("e2", "B", true),
                entry_json("e1", "A", false),
                entry_json("e3", "C", false)
            ]),
        ),
        _ => MockResponse::json(404, json!({"detail": "not found"})),
    });
    let client = AgenticClient::with_token(&server.url, None).unwrap();
    let backend = AgenticBackend::new(client);
    backend.load();
    let (tasks, map) = backend.reorder_group(&HashSet::from([1]), 1, 0);
    assert_eq!(tasks.len(), 3);
    assert_eq!(map.get(&1), Some(&0));
    let requests = server.requests();
    let reorder = requests.iter().find(|r| r.path == "/api/stack/reorder").unwrap();
    let body: Value = serde_json::from_str(&reorder.body).unwrap();
    assert_eq!(body["entry_id"], "e2");
    assert_eq!(body["position"], 0);
}

#[test]
fn client_streams_snapshots_from_sse_response() {
    let server = MockServer::start(|req| {
        if req.path == "/api/stack/stream" {
            let body = format!(
                ": ping\n\nevent: message\ndata: {}\n\nevent: message\ndata: []\n\n",
                json!([entry_json("e1", "One", true)])
            );
            MockResponse { status: 200, body }
        } else {
            MockResponse::json(404, json!({"detail": "not found"}))
        }
    });
    let client = AgenticClient::with_token(&server.url, None).unwrap();
    let mut snapshots: Vec<Vec<String>> = Vec::new();
    client
        .stream_stack(|entries| {
            snapshots.push(entries.into_iter().map(|entry| entry.id).collect());
        })
        .unwrap();
    assert_eq!(snapshots, vec![vec!["e1".to_string()], Vec::<String>::new()]);
}
