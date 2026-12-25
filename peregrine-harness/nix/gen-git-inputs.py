#!/usr/bin/env python3
"""Print the flake inputs for every git source in a Cargo.lock (Orca item 217).

    python3 nix/gen-git-inputs.py Cargo.lock > git-inputs.txt

Paste the two blocks into flake.nix (the `inputs` attribute set and the `gitInputs` argument of
`mkRustFlake`), run `nixfmt-rfc-style flake.nix` and `nix flake lock`, whenever Cargo.lock changes.
One entry is hand-written and not printed here: `gitInputs` ends with the guardfold vendoring copy
(see the comment in flake.nix).

Why inputs at all: the build layer (caretaker-nix, `nix/lib/pipeline.nix`, `overrideVendorGitCheckoutFor`)
vendors the dependency graph without touching the network and without a credential, so every git source the
lockfile names must be a flake input pinned by rev and narHash. It refuses a source with no input, and an
input pinned at another rev, so a forgotten input is an evaluation error, never a silent fetch.

One input per distinct (repository, rev), named `<repository>-<first 8 hex of the rev>`: one workspace can
lock the same repository at several revisions. The key in `gitInputs` is the source Cargo.lock wrote, minus
the `git+` prefix, the `?rev=` query and a trailing `.git` (caretaker-nix's `normUrl`): `<url>#<rev>`.

Retired organisation names (`Ptyktos/`) are fetched from where GitHub redirects them (`webfold-ai/`); the
key keeps the spelling Cargo.lock has, because that is what the build layer matches against.
"""

from __future__ import annotations

import sys
import tomllib

# URLs as Cargo.lock spells them -> where the repository lives now.
REDIRECTS = {"https://github.com/Ptyktos/": "https://github.com/webfold-ai/"}


def git_sources(lock: tomllib.TOMLDocument) -> list[tuple[str, str]]:
    sources = set()
    for package in lock["package"]:
        source = package.get("source", "")
        if not source.startswith("git+"):
            continue
        body = source[len("git+") :]
        url = body.split("#", 1)[0].split("?", 1)[0]
        rev = body.rsplit("#", 1)[-1]
        sources.add((lock_url(url), rev))
    return sorted(sources)


def fetch_url(url: str) -> str:
    for old, new in REDIRECTS.items():
        if url.startswith(old):
            return new + url[len(old) :]
    return url


def lock_url(url: str) -> str:
    """The key caretaker-nix matches against: the lock's URL with a trailing `.git` removed (its `normUrl`)."""
    return url.removesuffix(".git")


def input_name(url: str, rev: str) -> str:
    repository = fetch_url(url).rstrip("/").rsplit("/", 1)[-1].removesuffix(".git")
    stem = f"{repository}-{rev[:8]}"
    return "".join(c if c.isalnum() or c == "-" else "-" for c in stem)


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print(f"usage: {argv[0]} <Cargo.lock>", file=sys.stderr)
        return 2
    with open(argv[1], "rb") as handle:
        sources = git_sources(tomllib.load(handle))

    print("# --- flake inputs: one per (repository, rev) in Cargo.lock ---")
    for url, rev in sources:
        print(f"    {input_name(url, rev)} = {{")
        print(f'      url = "git+{fetch_url(url)}?rev={rev}&shallow=1";')
        print("      flake = false;")
        print("    };")

    print()
    print("# --- gitInputs: the Cargo.lock source (git+ and ?rev= removed) -> the input ---")
    for url, rev in sources:
        print(f'      "{url}#{rev}" = inputs.{input_name(url, rev)};')

    print(f"# {len(sources)} git sources", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
