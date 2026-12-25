pub fn run() -> Result<(), wirefold::Error> {
	println!(
		"peregrine — Peregrine-native CLI for pi-coding-agent extensions.\n\
         \n\
         USAGE:\n  \
         \x20   peregrine <SUBCOMMAND> [ARGS]\n\
         \n\
         SUBCOMMANDS:\n  \
         \x20   memory    remember|recall|retract    Peregrine memory (memoryfold + kleis AOF)\n  \
         \x20   checkpoint                          Peregrine capture (iotadb::memory::git_history)\n  \
         \x20   explain  FILE LINE                 Peregrine explain (iotadb::memory::git_history)\n  \
         \x20   gate     <tool> <payload>          Peregrine tool gate (telos-style; pure TS for now)\n  \
         \x20   event    <kind> [json]             Peregrine event append (conduit-shaped)\n  \
         \x20   ont      session-start|add-episode Peregrine ontology projection (iotaDB)\n\
         \n\
         Every subcommand takes its repo from --repo <path> (default: cwd).\n\
         Output is JSON-shaped Peregrine SyntaxTerm on stdout; errors on stderr.\n"
	);
	Ok(())
}
