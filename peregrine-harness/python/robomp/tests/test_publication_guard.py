"""Exercise the host transport without network access, credentials or repository hooks."""
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

from robomp import git_ops as git

HEAD = "a" * 40
REMOTE = "https://github.com/example/project"


class PublicationTest(unittest.TestCase):
    def setUp(self):
        self.kw = dict(branch="topic", token=None, expected_head=HEAD)
        self.repo = Path(".")
        for name in ("rev_parse_head", "_run_git", "subprocess.run"):
            mock = patch.object(git, name) if "." not in name else patch.object(git.subprocess, "run")
            setattr(self, name.split(".")[-1], mock.start())
            self.addCleanup(mock.stop)
        self.rev_parse_head.return_value = HEAD
        self._run_git.side_effect = [
            subprocess.CompletedProcess([], 1, "", ""),
            subprocess.CompletedProcess([], 0, REMOTE + "\n", ""),
            subprocess.CompletedProcess([], 0, "", ""),
            subprocess.CompletedProcess([], 0, "", ""),
        ]

    def test_denied_before_push(self):
        self.run.side_effect = FileNotFoundError()
        with self.assertRaises(git.GitCommandError):
            git.push(self.repo, **self.kw)
        self.assertEqual(self._run_git.call_count, 2)

    def test_head_drift(self):
        self.rev_parse_head.return_value = "b" * 40
        with self.assertRaises(git.HeadDriftError):
            git.push(self.repo, **self.kw)
        self._run_git.assert_not_called()

    def test_postcheck_failure_never_reports_success(self):
        self.run.side_effect = [None, subprocess.CalledProcessError(1, [])]
        with self.assertRaises(git.GitCommandError):
            git.push(self.repo, **self.kw)
        self.assertEqual([c.args[0][1] for c in self.run.call_args_list], ["range", "github"])
        args = self._run_git.call_args.args[0]
        self.assertEqual(args[-1], HEAD + ":refs/heads/topic")
        self.assertFalse(any(a.startswith("--force") for a in args))

    def test_remote_drift_blocks_write(self):
        self._run_git.side_effect = [
            subprocess.CompletedProcess([], 1, "", ""),
            subprocess.CompletedProcess([], 0, REMOTE + "\n", ""),
            subprocess.CompletedProcess([], 0, HEAD + "\trefs/heads/topic\n", ""),
        ]
        with self.assertRaisesRegex(git.GitCommandError, "Remote changed"):
            git.push(self.repo, **self.kw)
        self.assertEqual(self._run_git.call_args.args[0][0], "ls-remote")

    def test_release_is_separate(self):
        with self.assertRaises(git.GitCommandError):
            git.push_release(self.repo, tag="v1", **self.kw)
        self._run_git.assert_not_called()


if __name__ == "__main__":
    unittest.main()
