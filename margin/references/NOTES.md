# references/

Not committed. Two third-party reference checkouts that were read while `margin/` was built,
[alphaXiv/OpenResearch](https://github.com/alphaXiv/OpenResearch) (MIT) and
[ianalloway/solvent-agent](https://github.com/ianalloway/solvent-agent) (MIT), were read in place and never
copied: no file from either is in this tree, and `.gitignore` keeps `references/OpenResearch/` and
`references/solvent-agent/` out of any commit. `margin/` uses the ideas (isolated worktrees per research
agent; a budget gate before each job) through its own code.
