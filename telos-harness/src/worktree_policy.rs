//! Worktree policy: worktrunk is the one worktree manager, grit is the one
//! parallel-run coordinator.
//!
//! The rule is enforced where a command is about to run (the PreToolUse gate and
//! the Pi policy seam), not in documentation. A raw `git worktree` mutation, or
//! Orca's own worktree route, is refused; a second worktree in one repository
//! needs a grit claim so two agents never edit the same symbols unclaimed.
//!
//! The pure decision is [`check`]; [`context`] collects the two facts it needs
//! (how many worktrees the repository already has, and whether this actor holds
//! a claim). Nothing here shells out to worktrunk or grit: it only decides
//! whether the command may proceed.

use std::path::Path;

/// Facts a worktree decision depends on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    /// Linked worktrees of this repository other than the current checkout.
    pub linked_worktrees: usize,
    /// The grit (or native workspace) claim this actor holds, if any.
    pub grit_claim: Option<String>,
}

/// The one route a command takes at the worktree boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// Worktrunk (`wt`), the compliant worktree manager.
    Worktrunk,
    /// Orca's own worktree CLI.
    Orca,
    /// Raw git.
    Git,
}

/// Decide whether one shell command may run under the worktree policy.
///
/// `Err` is a refusal with the reason an agent reads; `Ok(())` allows.
pub fn check(command: &str, ctx: &Context) -> Result<(), String> {
    for segment in segments(command) {
        let words = words(segment);
        let Some((route, op)) = classify(&words) else {
            continue;
        };
        match (route, op.as_deref()) {
            // Reading the worktree list is how an agent orients; it changes nothing.
            (Route::Git, Some("list")) => {}
            (Route::Git, Some(op)) => {
                return Err(format!(
                    "raw `git worktree {op}` is refused. Worktrunk owns worktree checkout, merge and cleanup: \
                     use `wt switch --create <branch>`, `wt merge <target>` or `wt remove <branch>`."
                ));
            }
            (Route::Orca, Some("list" | "show" | "ps" | "current")) => {}
            (Route::Orca, Some(op)) => {
                return Err(format!(
                    "Orca's own `worktree {op}` route is refused. Create and remove the checkout with worktrunk \
                     (`wt switch --create`, `wt remove`); Orca may then view the existing checkout."
                ));
            }
            (Route::Worktrunk, _) | (Route::Git, None) | (Route::Orca, None) => {}
        }
        if creates_worktree(route, &words, op.as_deref()) && ctx.linked_worktrees >= 1 {
            let claimed = ctx
                .grit_claim
                .as_deref()
                .map(str::trim)
                .is_some_and(|claim| !claim.is_empty());
            if !claimed {
                return Err(format!(
                    "a second worktree in this repository ({} already linked) needs a grit claim so parallel \
                     agents do not edit the same symbols. Claim your symbols first (`grit claim <symbols>` or the \
                     native `telos-workspace claim`), then create the worktree.",
                    ctx.linked_worktrees
                ));
            }
        }
    }
    Ok(())
}

/// Whether a command touches the worktree boundary at all. A caller uses this to
/// avoid collecting [`Context`] (a `git worktree list`) for every ordinary call.
pub fn is_worktree_command(command: &str) -> bool {
    segments(command).iter().any(|segment| {
        let words = words(segment);
        classify(&words).is_some()
    })
}

/// Collect the facts [`check`] needs for `dir`. A directory outside a Git
/// repository has no parallel worktrees, and an unreadable git is treated the
/// same: the policy never invents contention.
pub fn context(dir: &Path) -> Context {
    let claim = ["GRIT_CLAIM", "TELOS_WORKSPACE_TICKET"]
        .iter()
        .find_map(|name| std::env::var(*name).ok())
        .filter(|value| !value.trim().is_empty());
    Context {
        linked_worktrees: linked_worktrees(dir),
        grit_claim: claim,
    }
}

fn linked_worktrees(dir: &Path) -> usize {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["worktree", "list", "--porcelain"])
        .output();
    match output {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count()
            .saturating_sub(1),
        _ => 0,
    }
}

/// One shell segment per `;`, `|`, `&` or newline. Splitting a redirection such
/// as `2>&1` into harmless extra words is fine: those words never name a route.
fn segments(command: &str) -> Vec<&str> {
    command
        .split(|c| matches!(c, ';' | '|' | '&' | '\n'))
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// Words of one segment, without quotes and without a leading environment
/// assignment or command wrapper.
fn words(segment: &str) -> Vec<String> {
    let mut words: Vec<String> = segment
        .split_whitespace()
        .map(|word| word.trim_matches(|c| matches!(c, '\'' | '"')).to_string())
        .filter(|word| !word.is_empty())
        .collect();
    while let Some(first) = words.first().map(String::as_str) {
        let wrapper = matches!(
            first,
            "sudo" | "env" | "command" | "exec" | "nohup" | "time" | "builtin"
        );
        // `env FOO=bar git ...`: skip the wrapper and its assignments.
        if wrapper {
            words.remove(0);
            while words
                .first()
                .is_some_and(|word| word.contains('=') && !word.starts_with('-'))
            {
                words.remove(0);
            }
            continue;
        }
        break;
    }
    words
}

/// The route and operation a segment names, if it names one.
fn classify(words: &[String]) -> Option<(Route, Option<String>)> {
    let head = words.first()?.as_str();
    match head {
        "git" => {
            let mut index = 1;
            // `git -C DIR worktree ...` runs in DIR; the route is the same.
            while words
                .get(index)
                .is_some_and(|word| word.as_str() == "-C" || word.as_str() == "-c")
            {
                index += 2;
            }
            if words.get(index).map(String::as_str) != Some("worktree") {
                return None;
            }
            Some((Route::Git, operation(&words[index + 1..])))
        }
        "orca" | "orca-ide" => {
            if words.get(1).map(String::as_str) != Some("worktree") {
                return None;
            }
            Some((Route::Orca, operation(&words[2..])))
        }
        "wt" => Some((Route::Worktrunk, words.get(1).cloned())),
        _ => None,
    }
}

/// The first non-flag word after a subcommand.
fn operation(words: &[String]) -> Option<String> {
    words
        .iter()
        .find(|word| !word.starts_with('-'))
        .map(|word| word.to_ascii_lowercase())
}

/// Whether the command starts a new checkout (as opposed to listing, merging or
/// removing one).
fn creates_worktree(route: Route, words: &[String], op: Option<&str>) -> bool {
    match route {
        Route::Git => op == Some("add"),
        Route::Orca => op == Some("create"),
        Route::Worktrunk => {
            let has = |flag: &str| words.iter().any(|word| word.as_str() == flag);
            op == Some("add") || op == Some("create") || (op == Some("switch") && has("--create"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alone() -> Context {
        Context::default()
    }

    fn parallel() -> Context {
        Context {
            linked_worktrees: 2,
            grit_claim: None,
        }
    }

    fn claimed() -> Context {
        Context {
            linked_worktrees: 2,
            grit_claim: Some("grit:ticket-7".into()),
        }
    }

    #[test]
    fn raw_git_worktree_mutations_are_refused() {
        for command in [
            "git worktree add ../topic",
            "git worktree remove ../topic",
            "git -C /repo worktree prune",
            "cd /repo && git worktree move ../a ../b",
        ] {
            assert!(check(command, &alone()).is_err(), "{command}");
        }
    }

    #[test]
    fn reading_the_worktree_list_is_allowed() {
        assert!(check("git worktree list --porcelain", &alone()).is_ok());
    }

    #[test]
    fn orcas_own_worktree_route_is_refused() {
        assert!(check("orca worktree create --name topic", &alone()).is_err());
        assert!(check("orca worktree rm --worktree x", &alone()).is_err());
        assert!(check("orca worktree list", &alone()).is_ok());
    }

    #[test]
    fn worktrunk_is_the_compliant_path() {
        assert!(check("wt switch --create topic", &alone()).is_ok());
        assert!(check("wt merge main", &alone()).is_ok());
    }

    #[test]
    fn a_parallel_worktree_needs_a_grit_claim() {
        assert!(check("wt switch --create topic", &parallel()).is_err());
        assert!(check("wt switch --create topic", &claimed()).is_ok());
        // The first worktree is not a parallel run.
        assert!(check("wt switch --create topic", &alone()).is_ok());
        // Listing is never a create, whatever the claims are.
        assert!(check("wt list", &parallel()).is_ok());
    }

    #[test]
    fn unrelated_commands_are_untouched() {
        for command in [
            "ls -la",
            "cargo test -p telos-hook",
            "echo git worktree add",
        ] {
            assert!(check(command, &parallel()).is_ok(), "{command}");
        }
        assert!(!is_worktree_command("ls -la"));
        assert!(is_worktree_command("git worktree add ../x"));
    }

    #[test]
    fn wrappers_do_not_hide_the_route() {
        assert!(check("sudo git worktree add ../x", &alone()).is_err());
        assert!(check("env FOO=1 git worktree add ../x", &alone()).is_err());
    }
}
