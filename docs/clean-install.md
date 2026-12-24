# Clean installation, upgrade, and uninstall

## Contents

- [Install the desktop app](#install-the-desktop-app)
- [Install the CLI](#install-the-cli)
- [First launch](#first-launch)
- [Platform paths](#platform-paths)
- [Upgrade and downgrade](#upgrade-and-downgrade)
- [Uninstall](#uninstall)
- [Recovery](#recovery)

## Install the desktop app

Download it from the [latest release](https://github.com/lucasbabur/cutokyo/releases/latest).
Every download has a `.sha256` file beside it; `sha256sum -c FILE.sha256` (Linux) or
`shasum -a 256 -c FILE.sha256` (macOS) checks it.

- **Linux, `.deb`:** `sudo apt install ./Cutokyo-Linux.deb`.
- **Linux, AppImage:** `chmod +x Cutokyo-Linux.AppImage`, then open it.
- **macOS (Apple Silicon):** open the `.dmg` and drag Cutokyo to Applications. The
  app is not notarized by Apple yet, so macOS blocks the first launch. Open
  **System Settings → Privacy & Security**, scroll down and choose **Open Anyway**.
- **Windows (x64):** run `Cutokyo-Windows-Setup.exe`. It is not signed by a registered
  publisher yet, so SmartScreen may appear: choose **More info → Run anyway**.

The first launch finds your agents and asks before it changes any of their files.

## Install the CLI

```bash
npm install --global cutokyo
cutokyo version
```

If PowerShell says "running scripts is disabled on this system", that is the Windows
default for every npm command. Type `cutokyo.cmd` instead of `cutokyo`, or use Command
Prompt.

The npm package contains no JavaScript version of Cutokyo: it starts the same native
binary that the release archives hold.

For a direct archive, extract it into a private temporary directory, verify the
binary, and move it to a user-owned executable directory on `PATH`. Do not run
an artifact with elevated privileges. `cutokyo --json version` is a liveness
check; it does not mean configuration, storage, or capture are ready.

## First launch

Preview setup before mutation:

```bash
cutokyo --config-file /optional/path/config.toml \
  --data-dir /optional/path/data setup --dry-run --json
```

A dry-run does not create the config file, data root, or log directory. Applying
setup persists a recovery-intent record before external mutation, creates
private owned directories, and writes a versioned default config only when it is
absent. Repeating setup must not duplicate owned state.

```bash
cutokyo setup
cutokyo config list --show-origin --json
cutokyo doctor --json
```

Treat `version` success as process liveness and `doctor` readiness separately.
An unavailable harness can produce an actionable capability outcome while the
process remains alive.

## Platform paths

Without explicit flags or environment variables, Cutokyo uses the operating
system's native per-user config and data roots through the `directories` crate:

- Linux follows XDG config/data conventions;
- macOS uses the user Application Support/config conventions selected by the
  platform API;
- Windows uses the corresponding per-user known folders.

`CUTOKYO_CONFIG_FILE` and `CUTOKYO_DATA_DIR` override those locations; explicit
CLI flags win over environment values. Only one config file is read. Run
`config list --show-origin` to see defaults, file, environment, and CLI
candidates for every setting.

Do not place the database on a network filesystem or cloud-synchronized folder.
Keep full-disk encryption enabled. Cutokyo's own [encryption](encryption.md) is
off until you turn it on, and does not cover your agents' files.

## Upgrade and downgrade

Before upgrade:

1. drain the spool;
2. run `doctor` and save only a reviewed diagnostic bundle if needed;
3. create an online backup with `cutokyo backup`;
4. verify its receipt;
5. install and checksum the new artifact;
6. rerun `version` and `doctor`.

On Linux and macOS, hooks and the search server run a copy of the CLI at
`<data dir>/bin/cutokyo`. The first command you run after updating only the CLI, such
as `doctor`, replaces an older copy. Restart open agents so their search server starts
from it.

That first command also registers the `cutokyo-search` MCP server in Claude Code, Codex,
OpenCode and Antigravity, whichever are installed, as `setup` does and as the desktop app
does each time it starts. It is skipped after `cutokyo mcp disable` or `cutokyo uninstall`,
and when your agents already search another data directory. With `--data-dir`,
`--config-file` or their environment variables, run `cutokyo mcp enable` once; updates
then keep it registered there.

Database migrations are forward-only. A newer binary may migrate an older
schema; an old binary refuses a newer schema rather than opening it best-effort.
Derived projection version changes rebuild derived data. Every released spool
format remains readable. Keep the verified pre-upgrade backup and binary until
the new version passes integrity and readiness checks.

## Uninstall

Run the application use case before removing the executable:

```bash
cutokyo uninstall --json
```

Uninstall is repeatable. Missing or already-removed owned setup state is a
successful no-op. It removes each harness's Cutokyo capture integration (Claude
Code, Codex and Antigravity hooks, the OpenCode plugin), the `cutokyo-search` MCP entry, and
Cutokyo-owned setup metadata, so nothing is left calling the removed executable.
It must preserve the configuration file, database/history, neighboring
user-owned entries, and unrelated harness configuration. A never-activated install must be
removable without inventing recovery state.

Delete retained history or the config/data roots only as a separate deliberate
action after reviewing backups and the deletion limits in
[`privacy.md`](privacy.md). Removing package files is not secure data erasure.

## Recovery

If setup or uninstall is interrupted, do not manually delete its recovery
record. Preserve the target files, run `doctor`, and retry the same operation.
Atomic writes recheck the source bytes before publication so a concurrent user
edit wins instead of being overwritten. Symlink and non-regular targets are
refused.

For a failed release installation, restore the previously checksummed binary and
follow [`release/recovery.md`](release/recovery.md). For support, share the
command, safe error code, doctor output, versions, and a reviewed diagnostic
bundle—not raw history or database files.
