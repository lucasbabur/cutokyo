# T3 Code

T3 Code is an app that runs Claude Code, Codex, OpenCode and Antigravity inside its own window. The
agents still write their own session files, so Cutokyo reads those and never T3 Code's
database, whose layout changes often. Facts below come from T3 Code 0.1.13 and 0.1.16.

| What | Where it comes from |
| --- | --- |
| "Opened in: T3 Code" for Claude Code | `entrypoint` is `t3-code` on transcript lines. Claude Code 2.1.330 and older wrote `sdk-ts`, the same as any other SDK program, so those sessions stay unlabeled |
| "Opened in: T3 Code" for Codex | `originator` is `T3 Code` in the session header |
| "Opened in: T3 Code" for OpenCode | T3 Code's own instructions (`## T3 Code orchestration`) in the `system` field of a prompt. Other OpenCode sessions stay unlabeled, because OpenCode does not record the app |
| Who wrote a prompt | What a person types arrives through the agent's SDK. It counts as a person's unless it opens with one of T3 Code's own texts: the `[T3 Code: …]` note, a delegated task, or the restart message. OpenCode and Antigravity do not record who wrote a prompt, in a terminal or here, so theirs have no author |
| Extra Claude Code and Codex accounts | `providerInstances` in `~/.t3/userdata/settings.json`: `homePath`, or `CLAUDE_CONFIG_DIR` / `CODEX_HOME` in the account's environment |
| Antigravity | `~/.t3/userdata/providers/antigravity/<account>/antigravity-acp`, the same layout as `~/.gemini/antigravity-cli` |

`T3CODE_HOME` replaces `~/.t3` when Cutokyo sees the same value.

A session in the agent's own folder resumes in a terminal as usual. One in a folder that
only T3 Code uses (an extra account, or any Antigravity conversation) does not, because the
agent's command line cannot find it there. Cutokyo says to open it in T3 Code instead.

Live capture uses the hooks in each agent's own configuration. Sessions in T3 Code's
folders arrive through history import, usually within a minute.
