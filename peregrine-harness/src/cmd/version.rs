//! `peregrine version` — print Peregrine binary version + the schema version of
//! the per-repo state it can read.

use wirefold::Error;

use crate::store::{SchemaVersion, read_schema_version};

pub fn run(args: &[String]) -> Result<(), Error> {
	let bin = env!("CARGO_PKG_VERSION");
	let bin_schema = SchemaVersion::CURRENT;
	println!("peregrine {} (binary)", bin);
	println!("peregrine schema: V{} (binary max)", bin_schema.as_str());
	if let Some(pos) = args.iter().position(|a| a == "--repo") {
		let s = args
			.get(pos + 1)
			.ok_or_else(|| crate::str_err("peregrine: --repo <path> required"))?;
		let repo = std::path::PathBuf::from(s);
		match read_schema_version(&repo) {
			Ok(v) => println!("peregrine schema: V{} (state at {})", v.as_str(), repo.display()),
			Err(_) => println!("peregrine schema: <none> (state dir not initialized)"),
		}
	}
	Ok(())
}
