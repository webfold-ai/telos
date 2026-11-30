pub mod archive;
pub mod archive_cmd;
pub mod decision;
pub mod frame_admission;
pub mod isolation;
pub mod oracle;
mod solvability;
pub mod suite;
pub mod terminal;

pub fn run_suite(args: &[String]) -> anyhow::Result<()> {
    let solvable = args.iter().any(|arg| arg == "--solvable");
    let freeze: Vec<_> = args
        .iter()
        .filter(|arg| arg.as_str() != "--solvable")
        .cloned()
        .collect();
    suite::run(&freeze)?;
    if solvable {
        let root = crate::opt(args, "--suite").unwrap_or_else(|| "domains/evolve".into());
        solvability::check(&suite::load_suite(root)?)?;
    }
    Ok(())
}
