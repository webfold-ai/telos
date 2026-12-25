pub mod cancel;
pub mod git_env;
pub mod minimizer;
pub mod output_decode;
pub mod process;

#[cfg(windows)]
pub mod windows;

/* pub use brush_core::commands::{ChildSessionAction, child_session_action}; */
// Re-exported for `pi-natives`: the builtins live in `pi-builtins`,
// but the native layer only ever depends on the shell.
pub use pi_builtins::{
	panic_scope_active, rayon_global_pool_available, set_rayon_global_pool_available,
};
// The Shell / ShellOptions / execute_shell / StreamSinks surface moved to
// crates/pi-bash with src/shell.rs. Nothing in this crate referenced them —
// they were re-exported for consumers, and the only consumer (pi-natives) had
// `pub mod shell;` commented out since the brush-core drift. Import from
// `pi_bash::*` instead.
