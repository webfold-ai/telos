//! D12/D2: the wall-clock deadline and the transport-error classes, on the
//! adapter's real read path.
//!
//! Split out of `openai_compat.rs` (which sits at the 1200-line per-file cap,
//! `crates/intent-cli/src/tooling/gates.rs` `MAX_FILE_LINES`) so the wire
//! assembly and the cache-hint control keep their room. Every fixture here is a
//! localhost socket; nothing reaches the network.

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use crate::providers::credentials::ResolverOptIn;
    use crate::providers::openai_compat::{deadline_exceeded, OpenAiCompat, DEADLINE_EXCEEDED};
    use crate::providers::retry::{self, ProviderError};
    use crate::providers::{
        ChatProvider, EndpointCtx, ModelRef, RequestBound, TurnRequest, WireMessage,
    };

    /// XIAOMI_API_KEY is process-global; the HTTP tests serialize on it.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// W38 T1: a request that names its ceiling. There is no `Default` for
    /// [`RequestBound`], so a site that forgot the field would not compile.
    const BOUND: RequestBound = RequestBound {
        output_tokens: 8_192,
        reasoning_tokens: 4_096,
    };

    struct EnvCleanup(&'static str);
    impl Drop for EnvCleanup {
        fn drop(&mut self) {
            std::env::remove_var(self.0);
        }
    }

    /// Serve a chunked SSE response whose body DRIBBLES one byte at a time and
    /// does not finish for ~10 s, so the read can only be cut by an ABSOLUTE
    /// deadline: a per-read idle timeout would reset on every byte.
    fn serve_dribble() -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut stream = stream;
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                          Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            if stream.write_all(header.as_bytes()).is_err() {
                return;
            }
            let _ = stream.flush();
            // 400 one-byte chunks at 25 ms = ~10 s, far past the 400 ms deadline.
            for _ in 0..400 {
                if stream.write_all(b"1\r\na\r\n").is_err() {
                    return;
                }
                let _ = stream.flush();
                std::thread::sleep(Duration::from_millis(25));
            }
            let _ = stream.write_all(b"0\r\n\r\n");
        });
        addr
    }

    /// Accept one request, swallow it, then abort the socket with a TCP RST
    /// (SO_LINGER 0) instead of a graceful FIN, so the client observes a generic
    /// connection reset rather than a clean close.
    fn serve_reset() -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
            }
            // SO_LINGER with a zero timeout makes close() emit a TCP RST
            // instead of a graceful FIN.
            let linger = libc::linger {
                l_onoff: 1,
                l_linger: 0,
            };
            unsafe {
                libc::setsockopt(
                    std::os::unix::io::AsRawFd::as_raw_fd(&stream),
                    libc::SOL_SOCKET,
                    libc::SO_LINGER,
                    &linger as *const libc::linger as *const libc::c_void,
                    std::mem::size_of::<libc::linger>() as libc::socklen_t,
                );
            }
            drop(stream);
        });
        addr
    }

    /// D12/D2 gate (a): a provider that dribbles one byte at a time past the
    /// deadline is cut with the typed deadline cause and does NOT exceed the
    /// ABSOLUTE bound.
    ///
    /// Falsifier: if the deadline were a per-read idle timeout (or the 180 s
    /// generic budget), the read would keep resetting on each byte and
    /// `elapsed < 3 s` would fail (the server dribbles for ~10 s).
    #[test]
    fn deadline_cuts_a_dribbling_provider_at_the_absolute_bound() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let addr = serve_dribble();
        let model = ModelRef::parse("xiaomi/mimo-7b").expect("ref");
        let ctx = EndpointCtx {
            xiaomi_base_url: Some(format!("http://{}", addr)),
            ..Default::default()
        };
        let _x = EnvCleanup("XIAOMI_API_KEY");
        std::env::set_var("XIAOMI_API_KEY", "test-key");
        let (mut client, _) =
            OpenAiCompat::connect(&model, &ctx, &ResolverOptIn::default()).expect("connect");
        assert_eq!(client.transport_timeout(), Duration::from_secs(180));
        // The scaffold's deadline is far INSIDE the generic budget.
        let deadline = Instant::now() + Duration::from_millis(400);
        client.set_wall_clock_deadline(Some(deadline));
        let req = TurnRequest {
            model,
            messages: vec![WireMessage {
                role: "user".into(),
                content: "hi".into(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            }],
            tools: Vec::new(),
            bound: BOUND,
        };
        let start = Instant::now();
        let err = client.stream_turn(&req).expect_err("dribble must be cut");
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(3),
            "ABSOLUTE bound violated: {elapsed:?}"
        );
        assert!(
            matches!(&err, ProviderError::Transport { message } if message.starts_with(DEADLINE_EXCEEDED)),
            "typed deadline cause lost: {err:?}"
        );
        assert!(
            elapsed >= Duration::from_millis(200),
            "cut before the deadline ({elapsed:?})"
        );
    }

    /// A Dribble past the deadline settles as the typed censor cause through the
    /// existing D1 retry path: `Transport` is retryable, and the loop's next
    /// `Requesting` step sees the expired deadline and records
    /// `CensorReason::WallClockDeadline` before any further provider call.
    #[test]
    fn deadline_cause_is_the_existing_transport_representation() {
        let err = deadline_exceeded(123);
        assert_eq!(retry::classify(&err), retry::RetryDecision::Retry);
        assert!(
            matches!(&err, ProviderError::Transport { message } if message.starts_with(DEADLINE_EXCEEDED))
        );
    }

    /// D12/D2 gate (b): a generic connection reset with a deadline CONFIGURED
    /// but far from exhausted keeps its OWN typed representation. It must never
    /// be collapsed into the wall-clock censor.
    #[test]
    fn generic_reset_with_live_deadline_is_not_the_censor() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let addr = serve_reset();
        let model = ModelRef::parse("xiaomi/mimo-7b").expect("ref");
        let ctx = EndpointCtx {
            xiaomi_base_url: Some(format!("http://{}", addr)),
            ..Default::default()
        };
        let _x = EnvCleanup("XIAOMI_API_KEY");
        std::env::set_var("XIAOMI_API_KEY", "test-key");
        let (mut client, _) =
            OpenAiCompat::connect(&model, &ctx, &ResolverOptIn::default()).expect("connect");
        // A deadline is installed, but the reset arrives nowhere near it: the
        // deadline is NOT actually exhausted, so this is a generic failure.
        client.set_wall_clock_deadline(Some(Instant::now() + Duration::from_secs(60)));
        let req = TurnRequest {
            model,
            messages: Vec::new(),
            tools: Vec::new(),
            bound: BOUND,
        };
        let err = client.stream_turn(&req).expect_err("reset must surface");
        assert!(
            !matches!(&err, ProviderError::Transport { message } if message.starts_with(DEADLINE_EXCEEDED)),
            "generic reset collapsed into the censor: {err:?}"
        );
        assert!(
            matches!(
                &err,
                ProviderError::Transport { .. } | ProviderError::Stream { .. }
            ),
            "generic reset lost its own typed class: {err:?}"
        );
        assert_eq!(retry::classify(&err), retry::RetryDecision::Retry);
    }
}
