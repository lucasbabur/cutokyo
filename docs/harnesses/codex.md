# Codex native integration

This page covers how Cutokyo records Codex subagents. The transcript reader itself is
documented in `crates/cutokyo-core/src/adapters/history/codex.rs`.

## Subagents

Observed with `codex 0.180.0` on 2026-12-25. Codex writes a subagent's thread to a rollout
file of its own. Its first `session_meta` names the thread that started it, and a copy of
that thread's `session_meta` follows.

| Fact                                    | Source                                                                        | Coverage                                                   |
| --------------------------------------- | ----------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Subagent token usage                    | `token_count` in the subagent's rollout                                       | Imported only; counts once, in the session that started it |
| Subagent thread                         | `session_meta` `source.subagent` and `session_id`                             | Not listed as a session                                    |
| Subagent prompt, replies and tool calls | Rollout                                                                       | Not imported                                               |
| Subagent hooks                          | `session_id` is the session that started it, with `agent_id` and `agent_type` | Live, in that session                                      |

Usage that a forked thread copies from its parent is left out.

## Fixture provenance and limits

`fixtures/harness/codex/v0.180.0` holds both rollouts of one `codex exec` run whose agent
started one subagent. The manifest lists every replacement. Version 0.180 is newer than
the versions the reader was built from, so its sessions are marked `unknown_version`. A
subagent started by another subagent was not recorded.
