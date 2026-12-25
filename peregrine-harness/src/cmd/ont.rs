//! `peregrine ont` — fallback handler for the daemon's iotaDB-backed ontology.
//!
//! The canonical path is `peregrine ont session-start` via the daemon (which
//! uses `iotadb::ontology::OntologyStore::put_row` for the `session` row). The
//! fallback below exists for completeness when the daemon is not running; it
//! prints a notice that the ontology is daemon-only.

use wirefold::{
	Error,
	codec::syntax::{Atom, Surface, SyntaxTerm, render_surface},
};

pub fn run(args: &[String]) -> Result<(), Error> {
	eprintln!(
		"peregrine ont: the iotaDB ontology requires the daemon (`peregrine serve`);\n\
         the in-process fallback is read-only on the legacy SQLite. Use the daemon for writes."
	);
	let _ = args;
	out(SyntaxTerm::Bu(vec![("ok".into(), SyntaxTerm::B(Atom::Str("daemon_required".into())))]));
	Ok(())
}

fn out(term: SyntaxTerm) {
	println!("{}", render_surface(&term, Surface::Json));
}
