# PR #23: mattermost-bot on servelet; telos-policy authorize_offloaded (Send)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-26T03:53:40Z
- Merged: 2026-11-26T03:53:46Z
- Closed: 2026-11-26T03:53:46Z
- URL: https://github.com/webfold-ai/telos/pull/23
- Head: yokoszn/authorize-send @ 5715f914fd8bc16a1616f5563662cfb1c5350510
- Base: main

## Body

The bot was on axum; the org rule is servelet only. Ported routes, bearer check (before body read) and server to servelet-router/servelet-h1 at 88747089.

servelet handlers need Send futures, and PolicyEngine::authorize is not Send (zen-engine 2.1.8 holds Rc<RefCell<..>>). New PolicyEngine::authorize_offloaded(self: Arc<Self>, ..) is the single Send form; a failed task is a denial. The earlier per-bot spawn_blocking is gone.

Tests: 11 in the bot (incl. real socket via servelet-h1), telos-policy lib 28. Negative controls: non-Send form fails to compile in the spawn test; skipping the bearer check and forcing allowed=true each turn a test red.

Not changed: a proposal with an empty rollback is allowed by the gate (seen in a probe); that is policy behaviour, not this port.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
