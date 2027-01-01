//! Spawn the actual worker against a bounded HTTP feed and real session files.
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    process::{Child, Command},
    time::{Duration, Instant},
};
use telos_agent::{EventKind, EventLog};
use telos_core::memory::{events::MemoryUseEvent, *};

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn launch(dir: &Path) -> Process {
    Process(
        Command::new(env!("CARGO_BIN_EXE_telos-memory-worker"))
            .arg(dir)
            .spawn()
            .unwrap(),
    )
}
fn stopped(p: &mut Process) {
    let start = Instant::now();
    loop {
        if let Some(status) = p.0.try_wait().unwrap() {
            assert!(!status.success());
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[test]
fn durable_claim_after_replay_and_revocation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let ms = MemoryStore::new(dir.join("memory.jsonl"));
    let writer = WritePath::agent("s", "rcpt");
    let fact = ms
        .add(
            &writer,
            NewMemory::fact(Scope::Global, "one"),
            LabeledWall::from_system(1),
        )
        .unwrap();
    let next = ms
        .supersede(&fact, &writer, "two", vec![], LabeledWall::from_system(2))
        .unwrap();
    let path = dir.join("events.jsonl");
    let mut log = EventLog::create(&path).unwrap();
    let e = log
        .append(EventKind::MemoryUse(Box::new(MemoryUseEvent {
            session: "s".into(),
            query: "q".into(),
            memory_ids: vec![fact.memory_id.clone()],
            tokens: None,
            block_id: None,
            price: None,
        })))
        .unwrap();
    drop(log);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let grant = |session: &str, recalls: Vec<u64>| {
        let g = serde_json::json!({"session":session,"workspace":"w","address":listener.local_addr().unwrap().to_string(),"scopes":["global"],"recalls":recalls});
        fs::write(dir.join("grant.json"), g.to_string()).unwrap();
    };
    let deliver = |i: u64, id: &str| {
        let start = Instant::now();
        let mut conn = loop {
            match listener.accept() {
                Ok((c, _)) => break c,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(start.elapsed() < Duration::from_secs(20));
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("{e}"),
            }
        };
        conn.set_nonblocking(false).unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut req = Vec::new();
        while !req.ends_with(b"\r\n\r\n") {
            let mut b = [0; 1024];
            let n = conn.read(&mut b).unwrap();
            assert!(n > 0 && req.len() < 16384);
            req.extend_from_slice(&b[..n]);
        }
        let stream = telos_agent::eventlog::MemoryDependencies::new("w", "s")
            .unwrap()
            .memory_stream();
        assert!(String::from_utf8(req)
            .unwrap()
            .contains(&format!("stream={stream}&since={i}&")));
        if i == 1 {
            grant("s", vec![e.seq]);
        }
        if i == 2 {
            grant("revoked", vec![]);
        }
        let b =
            serde_json::json!({"rev":i+1,"id":id,"stream":stream,"data":i.to_string()}).to_string();
        write!(
            conn,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            b.len(),
            b
        )
        .unwrap();
    };
    grant("s", vec![]);
    let mut child = launch(dir);
    deliver(0, &fact.memory_id);
    deliver(1, &next.memory_id);
    deliver(2, &next.memory_id);
    stopped(&mut child);
    let p = dir.join("dependencies.drisl");
    let mut block = fs::read(&p).unwrap();
    assert_eq!(u64::from_le_bytes(block[..8].try_into().unwrap()), 2);
    grant("s", vec![e.seq]);
    let mut child = launch(dir);
    deliver(2, &next.memory_id);
    stopped(&mut child);
    assert_eq!(fs::read(&p).unwrap(), block);
    let log = EventLog::open(&path).unwrap();
    assert_eq!(
        log.events()
            .iter()
            .filter(|e| matches!(e.kind, EventKind::InboxClaimed(_)))
            .count(),
        1
    );
    drop(log);
    *block.last_mut().unwrap() ^= 1;
    fs::write(&p, block).unwrap();
    grant("s", vec![e.seq]);
    stopped(&mut launch(dir));
}
