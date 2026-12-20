//! A small, strict HTTP/1.1 front end on `std::net` (one request per
//! connection). It is not a general web server: it accepts exactly the shapes
//! the bridge needs and refuses everything else with a fixed body, so a caller
//! cannot smuggle a second request, an unbounded body or a duplicated header.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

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
        Self {
            max_body_bytes: 256 * 1024,
            request_deadline: Duration::from_secs(20),
            max_connections: 64,
        }
    }
}

/// One request, borrowed for the duration of the call.
pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    /// Lower-case header names, in arrival order.
    pub headers: &'a [(String, String)],
    pub body: &'a [u8],
}

impl Request<'_> {
    /// The first value of a header (there is never a duplicate: refused earlier).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

impl Reply {
    #[must_use]
    pub fn json(status: u16, body: impl Into<String>) -> Self {
        Self { status, body: body.into() }
    }
}

/// What the HTTP layer calls.
pub trait Endpoint: Send + Sync {
    fn handle(&self, request: Request<'_>) -> Reply;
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

fn generic(status: u16) -> String {
    let kind = match status {
        400 => "bad_request",
        401 => "unauthorized",
        404 => "not_found",
        405 => "method_not_allowed",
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

fn write_reply<S: Write>(stream: &mut S, status: u16, body: &str) {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

struct Parsed {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

/// Read one request or answer `Err(status)`.
fn read_request<S: Read>(stream: &mut S, max_body: usize) -> Result<Parsed, u16> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD_BYTES {
            return Err(431);
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(400),
            Ok(n) => buf.extend_from_slice(chunk.get(..n).unwrap_or(&[])),
            Err(_) => return Err(408),
        }
    };
    let (head_bytes, rest) = buf.split_at(end);
    let mut body = rest.get(4..).unwrap_or(&[]).to_vec();
    let head = std::str::from_utf8(head_bytes).map_err(|_| 400u16)?;
    if !head.is_ascii() || head.contains('\0') {
        return Err(400);
    }
    let mut lines = head.split("\r\n");
    let first = lines.next().ok_or(400u16)?;
    let mut parts = first.split(' ');
    let (method, path, version) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(m), Some(p), Some(v), None) => (m, p, v),
        _ => return Err(400),
    };
    if method.is_empty() || !path.starts_with('/') || version != "HTTP/1.1" {
        return Err(400);
    }
    if !matches!(method, "GET" | "POST" | "DELETE" | "PUT" | "HEAD") {
        return Err(405);
    }
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(400); // obs-fold
        }
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        let name = name.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Err(400);
        }
        let value = value.trim().to_string();
        if headers.iter().any(|(n, _)| *n == name) {
            // Content-Length and Authorization are the smuggling / auth-confusion
            // pair; every duplicate is refused rather than resolved.
            return Err(400);
        }
        headers.push((name, value));
    }
    let get = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
    if get("transfer-encoding").is_some() {
        return Err(501);
    }
    if get("expect").is_some() {
        return Err(417);
    }
    let length = match get("content-length") {
        Some(v) => {
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                return Err(400);
            }
            v.parse::<usize>().map_err(|_| 400u16)?
        }
        None if method == "POST" => return Err(411),
        None => 0,
    };
    if length > max_body {
        return Err(413);
    }
    while body.len() < length {
        match stream.read(&mut chunk) {
            Ok(0) => return Err(400),
            Ok(n) => body.extend_from_slice(chunk.get(..n).unwrap_or(&[])),
            Err(_) => return Err(408),
        }
    }
    body.truncate(length);
    Ok(Parsed {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body,
    })
}

fn serve_connection<S: Read + Write>(mut stream: S, endpoint: &dyn Endpoint, max_body: usize) {
    match read_request(&mut stream, max_body) {
        Ok(p) => {
            let reply = endpoint.handle(Request {
                method: &p.method,
                path: &p.path,
                headers: &p.headers,
                body: &p.body,
            });
            write_reply(&mut stream, reply.status, &reply.body);
        }
        Err(status) => write_reply(&mut stream, status, &generic(status)),
    }
}

/// A running listener.
pub struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Ask the accept loop to stop and wait for it.
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    /// Block for the accept loop (it runs until [`Server::shutdown`]).
    pub fn wait(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.shutdown();
        }
    }
}

/// Bind and serve in a background accept loop.
///
/// `tls` is `Some` for HTTPS (the handshake happens on the first read of the
/// connection). A plaintext listener is the caller's explicit choice; the
/// binary only allows it on a loopback address.
///
/// # Errors
/// The listener's error.
pub fn serve(
    listener: TcpListener,
    endpoint: Arc<dyn Endpoint>,
    tls: Option<Arc<rustls::ServerConfig>>,
    limits: Limits,
) -> std::io::Result<Server> {
    let addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let in_flight = Arc::new(AtomicUsize::new(0));
    let thread = std::thread::spawn(move || {
        while !flag.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    if in_flight.fetch_add(1, Ordering::SeqCst) >= limits.max_connections {
                        in_flight.fetch_sub(1, Ordering::SeqCst);
                        let mut s = stream;
                        write_reply(&mut s, 503, &generic(503));
                        continue;
                    }
                    let endpoint = Arc::clone(&endpoint);
                    let tls = tls.clone();
                    let count = Arc::clone(&in_flight);
                    let max_body = limits.max_body_bytes;
                    let deadline = limits.request_deadline;
                    std::thread::spawn(move || {
                        let _ = stream.set_read_timeout(Some(deadline));
                        let _ = stream.set_write_timeout(Some(deadline));
                        match tls {
                            Some(config) => match rustls::ServerConnection::new(config) {
                                Ok(conn) => {
                                    let stream = rustls::StreamOwned::new(conn, stream);
                                    serve_connection(stream, &*endpoint, max_body);
                                }
                                Err(_) => {
                                    let mut s = stream;
                                    write_reply(&mut s, 500, &generic(500));
                                }
                            },
                            None => serve_connection(stream, &*endpoint, max_body),
                        }
                        count.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    });
    Ok(Server { addr, stop, thread: Some(thread) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    struct Echo;
    impl Endpoint for Echo {
        fn handle(&self, r: Request<'_>) -> Reply {
            Reply::json(
                200,
                format!(
                    "{{\"method\":\"{}\",\"path\":\"{}\",\"auth\":\"{}\",\"len\":{}}}",
                    r.method,
                    r.path,
                    r.header("authorization").unwrap_or(""),
                    r.body.len()
                ),
            )
        }
    }

    fn server() -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        serve(l, Arc::new(Echo), None, Limits::default()).unwrap()
    }

    fn raw(addr: SocketAddr, request: &[u8]) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(request).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn a_plain_post_round_trips() {
        let srv = server();
        let out = raw(
            srv.addr(),
            b"POST /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer abc\r\nContent-Length: 7\r\n\r\n{\"a\":1}",
        );
        assert!(out.starts_with("HTTP/1.1 200 OK\r\n"), "{out}");
        assert!(out.contains("\"method\":\"POST\""), "{out}");
        assert!(out.contains("\"auth\":\"Bearer abc\""), "{out}");
        assert!(out.contains("\"len\":7"), "{out}");
    }

    #[test]
    fn framing_is_strict() {
        let srv = server();
        let a = srv.addr();
        // no Content-Length on a POST
        assert!(raw(a, b"POST /mcp HTTP/1.1\r\nHost: x\r\n\r\n").starts_with("HTTP/1.1 411"));
        // chunked
        assert!(raw(
            a,
            b"POST /mcp HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n"
        )
        .starts_with("HTTP/1.1 501"));
        // duplicate Authorization
        assert!(raw(
            a,
            b"POST /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: a\r\nAuthorization: b\r\nContent-Length: 0\r\n\r\n"
        )
        .starts_with("HTTP/1.1 400"));
        // obs-fold
        assert!(raw(
            a,
            b"POST /mcp HTTP/1.1\r\nHost: x\r\nX: a\r\n b\r\nContent-Length: 0\r\n\r\n"
        )
        .starts_with("HTTP/1.1 400"));
        // non-digit length
        assert!(raw(
            a,
            b"POST /mcp HTTP/1.1\r\nHost: x\r\nContent-Length: 1x\r\n\r\n"
        )
        .starts_with("HTTP/1.1 400"));
        // HTTP/1.0
        assert!(raw(a, b"GET / HTTP/1.0\r\n\r\n").starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn an_oversized_body_is_refused_before_it_is_read() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut srv = serve(
            l,
            Arc::new(Echo),
            None,
            Limits { max_body_bytes: 16, ..Limits::default() },
        )
        .unwrap();
        let out = raw(
            srv.addr(),
            b"POST /mcp HTTP/1.1\r\nHost: x\r\nContent-Length: 17\r\n\r\n",
        );
        assert!(out.starts_with("HTTP/1.1 413"), "{out}");
        srv.shutdown();
    }
}
