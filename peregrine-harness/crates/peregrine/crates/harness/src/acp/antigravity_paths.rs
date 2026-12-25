// Stub — Antigravity removed with the niche providers; the runtime call
// sites (auth home discovery) only ran when the harness was Antigravity.
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

pub(crate) fn home() -> Option<PathBuf> {
	None
}

#[cfg(test)]
pub(crate) fn expand_user(path: &Path, _home: Option<&Path>) -> Result<PathBuf, std::io::Error> {
	Ok(path.to_path_buf())
}
