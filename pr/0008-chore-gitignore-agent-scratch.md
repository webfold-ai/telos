# PR #8: chore: gitignore agent scratch

- Author: yokoszn
- State: closed (merged)
- Created: 2026-10-14T13:01:17Z
- Merged: 2026-10-14T13:37:30Z
- Closed: 2026-10-14T13:37:30Z
- URL: https://github.com/webfold-ai/telos/pull/8
- Head: yokoszn/agent-scratch-gitignore @ 0a3b6f88fb063f2df54241acf7512ecfa4fb1ea4
- Base: main

## Body

Drift prevention: the pre-PR gate refuses .harness/, .box/, .cache/, __pycache__/, *.log in the staged set (see AGENTS.md). The harness-engine working dir (.harness/) and one-shot agent scratch (.box/) are local-only, never committed.

## Reviews (0)

## Review comments (0)

## Issue comments (1)

### chatgpt-codex-connector[bot] - 2026-10-14T13:01:22Z

You have reached your Codex usage limits for code reviews. You can see your limits in the [Codex usage dashboard](https://chatgpt.com/codex/cloud/settings/usage).
To continue using code reviews, you can upgrade your account or add credits to your account and enable them for code reviews in your [settings](https://chatgpt.com/codex/cloud/settings/code-review).
