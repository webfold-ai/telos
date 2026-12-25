#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["tomlkit>=0.13,<1"]
# ///
"""Migrate the retired memory launcher to the installed memoryfold MCP server.

The maintained server is iotadb's src/bin/memoryfold_mcp.rs. It consumes
MEMORYFOLD_STORE, not the retired worktree variable. No storage override is
generated: the installed server keeps its existing canonical default store.
Run without --apply to verify the candidate without changing the configuration.
"""

from __future__ import annotations

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import tempfile
import time
import tomllib

import tomlkit
from tomlkit.exceptions import TOMLKitError


LEGACY_SERVER = "ptyktos-memoryd"
LEGACY_WORKTREE = "PTYKTOS_WORKTREE"
SERVER = "memoryfold"


class MigrationError(RuntimeError):
    """A migration refused to replace configuration or accept a broken server."""


def generated_server(command: str) -> dict[str, str]:
    return {"command": command}


def migrate_text(text: str, command: str) -> str:
    """Edit only the retired server table; preserve every unrelated TOML item."""
    document = tomlkit.parse(text)
    before = tomllib.loads(text)
    servers = document.get("mcp_servers")
    if servers is None or LEGACY_SERVER not in servers:
        if before.get("mcp_servers", {}).get(SERVER) == generated_server(command):
            return text
        raise MigrationError("No retired memory-server entry was found")
    legacy = before["mcp_servers"][LEGACY_SERVER]
    if set(legacy) - {"command", LEGACY_WORKTREE}:
        raise MigrationError("Retired server has additional settings that need a verified mapping")
    if SERVER in servers:
        # An existing installation belongs to the user, even if our desired
        # configuration would be simpler. Never replace its command or secrets.
        if before["mcp_servers"][SERVER] != generated_server(command):
            raise MigrationError("An existing memoryfold configuration would be overwritten")
    else:
        table = tomlkit.table()
        table.add("command", command)
        servers[SERVER] = table
    del servers[LEGACY_SERVER]
    result = tomlkit.dumps(document)
    expected = dict(before)
    expected["mcp_servers"] = dict(before["mcp_servers"])
    del expected["mcp_servers"][LEGACY_SERVER]
    expected["mcp_servers"][SERVER] = generated_server(command)
    if tomllib.loads(result) != expected:
        raise MigrationError("An unrelated configuration value changed")
    return result


def _responses(command: str, directory: Path, requests: list[dict]) -> dict[int, dict]:
    environment = {
        "PATH": os.defpath,
        "HOME": str(directory),
        "XDG_DATA_HOME": str(directory / "xdg"),
        "MEMORYFOLD_STORE": str(directory / "probe-store"),
    }
    process = subprocess.run(
        [command],
        input="".join(json.dumps(request) + "\n" for request in requests),
        text=True,
        capture_output=True,
        env=environment,
        timeout=20,
        check=False,
    )
    if process.returncode != 0:
        raise MigrationError("The memory server failed its isolated protocol probe")
    try:
        replies = [json.loads(line) for line in process.stdout.splitlines() if line.strip()]
        return {reply["id"]: reply for reply in replies if "id" in reply}
    except (ValueError, KeyError, TypeError) as error:
        raise MigrationError("The memory server did not return JSON-RPC replies") from error


def _tool_result(reply: dict) -> dict:
    result = reply.get("result", {})
    if "structuredContent" in result:
        return result["structuredContent"]
    try:
        return json.loads(result["content"][0]["text"])
    except (KeyError, IndexError, ValueError, TypeError) as error:
        raise MigrationError("The memory tool did not return a structured result") from error


def probe_server(command: str) -> None:
    """Prove identity, tool availability and durable recall after a process restart."""
    binary = Path(command)
    if not binary.is_absolute() or not binary.is_file() or not os.access(binary, os.X_OK):
        raise MigrationError("The memory server command must be an installed executable path")
    initialize = {
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "config-migration-probe", "version": "1"}},
    }
    initialized = {"jsonrpc": "2.0", "method": "notifications/initialized"}
    nonce = f"synthetic migration probe {time.time_ns()}"
    with tempfile.TemporaryDirectory(prefix="peregrine-memory-probe-") as directory:
        root = Path(directory)
        first = _responses(command, root, [initialize, initialized, {
            "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {},
        }, {
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "memory_record", "arguments": {
                "text": nonce, "scope": "migration-test", "source": "synthetic",
            }},
        }])
        if first.get(1, {}).get("result", {}).get("serverInfo", {}).get("name") != SERVER:
            raise MigrationError("The executable is not the memoryfold MCP server")
        tools = {tool["name"] for tool in first.get(2, {}).get("result", {}).get("tools", [])}
        if not {"memory_record", "memory_recall", "memory_forget"} <= tools:
            raise MigrationError("The memory server is missing its memory tools")
        if _tool_result(first.get(3, {})).get("durable") is not True:
            raise MigrationError("The synthetic memory was not persisted")
        second = _responses(command, root, [initialize, initialized, {
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {"name": "memory_recall", "arguments": {
                "query": nonce, "scope": "migration-test", "limit": 1,
            }},
        }])
        memories = _tool_result(second.get(4, {})).get("memories", [])
        if not any(memory.get("text") == nonce for memory in memories):
            raise MigrationError("The synthetic memory was not recalled after restart")
        # Both installed file-based and current directory-based journals must
        # stay under this isolated override, never in the user's real store.
        if not (root / "probe-store").exists():
            raise MigrationError("The server did not consume the isolated storage override")


def validate_codex(text: str, codex: str) -> None:
    """Use the installed non-agent strict configuration validator without printing config."""
    with tempfile.TemporaryDirectory(prefix="peregrine-codex-config-") as directory:
        config = Path(directory) / "config.toml"
        descriptor = os.open(config, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, "w") as stream:
            stream.write(text)
        environment = dict(os.environ)
        environment["CODEX_HOME"] = directory
        process = subprocess.run(
            [codex, "app-server", "--strict-config", "--print-startup-config"],
            text=True, capture_output=True, env=environment, timeout=30, check=False,
        )
        try:
            response = json.loads(process.stdout)
        except ValueError as error:
            raise MigrationError("Codex did not return its configuration validation result") from error
        if process.returncode != 0 or "error" in response:
            raise MigrationError("The candidate failed installed Codex strict configuration validation")


def fingerprint(path: Path) -> tuple:
    metadata = path.lstat()
    if not stat.S_ISREG(metadata.st_mode):
        raise MigrationError("The configuration must be a regular file")
    return (metadata.st_dev, metadata.st_ino, metadata.st_mtime_ns,
            metadata.st_mode, metadata.st_uid, metadata.st_gid,
            hashlib.sha256(path.read_bytes()).digest())


def replace_checked(path: Path, before: bytes, after: bytes, expected: tuple) -> None:
    """Back up and replace only the version that was validated; retain private modes."""
    if fingerprint(path) != expected or path.read_bytes() != before:
        raise MigrationError("Configuration changed concurrently; no replacement was made")
    mode = stat.S_IMODE(expected[3])
    if mode & 0o077 or expected[4] != os.geteuid():
        raise MigrationError("Configuration permissions or ownership are not private to this user")
    descriptor, temporary = tempfile.mkstemp(prefix=".codex-memory-", dir=path.parent)
    try:
        os.fchmod(descriptor, mode)
        with os.fdopen(descriptor, "wb") as stream:
            stream.write(after)
            stream.flush()
            os.fsync(stream.fileno())
        backup = path.with_name(path.name + f".backup-memory-migration-{time.time_ns()}")
        backup_descriptor = os.open(backup, os.O_WRONLY | os.O_CREAT | os.O_EXCL, mode)
        with os.fdopen(backup_descriptor, "wb") as stream:
            stream.write(before)
            stream.flush()
            os.fsync(stream.fileno())
        if fingerprint(path) != expected or path.read_bytes() != before:
            raise MigrationError("Configuration changed concurrently; no replacement was made")
        os.replace(temporary, path)
        parent_descriptor = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(parent_descriptor)
        finally:
            os.close(parent_descriptor)
    finally:
        Path(temporary).unlink(missing_ok=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=Path.home() / ".codex/config.toml")
    parser.add_argument("--server-command", default=shutil.which("memoryfold-mcp"))
    parser.add_argument("--codex-command", default=shutil.which("codex"))
    parser.add_argument("--apply", action="store_true")
    arguments = parser.parse_args()
    if not arguments.server_command or not arguments.codex_command:
        raise MigrationError("Install the maintained memoryfold MCP and Codex executables first")
    path = arguments.config
    with path.open("rb") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        expected = fingerprint(path)
        before = path.read_bytes()
        after = migrate_text(before.decode(), arguments.server_command).encode()
        validate_codex(after.decode(), arguments.codex_command)
        probe_server(arguments.server_command)
        changed = before != after
        if arguments.apply and changed:
            replace_checked(path, before, after, expected)
    print(json.dumps({"changed": changed, "applied": arguments.apply and changed,
                      "strict_config_valid": True, "durable_memory_probe": True}))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (MigrationError, OSError, ValueError, TOMLKitError, subprocess.TimeoutExpired) as error:
        # Parser/process errors can contain configuration values; report the
        # exception type rather than echoing private input or subprocess output.
        print(json.dumps({"error": type(error).__name__, "applied": False}))
        raise SystemExit(1) from None
