//! The single retry classifier (T1). Retries are decided here and nowhere
//! else: the HTTP client returns errors immediately, the model loop asks this
//! classifier (`docs/SWARM.md` rule 4).

use serde::{Deserialize, Serialize};

/// Provider failure classes. `Malformed` and `Auth` are never retried;
/// `Stream` carries a code so mid-stream resets stay distinguishable from
/// parse failures.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderError {
    /// Network/timeout failure before or during transport.
    Transport { message: String },
    /// Non-success HTTP status with the (truncated) body.
    HttpStatus { code: u16, body: String },
    /// The stream broke mid-flight after bytes were already consumed.
    Stream { code: String, message: String },
    /// A chunk failed to parse. Retrying identical bytes cannot help.
    Malformed { message: String },
    /// No credential resolved.
    Auth { message: String },
}

impl ProviderError {
    /// Stable machine code for events/logs.
    pub fn code(&self) -> String {
        match self {
            ProviderError::Transport { .. } => "transport".into(),
            ProviderError::HttpStatus { code, .. } => format!("http_{code}"),
            ProviderError::Stream { code, .. } => format!("stream_{code}"),
            ProviderError::Malformed { .. } => "malformed".into(),
            ProviderError::Auth { .. } => "auth".into(),
        }
    }

    /// Mid-stream reset: bytes arrived, then the stream died. Retryable.
    pub fn stream_reset(message: impl Into<String>) -> Self {
        ProviderError::Stream {
            code: "reset".into(),
            message: message.into(),
        }
    }

    /// The stream closed before a complete response was assembled.
    pub fn closed_early() -> Self {
        ProviderError::Stream {
            code: "closed_early".into(),
            message: "stream closed before any assembled response".into(),
        }
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProviderError::Transport { message } => write!(f, "transport: {message}"),
            ProviderError::HttpStatus { code, body } => {
                write!(
                    f,
                    "http {code}: {}",
                    body.chars().take(200).collect::<String>()
                )
            }
            ProviderError::Stream { code, message } => write!(f, "stream[{code}]: {message}"),
            ProviderError::Malformed { message } => write!(f, "malformed: {message}"),
            ProviderError::Auth { message } => write!(f, "auth: {message}"),
        }
    }
}

impl std::error::Error for ProviderError {}

/// The one retry decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryDecision {
    Retry,
    Fail,
}

/// Classify a provider error: transient (retry) or permanent (fail).
/// Retryable: transport, 408/429/5xx, mid-stream reset/early close.
/// Not retryable: other 4xx, malformed chunks, missing credentials.
pub fn classify(err: &ProviderError) -> RetryDecision {
    match err {
        ProviderError::Transport { .. } => RetryDecision::Retry,
        ProviderError::HttpStatus { code, .. } => match code {
            408 | 429 => RetryDecision::Retry,
            c if *c >= 500 => RetryDecision::Retry,
            _ => RetryDecision::Fail,
        },
        ProviderError::Stream { code, .. } => match code.as_str() {
            "reset" | "closed_early" => RetryDecision::Retry,
            _ => RetryDecision::Fail,
        },
        ProviderError::Malformed { .. } => RetryDecision::Fail,
        ProviderError::Auth { .. } => RetryDecision::Fail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http(code: u16) -> ProviderError {
        ProviderError::HttpStatus {
            code,
            body: "x".into(),
        }
    }

    #[test]
    fn transient_errors_retry() {
        for err in [
            ProviderError::Transport {
                message: "conn reset".into(),
            },
            http(408),
            http(429),
            http(500),
            http(503),
            ProviderError::stream_reset("eof mid-stream"),
            ProviderError::closed_early(),
        ] {
            assert_eq!(classify(&err), RetryDecision::Retry, "{err:?}");
        }
    }

    #[test]
    fn permanent_errors_fail() {
        for err in [
            http(400),
            http(401),
            http(403),
            http(404),
            ProviderError::Malformed {
                message: "bad json".into(),
            },
            ProviderError::Auth {
                message: "no key".into(),
            },
        ] {
            assert_eq!(classify(&err), RetryDecision::Fail, "{err:?}");
        }
    }

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(ProviderError::stream_reset("x").code(), "stream_reset");
        assert_eq!(ProviderError::closed_early().code(), "stream_closed_early");
        assert_eq!(http(429).code(), "http_429");
        assert_eq!(
            ProviderError::Malformed {
                message: String::new()
            }
            .code(),
            "malformed"
        );
    }
}
