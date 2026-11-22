//! A small, strict HTTP/1.1 front end for [`GateService`] on `std::net`.
//!
//! One request per connection (`Connection: close`). Limits: head 8 KiB, body `max_body_bytes`,
//! one deadline for the whole request, `max_connections` in flight (the next gets `503`).
//! Refused: duplicate `Content-Length` or `Authorization`, non-digit lengths, obs-fold, a header
//! line without a colon, `Transfer-Encoding` (`501`: no chunked bodies, a smuggling class removed
//! rather than parsed), `Expect` (`417`), a `POST` without `Content-Length` (`411`). Error bodies
//! are fixed JSON; nothing from the request is echoed.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::service::GateService;

const MAX_HEAD_BYTES: usize = 8 * 1024;

/// Server limits.
#[derive(Debug, Clone)]
pub struct Limits {
    pub max_body_bytes: usize,
    pub request_deadline: Duration,
    pub max_connections: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_body_bytes: 64 * 1024,
            request_deadline: Duration::from_secs(5),
            max_connections: 64,
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Content Too Large",
        417 => "Expectation Failed",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

fn generic(status: u16) -> String {
    let kind = match status {
        400 => "bad_request",
        408 => "timeout",
        411 => "length_required",
        413 => "too_large",
        417 => "expectation_failed",
        431 => "headers_too_large",
        501 => "not_implemented",
        503 => "busy",
        _ => "error",
    };
    format!("{{\"error\":\"{kind}\"}}")
}

struct Head {
    method: String,
    path: String,
    authorization: Option<String>,
    content_length: Option<usize>,
    leftover: Vec<u8>,
}

/// Read and check the request head. `Err(status)` is the answer to send.
fn read_head(stream: &mut TcpStream, deadline: Instant, max_body: usize) -> Result<Head, u16> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD_BYTES {
            return Err(431);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(408);
        }
        let _ = stream.set_read_timeout(Some(left));
        match stream.read(&mut chunk) {
            Ok(0) => return Err(400),
            Ok(n) => buf.extend_from_slice(chunk.get(..n).unwrap_or(&[])),
            Err(_) => return Err(408),
        }
    };
    let (head_bytes, rest) = buf.split_at(end);
    let leftover = rest.get(4..).unwrap_or(&[]).to_vec();
    let head = std::str::from_utf8(head_bytes).map_err(|_| 400u16)?;
    if !head.is_ascii()
        || head.contains('\0')
        || head.contains('\n') && head.replace("\r\n", "").contains('\n')
    {
        return Err(400);
    }
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or(400u16)?;
    let mut parts = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(400);
    };
    if version != "HTTP/1.1" || method.is_empty() || !target.starts_with('/') {
        return Err(400);
    }
    let path = target.split('?').next().unwrap_or("").to_string();
    let (mut authorization, mut content_length) = (None, None);
    for line in lines {
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(400); // obs-fold
        }
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        if name.is_empty() || name.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(400);
        }
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => {
                if content_length.is_some()
                    || value.is_empty()
                    || !value.chars().all(|c| c.is_ascii_digit())
                {
                    return Err(400);
                }
                let n: usize = value.parse().map_err(|_| 413u16)?;
                if n > max_body {
                    return Err(413);
                }
                content_length = Some(n);
            }
            "authorization" => {
                if authorization.is_some() {
                    return Err(400);
                }
                authorization = Some(value.to_string());
            }
            "transfer-encoding" => return Err(501),
            "expect" => return Err(417),
            _ => {}
        }
    }
    Ok(Head {
        method: method.to_string(),
        path,
        authorization,
        content_length,
        leftover,
    })
}

fn handle_connection(mut stream: TcpStream, service: &GateService, limits: &Limits) {
    let deadline = Instant::now() + limits.request_deadline;
    let _ = stream.set_write_timeout(Some(limits.request_deadline));
    let head = match read_head(&mut stream, deadline, limits.max_body_bytes) {
        Ok(h) => h,
        Err(status) => return respond(&mut stream, status, &generic(status)),
    };
    let mut body = Vec::new();
    match (head.method.as_str(), head.content_length) {
        ("POST", None) => return respond(&mut stream, 411, &generic(411)),
        (_, Some(n)) if n > 0 => {
            body = head.leftover.iter().take(n).copied().collect();
            while body.len() < n {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return respond(&mut stream, 408, &generic(408));
                }
                let _ = stream.set_read_timeout(Some(left));
                let mut chunk = vec![0u8; (n - body.len()).min(8192)];
                match stream.read(&mut chunk) {
                    Ok(0) => return respond(&mut stream, 400, &generic(400)),
                    Ok(k) => body.extend_from_slice(chunk.get(..k).unwrap_or(&[])),
                    Err(_) => return respond(&mut stream, 408, &generic(408)),
                }
            }
        }
        _ => {}
    }
    let reply = service.handle(
        &head.method,
        &head.path,
        head.authorization.as_deref(),
        &body,
    );
    respond(&mut stream, reply.status, &reply.body);
}

/// A running server; dropping it stops it.
pub struct RunningServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl RunningServer {
    /// The bound address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
    /// Block until the accept loop ends (it only ends on [`RunningServer::shutdown`] or a listener failure).
    pub fn wait(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
    /// Ask the accept loop to stop and wait for it.
    pub fn shutdown(mut self) {
        self.stop_now();
    }
    fn stop_now(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr); // unblock accept()
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.stop_now();
    }
}

/// Serve `service` on an already-bound listener, in a background thread.
pub fn start(
    listener: TcpListener,
    service: Arc<GateService>,
    limits: Limits,
) -> std::io::Result<RunningServer> {
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let stop2 = stop.clone();
    let handle = std::thread::Builder::new()
        .name("telos-gate-accept".into())
        .spawn(move || {
            for conn in listener.incoming() {
                if stop2.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = conn else { continue };
                if in_flight.fetch_add(1, Ordering::SeqCst) >= limits.max_connections {
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    respond(&mut stream, 503, &generic(503));
                    continue;
                }
                let (svc, lim, counter) = (service.clone(), limits.clone(), in_flight.clone());
                let spawned = std::thread::Builder::new()
                    .name("telos-gate-conn".into())
                    .spawn(move || {
                        handle_connection(stream, &svc, &lim);
                        counter.fetch_sub(1, Ordering::SeqCst);
                    });
                if spawned.is_err() {
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                }
            }
        })?;
    Ok(RunningServer {
        addr,
        stop,
        handle: Some(handle),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::tests::{service, MemStore, TestDecider, TOKEN};
    use crate::wire::tests_support::FIXTURE_REQUEST;

    fn server_with(limits: Limits) -> (RunningServer, Arc<MemStore>) {
        let store = Arc::new(MemStore::default());
        let svc = Arc::new(service(TestDecider::new(), store.clone()));
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        (start(l, svc, limits).unwrap(), store)
    }

    fn raw(addr: SocketAddr, request: &[u8]) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(request).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        let text = String::from_utf8_lossy(&out).into_owned();
        let status = text
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
        (status, body)
    }

    fn post(path: &str, token: Option<&str>, body: &str) -> Vec<u8> {
        let auth = token
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        format!("POST {path} HTTP/1.1\r\nHost: x\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len())
            .into_bytes()
    }

    #[test]
    fn a_real_allow_over_a_socket_leaves_a_receipt() {
        let (srv, store) = server_with(Limits::default());
        let (status, body) = raw(srv.addr(), &post("/v1/gate", Some(TOKEN), FIXTURE_REQUEST));
        assert_eq!(status, 200, "{body}");
        assert!(
            body.contains("\"decision\":\"allow\"") && body.contains("\"hash\":\"0xfeed\""),
            "{body}"
        );
        assert_eq!(store.items.lock().unwrap().len(), 1);
    }

    #[test]
    fn healthz_needs_no_token_and_unknown_routes_are_404() {
        let (srv, _) = server_with(Limits::default());
        assert_eq!(
            raw(srv.addr(), b"GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n"),
            (200, r#"{"status":"ok"}"#.to_string())
        );
        assert_eq!(
            raw(srv.addr(), b"GET /nope HTTP/1.1\r\nHost: x\r\n\r\n").0,
            404
        );
        assert_eq!(
            raw(srv.addr(), b"GET /v1/gate HTTP/1.1\r\nHost: x\r\n\r\n").0,
            405
        );
    }

    #[test]
    fn missing_or_wrong_credentials_are_401_with_a_fixed_body() {
        let (srv, store) = server_with(Limits::default());
        assert_eq!(
            raw(srv.addr(), &post("/v1/gate", None, FIXTURE_REQUEST)),
            (401, r#"{"error":"unauthorized"}"#.into())
        );
        assert_eq!(
            raw(
                srv.addr(),
                &post(
                    "/v1/gate",
                    Some("not-the-token-at-all-0000"),
                    FIXTURE_REQUEST
                )
            )
            .0,
            401
        );
        assert!(store.items.lock().unwrap().is_empty());
    }

    #[test]
    fn oversize_bodies_are_413_before_any_body_byte_is_read() {
        let (srv, _) = server_with(Limits {
            max_body_bytes: 100,
            ..Limits::default()
        });
        let head = format!("POST /v1/gate HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 101\r\n\r\n");
        assert_eq!(raw(srv.addr(), head.as_bytes()).0, 413);
        let huge = "POST /v1/gate HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n";
        assert_eq!(raw(srv.addr(), huge.as_bytes()).0, 413);
    }

    #[test]
    fn smuggling_shaped_requests_are_refused() {
        let (srv, store) = server_with(Limits::default());
        let t = |extra: &str| {
            format!("POST /v1/gate HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {TOKEN}\r\n{extra}Content-Length: 2\r\n\r\n{{}}").into_bytes()
        };
        assert_eq!(raw(srv.addr(), &t("Transfer-Encoding: chunked\r\n")).0, 501);
        assert_eq!(
            raw(srv.addr(), &t("Content-Length: 2\r\n")).0,
            400,
            "duplicate length"
        );
        assert_eq!(
            raw(srv.addr(), &t("Authorization: Bearer x\r\n")).0,
            400,
            "duplicate authorization"
        );
        assert_eq!(raw(srv.addr(), &t("Expect: 100-continue\r\n")).0, 417);
        assert_eq!(
            raw(srv.addr(), &t(" folded: header\r\n")).0,
            400,
            "obs-fold"
        );
        assert_eq!(raw(srv.addr(), &t("no-colon-line\r\n")).0, 400);
        assert_eq!(
            raw(
                srv.addr(),
                b"POST /v1/gate HTTP/1.1\r\nContent-Length: +2\r\n\r\n{}"
            )
            .0,
            400
        );
        assert_eq!(raw(srv.addr(), b"POST /v1/gate HTTP/1.0\r\n\r\n").0, 400);
        assert_eq!(
            raw(srv.addr(), b"POST http://x/v1/gate HTTP/1.1\r\n\r\n").0,
            400
        );
        assert_eq!(raw(srv.addr(), b"garbage\r\n\r\n").0, 400);
        assert_eq!(
            raw(
                srv.addr(),
                &format!("POST /v1/gate HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n\r\n")
                    .into_bytes()
            )
            .0,
            411
        );
        assert!(store.items.lock().unwrap().is_empty());
    }

    #[test]
    fn headers_that_never_end_are_cut_at_the_cap() {
        let (srv, _) = server_with(Limits::default());
        let mut req = b"GET /healthz HTTP/1.1\r\n".to_vec();
        req.extend(std::iter::repeat_n(b'a', 20_000));
        assert_eq!(raw(srv.addr(), &req).0, 431);
    }

    #[test]
    fn a_slow_client_gets_408_on_the_deadline() {
        let (srv, _) = server_with(Limits {
            request_deadline: Duration::from_millis(300),
            ..Limits::default()
        });
        let mut s = TcpStream::connect(srv.addr()).unwrap();
        s.write_all(b"POST /v1/gate HTTP/1.1\r\nContent-Le")
            .unwrap();
        let t = Instant::now();
        let mut out = String::new();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let _ = s.read_to_string(&mut out);
        assert!(out.starts_with("HTTP/1.1 408"), "{out}");
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn the_connection_cap_answers_503() {
        let (srv, _) = server_with(Limits {
            max_connections: 1,
            request_deadline: Duration::from_secs(2),
            ..Limits::default()
        });
        let hog = TcpStream::connect(srv.addr()).unwrap(); // holds the only slot, sends nothing
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(raw(srv.addr(), b"GET /healthz HTTP/1.1\r\n\r\n").0, 503);
        drop(hog);
    }
}
