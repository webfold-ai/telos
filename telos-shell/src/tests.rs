use super::*;
use std::{
    pin::pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Wake, Waker},
};

#[derive(Default)]
struct RecordingHost {
    events: Mutex<Vec<String>>,
}

impl PipelineHost for RecordingHost {
    type Buffer = Vec<u8>;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    async fn command(
        &self,
        name: &str,
        args: &[String],
        mut input: Vec<u8>,
    ) -> Result<Vec<u8>, Self::Error> {
        self.events.lock().unwrap().push(name.to_owned());
        for arg in args {
            input.extend_from_slice(arg.as_bytes());
        }
        Ok(input)
    }

    async fn redirect(&self, path: &str, bytes: Vec<u8>) -> Result<(), Self::Error> {
        self.events
            .lock()
            .unwrap()
            .push(format!("{path}={}", String::from_utf8(bytes)?));
        Ok(())
    }
}

struct NoWake;
impl Wake for NoWake {
    fn wake(self: Arc<Self>) {}
}

fn run<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(NoWake));
    match pin!(future).poll(&mut Context::from_waker(&waker)) {
        Poll::Ready(out) => out,
        Poll::Pending => panic!("recording host never schedules asynchronous work"),
    }
}

#[test]
fn quoted_operators_remain_data_across_pipeline_and_redirect() {
    let host = RecordingHost::default();
    let (out, path) = run(run_pipeline(&host, "a 'x|y'|b '>' > /result", None)).unwrap();
    assert!(out.is_empty());
    assert_eq!(path.as_deref(), Some("/result"));
    assert_eq!(*host.events.lock().unwrap(), ["a", "b", "/result=x|y>"]);
}

#[test]
fn grants_cover_every_stage_before_any_host_callback() {
    let host = RecordingHost::default();
    let grants = ["read".to_owned()];
    for input in ["read | publish", "read > /out"] {
        let err = run(run_pipeline(&host, input, Some(&grants))).unwrap_err();
        assert!(err.downcast_ref::<ShellDenied>().is_some());
        assert!(host.events.lock().unwrap().is_empty());
    }
    assert_eq!(
        run(run_pipeline(&host, "read ok", Some(&grants)))
            .unwrap()
            .0,
        b"ok"
    );
}

#[test]
fn malformed_command_does_not_touch_host() {
    let host = RecordingHost::default();
    for input in ["read |", "read 'unfinished", "read > x > y"] {
        let err = run(run_pipeline(&host, input, None)).unwrap_err();
        assert_eq!(
            err.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );
    }
    assert!(host.events.lock().unwrap().is_empty());
}
