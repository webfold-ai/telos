//! Minimal task helpers — a pass-through, because the peregrine napi crate
//! uses `#[napi(async_task)]` on `snapcompact.rs` (libuv thread pool via
//! napi's own AsyncTask machinery) instead of a custom Task impl.

// intentionally empty: snapcompact.rs's render path is a #[napi] async fn.
