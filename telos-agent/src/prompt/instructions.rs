//! T6 — Instructions discovery (`docs/ARCHITECTURE.md` §3).
//!
//! Discover `AGENTS.md`/`CLAUDE.md` in precedence order:
//! 1. `work_dir/AGENTS.md`
//! 2. `work_dir/CLAUDE.md`
//! 3. `home_dir/AGENTS.md`
//! 4. `home_dir/CLAUDE.md`
//!
//! What is discovered is an [`InstructionSource`], not a bare byte string: the
//! file it came from, the scope it was found in, the hash of the bytes, and the
//! declared imports that went into those bytes. An instruction block with no
//! provenance cannot say what it is, so a diagnostics row cannot name it.
//!
//! ## Declared imports
//!
//! A line `@import <relative-path>` names a markdown file to include in the
//! block. The motivating case is a repo whose `AGENTS.md` defers to `VOICE.md`:
//! without the import the block carries half the rules.
//!
//! Resolution is deterministic or it is refused:
//!
//! - the target resolves against the **importing file's own directory**;
//! - declared targets ascend by path, depth first, so write order cannot move
//!   the bytes; a target declared twice is taken once;
//! - a target already on the resolution stack is [`ImportRefusal::Cycle`];
//! - a chain deeper than [`MAX_IMPORT_DEPTH`] is [`ImportRefusal::DepthCap`];
//! - an unreadable target is [`ImportRefusal::Unreadable`];
//! - a target that leaves the instruction file's directory is
//!   [`ImportRefusal::OutsideRoot`] — a cloned `AGENTS.md` must not be able to
//!   inline the operator's ssh key into a prompt.
//!
//! A refused import contributes no bytes and is recorded on the source, so a
//! dropped instruction is never silent. Resolved bytes are appended after the
//! importing file's own bytes under a `# @import <declared>` header, so they
//! enter the block's content hash: an edit inside an import moves the block id
//! and derives `instructions_changed` (`docs/DIAGNOSTICS.md` §2.5), never a
//! silent `content_appended`.
//!
//! ## Ancestors
//!
//! The four candidates above are one directory's worth of them. A repository
//! carries instructions above the work directory too, and
//! [`discover_instruction_chain`] collects them: every directory from the
//! caller-named root down to the work dir, outermost first, one source per
//! directory and each carrying the provenance [`InstructionSource`] already
//! carries — its own path, its scope, the hash of its own resolved bytes, and
//! the imports that went into them.
//!
//! - the order is positional and fixed, root first, so the same tree yields the
//!   same block list in the same order on every run;
//! - each directory resolves through the same code
//!   [`discover_instruction_source`] uses, so the import jail, the cycle check
//!   and the depth cap are unchanged by the walk;
//! - a directory carrying nothing contributes no block;
//! - an instruction file **above** the root is
//!   [`InstructionRefusal::AboveRoot`], named by path and never read into a
//!   block: the root is the caller's declared boundary, and silently widening
//!   it is the same defect as ignoring one.
//!
//! [`discover_instruction_source`] is this walk with the root set to the work
//! dir: one directory, one block, and no ancestor above it to name.

use std::path::{Component, Path, PathBuf};

use telos_core::store::sha256_hex;

/// The `@import` directive: a whole line, `<directive>` then the target.
const IMPORT_DIRECTIVE: &str = "@import ";

/// The maximum `@import` nesting depth. The first edge past it is refused.
pub const MAX_IMPORT_DEPTH: usize = 8;

/// Where an instruction file was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstructionScope {
    /// The work dir: the project's own instructions.
    Project,
    /// The home dir: the operator's instructions.
    Home,
}

/// One resolved `@import`, in the order its bytes were appended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedImport {
    /// The declared target, verbatim: the text after `@import`.
    pub declared: String,
    /// The resolved, normalised path.
    pub path: PathBuf,
    /// `1` for an import declared by the instruction file itself.
    pub depth: usize,
    /// `sha256_hex` of the bytes this import contributed, nested imports
    /// included.
    pub sha256: String,
    /// Bytes contributed, nested imports included.
    pub bytes: u64,
}

/// Why a declared import contributed no bytes. A refusal is never silent: it is
/// recorded on the [`InstructionSource`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportRefusal {
    /// The target is already on the resolution stack.
    Cycle(PathBuf),
    /// The target is deeper than [`MAX_IMPORT_DEPTH`].
    DepthCap { path: PathBuf, depth: usize },
    /// The target is not a readable file.
    Unreadable(PathBuf),
    /// The target leaves the instruction file's own directory.
    OutsideRoot(PathBuf),
}

/// The discovered instruction file and everything derived from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionSource {
    /// The discovered file: the one that declared the imports, not an import.
    pub path: PathBuf,
    /// Which of the four candidates won.
    pub scope: InstructionScope,
    /// The instruction file's own bytes, then each resolved import in
    /// resolution order under a `# @import <declared>` header.
    pub bytes: Vec<u8>,
    /// `sha256_hex(&bytes)`: the hash the instructions block id is derived from.
    pub sha256: String,
    /// The resolved imports, in the order their bytes were appended.
    pub imports: Vec<ResolvedImport>,
    /// The imports that contributed nothing, in the order they were refused.
    pub refusals: Vec<ImportRefusal>,
}

/// Discover the active instructions and resolve their declared imports.
///
/// The one-directory view: the work dir's own instruction file, or the home
/// dir's when the work dir carries none. It is [`discover_instruction_chain`]
/// with the root set to the work dir, so the bytes, the hash, the imports and
/// the refusals of the one block it returns are the ones the chain walk would
/// produce for that directory.
pub fn discover_instruction_source(
    work_dir: &Path,
    home_dir: Option<&Path>,
) -> Option<InstructionSource> {
    resolve(work_dir, work_dir, home_dir, false)
        .blocks
        .into_iter()
        .next()
}

/// Every instruction block in force for `work_dir`, bounded by `root`.
///
/// Walks every directory from `root` down to `work_dir`, outermost first, and
/// resolves the one instruction file each of them carries. A nested `AGENTS.md`
/// reads as a refinement of the one above it, so root-first is also
/// least-specific-first: the blocks are listed in the order they take
/// precedence.
///
/// Each block is an [`InstructionSource`], so each carries its own path, its
/// scope, the hash of its own resolved bytes and the imports that went into
/// them — the same resolution [`discover_instruction_source`] performs, so the
/// import jail, the cycle check and the depth cap are unchanged by the walk.
/// A directory carrying nothing contributes no block.
///
/// Anything outside the boundary is refused by name rather than included or
/// dropped:
///
/// - a candidate instruction file in a directory **above** `root` is
///   [`InstructionRefusal::AboveRoot`], nearest ancestor first. It is never
///   read into a block: the root is the caller's declared boundary. The walk
///   keeps looking to the filesystem root, because a refusal is only worth
///   naming if the walk looked where it refused to read;
/// - `work_dir` outside `root` is [`InstructionRefusal::OutsideRoot`] and
///   contributes no block, so a wrong root is a refusal a caller can see
///   rather than a silently narrower block.
///
/// The home candidates are consulted only when the bounded chain is in scope
/// and every directory on it carries nothing, exactly as the single-directory
/// view has always done; a winning home source is then the only block, scoped
/// [`InstructionScope::Home`].
///
/// Two calls on the same tree return equal chains: the order is positional and
/// every refusal names its path.
pub fn discover_instruction_chain(
    work_dir: &Path,
    root: &Path,
    home_dir: Option<&Path>,
) -> InstructionChain {
    resolve(work_dir, root, home_dir, true)
}

/// The bounded block list plus every named refusal around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionChain {
    /// The normalised root the walk stopped at.
    pub root: PathBuf,
    /// The blocks, outermost first: the root's own block, then each nested one,
    /// then the work dir's own.
    pub blocks: Vec<InstructionSource>,
    /// What was found outside the boundary and not included, nearest ancestor
    /// first. Empty is a claim: nothing above `root` carries an instruction
    /// file.
    pub refusals: Vec<InstructionRefusal>,
}

/// An instruction file that was found and not included. Every arm carries the
/// path it refused, so a caller can see what it is not obeying.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstructionRefusal {
    /// The directory is above the root the walk is bounded by. The file is
    /// named and left unread.
    AboveRoot(PathBuf),
    /// `work_dir` is not under `root`, so there is no bounded chain: nothing is
    /// read into a block and every candidate above the root is named.
    OutsideRoot {
        /// The work dir the caller passed.
        work_dir: PathBuf,
        /// The root it is not under.
        root: PathBuf,
    },
}

/// The bounded chain, resolved once. `probe_above_root` is what separates the
/// ancestor view from the single-directory one: with the root set to the work
/// dir there is nothing above it that the caller asked for, so naming every
/// ancestor instruction file on the operator's disk would be noise rather than
/// a refusal.
fn resolve(
    work_dir: &Path,
    root: &Path,
    home_dir: Option<&Path>,
    probe_above_root: bool,
) -> InstructionChain {
    let work = normalize(work_dir);
    let boundary = normalize(root);
    // Every directory from `work_dir` up, nearest first; the walk terminates
    // because the path does.
    let mut upward: Vec<PathBuf> = Vec::new();
    let mut cursor = Some(work.as_path());
    while let Some(dir) = cursor {
        upward.push(dir.to_path_buf());
        cursor = dir.parent();
    }
    // The in-bounds prefix, nearest end included. An empty prefix means the
    // work dir is not under the root, which is a refusal and not a shorter
    // chain.
    let cut = match upward.iter().position(|dir| dir == &boundary) {
        Some(index) => index + 1,
        None => 0,
    };
    let under_root = cut > 0;
    let bounded = &upward[..cut];
    let mut blocks: Vec<InstructionSource> = bounded
        .iter()
        .rev()
        .filter_map(|dir| project(dir))
        .collect();
    let mut refusals = Vec::new();
    if !under_root {
        refusals.push(InstructionRefusal::OutsideRoot {
            work_dir: work.clone(),
            root: boundary.clone(),
        });
    }
    if probe_above_root {
        refusals.extend(upward[cut..].iter().filter_map(|dir| {
            select_in_dir(dir).map(|(path, _)| InstructionRefusal::AboveRoot(path))
        }));
    }
    if under_root && blocks.is_empty() {
        if let Some((path, own)) = select_home(home_dir, &work) {
            blocks.push(assemble(path, InstructionScope::Home, own));
        }
    }
    InstructionChain {
        root: boundary,
        blocks,
        refusals,
    }
}

/// One directory's own block, resolved through the same path the
/// single-directory view takes.
fn project(dir: &Path) -> Option<InstructionSource> {
    let (path, own) = select_in_dir(dir)?;
    Some(assemble(path, InstructionScope::Project, own))
}

/// One instruction file plus its resolved imports: the bytes, the hash and the
/// ordered record of what entered them and what was refused.
fn assemble(path: PathBuf, scope: InstructionScope, own: Vec<u8>) -> InstructionSource {
    let root = path
        .parent()
        .map(normalize)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut resolver = Resolver {
        root,
        imports: Vec::new(),
        refusals: Vec::new(),
    };
    let mut stack = vec![normalize(&path)];
    let bytes = resolver.append(&normalize(&path), &own, 0, &mut stack);
    InstructionSource {
        sha256: sha256_hex(&bytes),
        bytes,
        path,
        scope,
        imports: resolver.imports,
        refusals: resolver.refusals,
    }
}

/// Discover the active instructions and read their resolved bytes.
///
/// The byte-only view of [`discover_instruction_source`], for the callers that
/// need only what goes into the block. The bytes are the resolved ones, so a
/// change inside a declared import changes the block, and the path is the
/// instruction file that declared them.
pub fn discover_instructions(
    work_dir: &Path,
    home_dir: Option<&Path>,
) -> Option<(PathBuf, Vec<u8>)> {
    discover_instruction_source(work_dir, home_dir).map(|s| (s.path, s.bytes))
}

/// The instruction file names, in the precedence order the block has always
/// chosen them: `AGENTS.md` first, and an unreadable candidate falls through to
/// the next one.
const INSTRUCTION_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

/// The first readable instruction file in one directory.
fn select_in_dir(dir: &Path) -> Option<(PathBuf, Vec<u8>)> {
    INSTRUCTION_FILES
        .iter()
        .map(|name| dir.join(name))
        .find_map(|path| std::fs::read(&path).ok().map(|bytes| (path, bytes)))
}

/// The home dir's own instruction file, or nothing. A home dir that is the work
/// dir contributes nothing: the work dir has already been searched.
fn select_home(home_dir: Option<&Path>, work_dir: &Path) -> Option<(PathBuf, Vec<u8>)> {
    let home = home_dir?;
    if home == work_dir {
        return None;
    }
    select_in_dir(home)
}

/// One import resolution: the ordered record of what entered the bytes and the
/// ordered record of what did not.
struct Resolver {
    /// The normalised directory of the instruction file; a target outside it is
    /// refused. Empty means a bare-relative instruction path, which has no
    /// directory to hold a jail, so every import is refused.
    root: PathBuf,
    imports: Vec<ResolvedImport>,
    refusals: Vec<ImportRefusal>,
}

impl Resolver {
    /// `own_bytes` followed by each declared import's resolved bytes.
    ///
    /// `depth` is this file's own depth (`0` for the instruction file), and
    /// `stack` is the chain of normalised paths currently being resolved, so a
    /// cycle is a name already on it.
    fn append(
        &mut self,
        path: &Path,
        own_bytes: &[u8],
        depth: usize,
        stack: &mut Vec<PathBuf>,
    ) -> Vec<u8> {
        let mut bytes = own_bytes.to_vec();
        for declared in declared_imports(own_bytes) {
            let target = normalize(&path.parent().unwrap_or(Path::new(".")).join(&declared));
            let depth = depth + 1;
            if self.root.as_os_str().is_empty() || !target.starts_with(&self.root) {
                self.refusals.push(ImportRefusal::OutsideRoot(target));
                continue;
            }
            if stack.contains(&target) {
                self.refusals.push(ImportRefusal::Cycle(target));
                continue;
            }
            if depth > MAX_IMPORT_DEPTH {
                self.refusals.push(ImportRefusal::DepthCap {
                    path: target,
                    depth,
                });
                continue;
            }
            let child = match std::fs::read(&target) {
                Ok(child) => child,
                Err(_) => {
                    self.refusals.push(ImportRefusal::Unreadable(target));
                    continue;
                }
            };
            stack.push(target.clone());
            let resolved = self.append(&target, &child, depth, stack);
            stack.pop();
            self.imports.push(ResolvedImport {
                declared: declared.clone(),
                path: target,
                depth,
                sha256: sha256_hex(&resolved),
                bytes: resolved.len() as u64,
            });
            bytes.extend_from_slice(b"\n# @import ");
            bytes.extend_from_slice(declared.as_bytes());
            bytes.push(b'\n');
            bytes.extend_from_slice(&resolved);
        }
        bytes
    }
}

/// The declared targets of one file, ascending and deduplicated: the order the
/// bytes are appended in cannot depend on the order the lines were written.
fn declared_imports(bytes: &[u8]) -> Vec<String> {
    let mut declared: Vec<String> = String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| line.trim().strip_prefix(IMPORT_DIRECTIVE))
        .map(|target| target.trim().to_string())
        .filter(|target| !target.is_empty())
        .collect();
    declared.sort();
    declared.dedup();
    declared
}

/// Collapse `.` and `..` lexically, so one target has one spelling: the cycle
/// check and the root jail both compare spellings. No filesystem access, and a
/// `..` that would leave the root is collapsed rather than followed.
///
/// `pub(crate)` because the lifecycle module walks directory chains too and must
/// compare the same spellings rather than collapse them a second time.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_dir(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("intent-inst-{label}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&p).expect("create tempdir");
        TempDir(p)
    }

    #[test]
    fn discovers_workdir_agents_over_claude_and_home() {
        let temp = test_dir("work-over-claude");
        let work = temp.0.join("work");
        let home = temp.0.join("home");
        std::fs::create_dir_all(&work).expect("create work");
        std::fs::create_dir_all(&home).expect("create home");

        std::fs::write(work.join("AGENTS.md"), b"work agents").expect("write work agents");
        std::fs::write(work.join("CLAUDE.md"), b"work claude").expect("write work claude");
        std::fs::write(home.join("AGENTS.md"), b"home agents").expect("write home agents");

        let (path, content) = discover_instructions(&work, Some(&home)).expect("discovered");
        assert_eq!(path, work.join("AGENTS.md"));
        assert_eq!(content, b"work agents");
    }

    #[test]
    fn discovers_workdir_claude_when_no_agents() {
        let temp = test_dir("work-claude");
        let work = temp.0.join("work");
        let home = temp.0.join("home");
        std::fs::create_dir_all(&work).expect("create work");
        std::fs::create_dir_all(&home).expect("create home");

        std::fs::write(work.join("CLAUDE.md"), b"work claude").expect("write work claude");
        std::fs::write(home.join("AGENTS.md"), b"home agents").expect("write home agents");

        let (path, content) = discover_instructions(&work, Some(&home)).expect("discovered");
        assert_eq!(path, work.join("CLAUDE.md"));
        assert_eq!(content, b"work claude");
    }

    #[test]
    fn falls_back_to_home_when_workdir_empty() {
        let temp = test_dir("home-fallback");
        let work = temp.0.join("work");
        let home = temp.0.join("home");
        std::fs::create_dir_all(&work).expect("create work");
        std::fs::create_dir_all(&home).expect("create home");

        std::fs::write(home.join("CLAUDE.md"), b"home claude").expect("write home claude");

        let (path, content) = discover_instructions(&work, Some(&home)).expect("discovered");
        assert_eq!(path, home.join("CLAUDE.md"));
        assert_eq!(content, b"home claude");
    }

    #[test]
    fn instruction_block_carries_source_path_and_hash() {
        let temp = test_dir("provenance");
        let work = temp.0.join("work");
        std::fs::create_dir_all(&work).expect("create work");
        std::fs::write(work.join("AGENTS.md"), b"rules\n@import VOICE.md\n").expect("write agents");
        std::fs::write(work.join("VOICE.md"), b"voice\n").expect("write voice");

        let source = discover_instruction_source(&work, None).expect("discovered");
        assert_eq!(source.path, work.join("AGENTS.md"));
        assert_eq!(source.scope, InstructionScope::Project);
        assert_eq!(source.sha256, sha256_hex(&source.bytes));
        assert_eq!(
            source.imports.len(),
            1,
            "the declared import resolved: {source:?}"
        );
        assert_eq!(source.imports[0].path, work.join("VOICE.md"));
        assert_eq!(source.imports[0].depth, 1);
        assert!(source.refusals.is_empty(), "nothing refused: {source:?}");

        // The projection carries the path and scope beside the content-addressed
        // block id, and the id stays a pure function of the bytes.
        let stable = crate::prompt::StablePrefix::new("sys", &[]);
        let p = crate::emission::projection::project_with_instruction_source(
            &stable,
            &[],
            Some(&source),
            None,
        );
        assert_eq!(
            p.instructions,
            Some(crate::emission::projection::InstructionsProvenance {
                path: work.join("AGENTS.md"),
                scope: InstructionScope::Project,
                sha256: source.sha256.clone(),
            })
        );
        let block = p
            .blocks
            .iter()
            .find(|b| b.kind == telos_core::stats::prefix::BlockKind::Instructions)
            .expect("instructions block");
        assert_eq!(
            block.block_id,
            telos_core::cache::block_id(
                telos_core::cache::BlockKind::Instructions,
                &source.bytes
            ),
            "the block id is byte-identical for the same bytes"
        );

        // The home-scope variant is a distinct scope, not a default.
        let home = temp.0.join("home");
        std::fs::create_dir_all(&home).expect("create home");
        std::fs::write(home.join("CLAUDE.md"), b"home claude").expect("write home claude");
        let from_home = discover_instruction_source(&work, Some(&home)).expect("discovered");
        assert_eq!(from_home.path, work.join("AGENTS.md"));
        let work_only = temp.0.join("bare");
        std::fs::create_dir_all(&work_only).expect("create bare");
        let bare = discover_instruction_source(&work_only, Some(&home)).expect("discovered");
        assert_eq!(bare.scope, InstructionScope::Home);
        assert_eq!(bare.path, home.join("CLAUDE.md"));
    }

    #[test]
    fn declared_import_resolves_deterministically() {
        let temp = test_dir("imports");
        let work = temp.0.join("work");
        std::fs::create_dir_all(&work).expect("create work");
        // Declared out of order on purpose: resolution is sorted, not textual.
        std::fs::write(
            work.join("AGENTS.md"),
            b"root\n@import b.md\n@import a.md\n",
        )
        .expect("write agents");
        std::fs::write(work.join("b.md"), b"bee\n@import a.md\n").expect("write b");
        std::fs::write(work.join("a.md"), b"ay\n").expect("write a");

        let one = discover_instruction_source(&work, None).expect("discovered");
        let two = discover_instruction_source(&work, None).expect("discovered");
        assert_eq!(one.bytes, two.bytes, "two runs resolve to identical bytes");
        assert_eq!(one.sha256, two.sha256, "and to an identical hash");
        assert_eq!(one.imports, two.imports, "and to an identical import order");
        // Depth-first, post-order, siblings ascending by path: root's `a.md`
        // resolves first, then `b.md` and the `a.md` nested inside it, then
        // `b.md` itself once its own subtree is resolved.
        assert_eq!(
            one.imports
                .iter()
                .map(|i| i.path.clone())
                .collect::<Vec<_>>(),
            vec![work.join("a.md"), work.join("a.md"), work.join("b.md")],
            "siblings ascend by path and a subtree is resolved before its parent"
        );
        assert_eq!(one.imports[0].depth, 1);
        assert_eq!(
            one.imports[1].depth, 2,
            "b.md's import is nested one level deeper"
        );
        assert_eq!(one.imports[2].depth, 1);
        assert!(
            one.bytes.starts_with(b"root\n"),
            "the importing file's own bytes come first: {:?}",
            String::from_utf8_lossy(&one.bytes)
        );

        // A cycle is refused: `a.md` imports `b.md` which imports `a.md`. Both
        // back-edges are named, in resolution order, and the walk terminates.
        std::fs::write(work.join("a.md"), b"ay\n@import b.md\n").expect("rewrite a");
        let cyclic = discover_instruction_source(&work, None).expect("discovered");
        assert_eq!(
            cyclic.refusals,
            vec![
                ImportRefusal::Cycle(work.join("a.md")),
                ImportRefusal::Cycle(work.join("b.md")),
            ],
            "each back-edge is refused by name, never followed"
        );
        assert_eq!(
            cyclic.bytes,
            discover_instruction_source(&work, None)
                .expect("again")
                .bytes,
            "a cyclic graph still resolves to identical bytes"
        );
        // `a.md` is reachable twice (root's own edge and inside `b.md`), so its
        // body appears twice; the back-edge inside it appears zero more times.
        assert_eq!(
            String::from_utf8_lossy(&cyclic.bytes)
                .matches("ay\n")
                .count(),
            2,
            "each accepted edge contributes exactly once"
        );
        // Two accepted edges reach `a.md` (root's own, and `b.md`'s) and each
        // contributes its own header and body; the two refused back-edges
        // contribute neither.
        assert_eq!(
            String::from_utf8_lossy(&cyclic.bytes)
                .matches("# @import a.md")
                .count(),
            2,
            "a refused edge contributes no header"
        );
        assert_eq!(
            cyclic.imports.len(),
            4,
            "four accepted edges, two refused back-edges: {cyclic:?}"
        );

        // A chain deeper than MAX_IMPORT_DEPTH is refused at the cap.
        let deep = temp.0.join("deep");
        std::fs::create_dir_all(&deep).expect("create deep");
        std::fs::write(deep.join("AGENTS.md"), b"@import c0.md\n").expect("write root");
        for i in 0..(MAX_IMPORT_DEPTH + 2) {
            std::fs::write(
                deep.join(format!("c{i}.md")),
                format!("@import c{}.md\n", i + 1),
            )
            .expect("write chain");
        }
        let capped = discover_instruction_source(&deep, None).expect("discovered");
        // `AGENTS.md` is depth 0, so `c0.md` is depth 1 and `c8.md` is depth 8;
        // `c8.md`'s edge on `c9.md` would be depth 9 and is the refusal.
        assert_eq!(
            capped.refusals,
            vec![ImportRefusal::DepthCap {
                path: deep.join("c8.md"),
                depth: MAX_IMPORT_DEPTH + 1,
            }],
            "the cap refuses the first edge past MAX_IMPORT_DEPTH"
        );
        assert_eq!(capped.imports.len(), MAX_IMPORT_DEPTH);
        // Post-order, so the deepest accepted import is recorded first and every
        // depth from 1 to the cap is present exactly once.
        assert_eq!(
            capped.imports.first().map(|i| (i.path.clone(), i.depth)),
            Some((deep.join("c7.md"), MAX_IMPORT_DEPTH)),
            "the deepest accepted import sits at MAX_IMPORT_DEPTH"
        );
        assert_eq!(
            capped.imports.iter().map(|i| i.depth).collect::<Vec<_>>(),
            (1..=MAX_IMPORT_DEPTH).rev().collect::<Vec<_>>(),
            "one accepted import per depth, recorded deepest first"
        );

        // A target outside the instruction file's own directory is refused: an
        // `AGENTS.md` must not be able to inline the operator's ssh key.
        let escape = temp.0.join("escape");
        std::fs::create_dir_all(&escape).expect("create escape");
        std::fs::write(escape.join("AGENTS.md"), b"@import ../secret.md\n").expect("write root");
        std::fs::write(temp.0.join("secret.md"), b"ssh-rsa AAAA\n").expect("write secret");
        let jailed = discover_instruction_source(&escape, None).expect("discovered");
        assert_eq!(
            jailed.refusals,
            vec![ImportRefusal::OutsideRoot(temp.0.join("secret.md"))]
        );
        assert_eq!(
            jailed.bytes, b"@import ../secret.md\n",
            "no bytes escaped the root"
        );
    }

    #[test]
    fn changed_import_derives_instructions_changed() {
        let temp = test_dir("derive");
        let work = temp.0.join("work");
        std::fs::create_dir_all(&work).expect("create work");
        std::fs::write(work.join("AGENTS.md"), b"rules\n@import VOICE.md\n").expect("write agents");
        std::fs::write(work.join("VOICE.md"), b"voice v1\n").expect("write voice v1");

        let stable = crate::prompt::StablePrefix::new("sys", &[]);
        let before = crate::emission::projection::project_with_instruction_source(
            &stable,
            &[],
            discover_instruction_source(&work, None).as_ref(),
            None,
        );
        // The importing file is untouched; only the imported file moves.
        std::fs::write(work.join("VOICE.md"), b"voice v2\n").expect("write voice v2");
        let after = crate::emission::projection::project_with_instruction_source(
            &stable,
            &[],
            discover_instruction_source(&work, None).as_ref(),
            None,
        );

        let diff = before
            .shape("model_h", "ctx", 0)
            .diff(&after.shape("model_h", "ctx", 0));
        assert_eq!(
            diff.cause,
            Some(telos_core::cache::BreakCause::InstructionsChanged),
            "an edited import is an instructions change, never an append: {diff:?}"
        );
        assert_ne!(
            diff.cause,
            Some(telos_core::cache::BreakCause::ContentAppended),
            "a changed import MUST NOT read as a tail append"
        );
    }

    #[test]
    fn ancestor_walk_yields_root_first_with_provenance() {
        let temp = test_dir("ancestors");
        let root = temp.0.join("root");
        let mid = root.join("sub");
        let work = mid.join("deep");
        std::fs::create_dir_all(&work).expect("create work");
        // The root's own block carries a declared import, so the ancestor block
        // is resolved by the same code as any other: the walk adds directories,
        // never a second resolution rule.
        std::fs::write(root.join("AGENTS.md"), b"root rules\n@import VOICE.md\n")
            .expect("write root agents");
        std::fs::write(root.join("VOICE.md"), b"root voice\n").expect("write root voice");
        std::fs::write(mid.join("AGENTS.md"), b"sub rules\n").expect("write sub agents");

        let chain = discover_instruction_chain(&work, &root, None);
        assert_eq!(chain.root, root);
        assert!(
            chain.refusals.is_empty(),
            "nothing above this root carries an instruction file: {chain:?}"
        );
        assert_eq!(
            chain
                .blocks
                .iter()
                .map(|b| b.path.clone())
                .collect::<Vec<_>>(),
            vec![root.join("AGENTS.md"), mid.join("AGENTS.md")],
            "root first, then the nested block: a deeper AGENTS.md refines the one above"
        );
        // Every block carries its own provenance, not the chain's.
        let directories: Vec<&Path> = chain
            .blocks
            .iter()
            .map(|b| b.path.parent().expect("block has a directory"))
            .collect();
        assert_eq!(directories, vec![&root, &mid]);
        for block in &chain.blocks {
            assert_eq!(block.scope, InstructionScope::Project);
            assert_eq!(block.sha256, sha256_hex(&block.bytes));
        }
        assert_eq!(
            chain.blocks[0]
                .imports
                .iter()
                .map(|i| i.path.clone())
                .collect::<Vec<_>>(),
            vec![root.join("VOICE.md")],
            "the ancestor block resolved its own import, jailed to its own directory"
        );
        assert!(
            String::from_utf8_lossy(&chain.blocks[0].bytes).contains("root voice"),
            "the ancestor block's bytes carry the resolved import: {:?}",
            String::from_utf8_lossy(&chain.blocks[0].bytes)
        );

        // The order is positional, not filesystem order: two calls agree.
        let again = discover_instruction_chain(&work, &root, None);
        assert_eq!(chain, again, "the same tree yields the same chain");

        // The single-directory view is this walk with the root set to the work
        // dir, so the walk is the path every caller already takes and the
        // one-directory answer is unchanged by it.
        assert!(
            discover_instruction_source(&work, None).is_none(),
            "the work dir carries no instruction file of its own: the walk is what finds \
             the ones above it"
        );
        let mid_only = discover_instruction_source(&mid, None).expect("mid carries one");
        assert_eq!(mid_only.path, mid.join("AGENTS.md"));
        assert_eq!(
            discover_instruction_chain(&mid, &mid, None).blocks,
            vec![mid_only],
            "the single-directory view is this walk with the root set to the work dir, so \
             every existing caller already runs the walk"
        );
    }

    #[test]
    fn instruction_above_the_root_is_refused_by_name() {
        let temp = test_dir("above-root");
        let root = temp.0.join("root");
        let work = root.join("sub");
        std::fs::create_dir_all(&work).expect("create work");
        std::fs::write(temp.0.join("AGENTS.md"), b"above the root\n").expect("write above");
        std::fs::write(root.join("AGENTS.md"), b"root rules\n").expect("write root");
        std::fs::write(work.join("CLAUDE.md"), b"sub rules\n").expect("write sub");

        let chain = discover_instruction_chain(&work, &root, None);
        assert_eq!(
            chain
                .blocks
                .iter()
                .map(|b| b.path.clone())
                .collect::<Vec<_>>(),
            vec![root.join("AGENTS.md"), work.join("CLAUDE.md")],
            "the bounded chain only: root first, then the work dir's own file"
        );
        // The refusal list is every ancestor the walk still looked at, and the
        // walk looks at every one up to the filesystem root. The claim under
        // test is about this tree, so the assertion is scoped to it: the file
        // above this root is named, and nothing inside the root is.
        let named: Vec<&InstructionRefusal> = chain
            .refusals
            .iter()
            .filter(|r| refused_path(r).starts_with(&temp.0))
            .collect();
        assert_eq!(
            named,
            vec![&InstructionRefusal::AboveRoot(temp.0.join("AGENTS.md"))],
            "the file above the root is named, not read"
        );
        assert!(
            chain.blocks.iter().all(|b| b.path.starts_with(&root)),
            "every block is inside the root: {:?}",
            chain
                .blocks
                .iter()
                .map(|b| b.path.clone())
                .collect::<Vec<_>>()
        );
        let joined: Vec<u8> = chain.blocks.iter().flat_map(|b| b.bytes.clone()).collect();
        assert!(
            !String::from_utf8_lossy(&joined).contains("above the root"),
            "no bytes from above the root entered a block: {:?}",
            String::from_utf8_lossy(&joined)
        );

        // The home candidates are not a way around the refusal: the chain is in
        // scope, so a home file is never consulted.
        let home = temp.0.join("home");
        std::fs::create_dir_all(&home).expect("create home");
        std::fs::write(home.join("AGENTS.md"), b"home rules\n").expect("write home");
        assert_eq!(
            discover_instruction_chain(&work, &root, Some(&home))
                .blocks
                .len(),
            2,
            "a bounded chain is in scope: the home file is not added to it"
        );

        // A work dir outside the root is a named refusal and contributes no
        // block, so a wrong root cannot quietly narrow the instructions.
        let elsewhere = temp.0.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).expect("create elsewhere");
        std::fs::write(elsewhere.join("AGENTS.md"), b"elsewhere\n").expect("write elsewhere");
        let outside = discover_instruction_chain(&elsewhere, &root, Some(&home));
        assert!(
            outside.blocks.is_empty(),
            "no block from outside the root: {outside:?}"
        );
        assert_eq!(
            outside.refusals.first(),
            Some(&InstructionRefusal::OutsideRoot {
                work_dir: elsewhere.clone(),
                root: root.clone(),
            }),
            "the work dir outside the root is named first"
        );
        let outside_named: Vec<&InstructionRefusal> = outside
            .refusals
            .iter()
            .filter(|r| refused_path(r).starts_with(&temp.0))
            .collect();
        assert_eq!(
            outside_named,
            vec![
                &outside.refusals[0],
                &InstructionRefusal::AboveRoot(elsewhere.join("AGENTS.md")),
                &InstructionRefusal::AboveRoot(temp.0.join("AGENTS.md")),
            ],
            "with no bounded chain, every candidate this tree owns is named, nearest first"
        );
        assert!(
            !outside_named
                .iter()
                .any(|r| refused_path(r) == home.join("AGENTS.md")),
            "the home file is not a refusal: it was never a candidate"
        );
    }

    /// The path a refusal names, whichever arm it is.
    fn refused_path(refusal: &InstructionRefusal) -> &Path {
        match refusal {
            InstructionRefusal::AboveRoot(path) => path.as_path(),
            InstructionRefusal::OutsideRoot { work_dir, .. } => work_dir.as_path(),
        }
    }
}
