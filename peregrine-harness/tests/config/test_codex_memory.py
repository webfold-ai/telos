"""The migration must fix launch wiring while retaining unrelated private bytes."""

import importlib.util
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import tomllib
import unittest


SCRIPT = Path(__file__).resolve().parents[2] / "scripts/repair_codex_memory.py"
SPEC = importlib.util.spec_from_file_location("repair_codex_memory", SCRIPT)
migration = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(migration)

COMMAND = "/opt/webfold/bin/memoryfold-mcp"
LEGACY = '''[mcp_servers.ptyktos-memoryd]
command = "python3 /retired/ptyktos_memoryd.py"
PTYKTOS_WORKTREE = "/retired/worktree"
'''


class ConfigMigrationTests(unittest.TestCase):
    def test_generated_entry_launches_one_executable_without_an_unconsumed_variable(self):
        result = tomllib.loads(migration.migrate_text(LEGACY, COMMAND))
        self.assertEqual(result["mcp_servers"], {"memoryfold": {"command": COMMAND}})

    def test_unrelated_secret_bytes_comments_and_multiline_strings_survive(self):
        unrelated = '''# Retain this comment and spacing.
model = "test-model"
secret = ''' + "'''" + '''unchanged
[mcp_servers.ptyktos-memoryd]
not a real table
''' + "'''" + '''

[mcp_servers.other]
url = 'https://example.invalid/private?token=synthetic-secret'
http_headers = { Authorization = "Bearer synthetic-secret" } # retain

'''
        result = migration.migrate_text(unrelated + LEGACY, COMMAND)
        self.assertTrue(result.startswith(unrelated))
        before = tomllib.loads(unrelated)
        after = tomllib.loads(result)
        self.assertEqual(after["secret"], before["secret"])
        self.assertEqual(after["mcp_servers"]["other"], before["mcp_servers"]["other"])

    def test_existing_canonical_configuration_is_not_overwritten(self):
        text = LEGACY + '''
[mcp_servers.memoryfold]
command = "/custom/memoryfold-mcp"
env = { MEMORYFOLD_STORE = "/custom/store" }
'''
        with self.assertRaises(migration.MigrationError):
            migration.migrate_text(text, COMMAND)

    def test_mcp_tables_can_be_interleaved_with_unrelated_sections(self):
        text = LEGACY + '''
[profiles.local]
model = "test-model"

[mcp_servers.other]
command = "/other/server"
'''
        result = tomllib.loads(migration.migrate_text(text, COMMAND))
        self.assertEqual(result["profiles"]["local"], {"model": "test-model"})
        self.assertEqual(result["mcp_servers"]["other"], {"command": "/other/server"})
        self.assertEqual(result["mcp_servers"]["memoryfold"], {"command": COMMAND})
        self.assertNotIn(migration.LEGACY_SERVER, result["mcp_servers"])

    def test_equal_existing_entry_is_preserved_and_migration_is_idempotent(self):
        existing = '\n[mcp_servers.memoryfold]\ncommand = "' + COMMAND + '" # retain\n'
        once = migration.migrate_text(LEGACY + existing, COMMAND)
        self.assertIn(existing.strip(), once)
        self.assertEqual(migration.migrate_text(once, COMMAND), once)

    def test_unmapped_legacy_settings_are_not_silently_discarded(self):
        with self.assertRaises(migration.MigrationError):
            migration.migrate_text(LEGACY + 'env = { PRIVATE_SETTING = "synthetic" }\n', COMMAND)

    def test_concurrent_edit_prevents_replacement(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "config.toml"
            path.write_bytes(LEGACY.encode())
            path.chmod(0o600)
            expected = migration.fingerprint(path)
            changed = b'# another editor\n' + LEGACY.encode()
            path.write_bytes(changed)
            with self.assertRaises(migration.MigrationError):
                migration.replace_checked(path, LEGACY.encode(), b"replacement", expected)
            self.assertEqual(path.read_bytes(), changed)
            self.assertEqual(list(path.parent.glob("*.backup-*")), [])

    def test_replacement_retains_private_mode_and_a_byte_exact_private_backup(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "config.toml"
            before = (LEGACY + '\n[private]\nsecret = "synthetic-secret"\n').encode()
            path.write_bytes(before)
            path.chmod(0o600)
            after = migration.migrate_text(before.decode(), COMMAND).encode()
            migration.replace_checked(path, before, after, migration.fingerprint(path))
            self.assertEqual(path.read_bytes(), after)
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
            backups = list(path.parent.glob("*.backup-memory-migration-*"))
            self.assertEqual(len(backups), 1)
            self.assertEqual(backups[0].read_bytes(), before)
            self.assertEqual(stat.S_IMODE(backups[0].stat().st_mode), 0o600)
            self.assertEqual(tomllib.loads(after.decode())["private"]["secret"], "synthetic-secret")

    def test_symlink_config_cannot_redirect_the_write(self):
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / "target"
            target.write_text(LEGACY)
            link = Path(directory) / "config.toml"
            link.symlink_to(target)
            with self.assertRaises(migration.MigrationError):
                migration.fingerprint(link)
            self.assertEqual(target.read_text(), LEGACY)

    def test_malformed_private_toml_reports_only_the_error_type(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "config.toml"
            secret = "synthetic-parser-secret-66"
            before = ('secret = "' + secret + '\n' + LEGACY).encode()
            path.write_bytes(before)
            path.chmod(0o600)
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "--config", str(path),
                 "--server-command", sys.executable, "--codex-command", sys.executable,
                 "--apply"],
                capture_output=True, text=True, timeout=10, check=False,
            )
            self.assertEqual(result.returncode, 1)
            self.assertIn('"applied": false', result.stdout)
            self.assertNotIn(secret, result.stdout + result.stderr)
            self.assertNotIn("Traceback", result.stdout + result.stderr)
            self.assertEqual(path.read_bytes(), before)
            self.assertEqual(list(path.parent.glob("*.backup-*")), [])


if __name__ == "__main__":
    unittest.main()
