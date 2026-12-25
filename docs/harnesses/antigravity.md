# Antigravity native integration

## Evidence index

1. [Version and sources](#version-and-sources)
2. [Capability and coverage](#capability-and-coverage)
3. [Live capture through hooks](#live-capture-through-hooks)
4. [History import](#history-import)
5. [Setup and ownership](#setup-and-ownership)
6. [MCP, inventory and resume](#mcp-inventory-and-resume)
7. [Fixture provenance and limits](#fixture-provenance-and-limits)

Antigravity is Google's agent CLI, `agy`. Cutokyo reads it the way it reads the other
harnesses: hooks report prompts and tool calls as they happen, and the per-conversation
transcripts are imported for everything else.

## Version and sources

| Surface | Evidence | Established facts | Limits |
| --- | --- | --- | --- |
| Executable | `agy 1.5.27`, then `1.5.28` after its self-update, observed 2026-12-10 | `agy --version` prints the bare version; `agy --conversation <id>` resumes; `agy -p` runs headless | Versions older than 1.5.27 are captured as `unknown_version` |
| Hooks | `builtin/skills/agy-customizations` shipped with agy, plus payloads logged from real runs | `~/.gemini/config/hooks.json` is an object keyed by hook name; events `SessionStart`, `PreToolUse`, `PostToolUse`, `PreInvocation`, `PostInvocation`, `Stop`; camelCase JSON on stdin; a JSON object on stdout | No documented field carries the assistant's reply text or token counts |
| Transcripts | `~/.gemini/antigravity-cli/brain/<conversation>/.system_generated/logs/transcript_full.jsonl` | One JSON step per line with a unique `step_index`: `USER_INPUT`, `PLANNER_RESPONSE` (text, model, tokens, tool calls), `GENERIC` (one tool result per requested call, in order) | Lines do not name the agy version; thinking text is not imported |
| Conversation index | `~/.gemini/antigravity-cli/conversation_summaries.db` (SQLite, WAL) | `conversation_id`, `title` (usually empty), `workspace_uris` (JSON array of `file://` URIs), `parent_conversation_id` (set for subagents) | Opened read-only and query-only; a missing index only costs titles, folders and subagent filtering |
| MCP | `~/.gemini/config/mcp_config.json` | `{"mcpServers": {name: {command, args, env} \| {url}}}`; streamable HTTP only | No headers, OAuth, timeouts, `cwd`, per-server enabled flag or variable expansion |

## Capability and coverage

| Fact | Source | Coverage |
| --- | --- | --- |
| Prompt | `PreInvocation` with `invocationNum` 0 (`lastUserInput`), and the `USER_INPUT` step | Live and imported |
| Tool call, input, output, outcome | `PostToolUse` (`toolCall`, `result`, `error`, `stepIdx`) and the `GENERIC` step | Live and imported; a command that exits non-zero is `failed` although agy marks the step done |
| Assistant reply, model | `PLANNER_RESPONSE` | Imported only |
| Token usage | `PLANNER_RESPONSE` `input_tokens` (fresh), `cache_read_tokens`, `output_tokens` | Imported only; stored input is fresh plus cache reads, as for the other harnesses |
| Title, working folder | Conversation index, else the first prompt and the hook `cwd` | Imported and live |
| Subagent token usage | The subagent's own transcript, and `parent_conversation_id` | Imported only; counts in the conversation that started it, at any depth |
| Subagent prompt, replies and tool calls | Hooks whose `rootConversationId` is another conversation | Not listed. Live hooks are kept as evidence of the conversation that started it; the transcript's text is not imported |

## Live capture through hooks

Cutokyo registers `SessionStart`, `PreInvocation`, `PostToolUse` and `Stop`. The receiver
answers `{}`, which changes nothing.

`PreToolUse` is never registered. In headless `agy -p` runs, a `PreToolUse` hook that
answers `{}` makes agy deny every tool call ("tool call denied by pre-tool hook"), and
answering `allow` would bypass the user's own permission rules. Cutokyo observes tool
calls only after they finish.

Ids match the transcript import, so a live event and its imported copy are one record:

- a tool call is `tool:antigravity:<conversation>:<stepIdx>`; the hook's `stepIdx` is the
  `step_index` of the transcript's result step;
- a prompt is `message:antigravity:<conversation>:<initialNumSteps - 1>`, the index of its
  `USER_INPUT` step.

## History import

Each transcript is read incrementally by byte cursor like the Claude and Codex
transcripts: only complete lines, appends continue where they stopped, a rewritten file
restarts. Tool results are paired with the calls of the preceding `PLANNER_RESPONSE` in
order. Malformed lines are kept as raw evidence and not projected.

## Setup and ownership

Setup owns the whole `cutokyo` entry of `~/.gemini/config/hooks.json` and never edits
another entry. Install and uninstall are each one atomic write of the file after its
original bytes are recorded under `<data dir>/capture-setup/antigravity`; unrelated
entries keep their bytes and the file keeps its permissions. Because there is no
multi-step lifecycle, there is nothing to recover after an interruption: a preview shows
either the installed entry or its absence.

## MCP, inventory and resume

- Agent search registers `cutokyo-search` in `mcp_config.json` when `~/.gemini/config`
  exists.
- Inventory lists MCP servers from `mcp_config.json`, skills from
  `~/.gemini/config/skills` and a project's `.agents/skills`, and a project's
  `AGENTS.md`. agy has no user-level instruction file, so a user-level instruction is
  not copied into it.
- `cutokyo sync` includes Antigravity only once `~/.gemini/config` exists.
- Resume runs `agy --conversation <id>` in the recorded folder.

## Fixture provenance and limits

`fixtures/harness/antigravity/v1.5.27/observed-sanitized` holds hook payloads and the
transcript of one headless run, logged on 2026-12-10. Conversation and tool-call ids,
paths and the UTC offset are replaced; the manifest lists every replacement. The prompt
was written for the probe and contains no user data.

`fixtures/harness/antigravity/v1.6.4/observed-sanitized` holds one headless run of
2026-12-25 whose agent started one subagent: both transcripts, their index rows and the
hooks. A subagent started by another subagent was not recorded. When the conversation
that started a subagent is gone from agy's files, the subagent's tokens are not counted.
