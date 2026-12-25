# Peregrine

> **In this repository.** This directory is vendored from [zeronsh/peregrine](https://github.com/zeronsh/peregrine) (MIT; see `LICENSE`). Here, nothing connects to a hosted service by default: sync, sign-in and update checks are off until you set `PEREGRINE_EDGE_URL` (an edge you run) and, for sign-in, `PEREGRINE_WORKOS_CLIENT_ID`; update checks need `PEREGRINE_EDGE_URL` or `PEREGRINE_RELEASES_URL`. The install commands below fetch the upstream project's own releases from its own site; to build from this repository, follow the repository README.

Control your coding agents (Claude Code, Codex, Cursor, Devin, Grok, Hermes, Pi, Antigravity) locally by default, with optional multi-device sync.

*English | [简体中文](README.zh-CN.md)*

![Peregrine driving a Claude Code session with a live branch diff sidebar](docs/assets/app-screenshot.jpg)

Every device runs a small engine that stores sessions on that device. A new installation starts in local-only mode without an account or a network connection.

## Install and run locally (Linux)

```bash
curl -fsSL https://peregrine.sh/install.sh | sh
peregrine status
```

The installer starts the daemon immediately and keeps it running across reboots. No sign-in or sync configuration is required.

The desktop sidebar browser also needs the [Linux browser runtime](docs/reference/linux-browser.md).

Day-to-day:

```bash
peregrine status      # local/synced mode and engine status
peregrine update      # update to the latest release
peregrine daemon start|stop|restart|status
```

## Optional multi-device sync

Sign in only when you want to open your account's synced workspace. Authentication changes the profile selected by the next engine start, so stop the daemon before changing it:

```bash
peregrine daemon stop
peregrine login
peregrine daemon start
```

You can then start an agent on one synced device and follow or drive it from another. An always-on machine such as a VPS can keep those agents working after you close your laptop.

Devices signed in to the same synced account are trusted with remote workspace access. A device controlling a workspace on another device can list, read, and write its files; enabling `Show ignored files` also makes gitignored files such as `.env` available remotely. `.git` is always excluded. Only sign in devices you trust with the full contents of your workspaces.

Signing in does not upload, move, or import existing local sessions. Local sessions and their attachments remain under the local profile and reappear when you return to local-only mode:

```bash
peregrine daemon stop
peregrine logout
peregrine daemon start
```

`peregrine login` and `peregrine logout` refuse to modify credentials while an engine owns the data directory. The desktop app follows the same next-restart profile boundary.

On macOS: use the desktop release, or build `peregrine` from source and run `peregrine daemon install` to install the launchd service.

On Windows: run the `peregrine-<version>-windows-x86_64-setup.exe` installer from the [latest release](https://github.com/zeronsh/peregrine/releases/latest). It installs for your user without administrator rights, adds Peregrine to the Start menu, and appears in Settings → Apps for uninstalling. A portable ZIP is also published; keep `peregrine-update.json` beside `peregrine.exe` for in-app updates. See the [development notes](docs/reference/windows-development.md) for source builds.

## Updates

Update checks are **off** unless a feed is configured (`PEREGRINE_EDGE_URL` or `PEREGRINE_RELEASES_URL`). With a feed, the desktop app checks when it starts, every hour while it runs, and when you come back to it after the machine slept, and the sidebar offers **Update ready** when a newer version exists. The background download and install on quit happen only with `PEREGRINE_AUTO_UPDATE=1`. Check by hand with **Peregrine → Check for Updates…** on macOS, or **Check for updates** in the account menu (bottom of the sidebar) on Windows and Linux.

Linux desktop installs from the release tarball's `install.sh` use the same `~/.zeron/app` layout as the curl installer, so they update in place too. A daemon installed as a service restarts into a newer installed version once no agent run or terminal is active; `peregrine update` updates headless installs on demand.

## Sponsors

Thank you to [The Context Company](https://www.thecontextcompany.com/) for sponsoring Peregrine.

You can help fund Peregrine's development too. Individuals and companies are welcome to [become a sponsor on GitHub](https://github.com/sponsors/zeronsh).

---

Developing or curious how it works? [![Ask DeepWiki](https://deepwiki.com/badge.svg)](https://deepwiki.com/zeronsh/peregrine) or check out [ARCHITECTURE.md](ARCHITECTURE.md).

Licensed under the [MIT License](LICENSE).
