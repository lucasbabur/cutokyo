# Desktop workflows

Onboarding starts with no harness selected. **Browse without installing** saves
that choice without changing native capture configuration. To enable capture,
preview a harness, review its exact targets, acknowledge plaintext local storage,
and confirm installation. Selecting a checkbox alone installs nothing. Finish
rechecks each selected integration before saving it. Configuration verified does
not mean live capture verified; restart the harness and wait for native evidence.
Recover follows recorded installation or cleanup intent. Removal deletes only
unchanged Cutokyo-owned entries and retains modified user entries with an issue.

Automatic capture setup works on macOS, Linux and Windows, for any installed
version of Claude Code, Codex, OpenCode and Antigravity. Parsers were tested on
Claude Code `2.1.278`, Codex `0.153.4`, OpenCode `1.18.28` and Antigravity
`1.5.27`; those versions and newer ones are captured fully, and older ones are
captured with unknown-version coverage.
Missing binaries, unsafe paths or uninspectable configuration make automatic
setup unavailable; Browse still works. When an update moves Cutokyo, the app points
capture that is already installed at the new location the next time it starts. Cutokyo finds harnesses on `PATH` and in
their usual install directories, so an app started from Finder or the Start
menu sees them too. On Windows, Claude Code hooks use exec form and Codex hooks
are quoted for `cmd.exe`, so paths with spaces work. Current Codex releases only
run hooks the user has trusted; setup trusts Cutokyo's own entries through the
Codex App Server, the same way Codex's `/hooks` review does.

**Metrics** shows where your setup wastes effort, for the last 7 days by default
and against the equal-length period before it: tool error rate, interrupts and
corrections per 100 of your messages, cache hit rate, compactions per session and
the median time your agent keeps working after each message. Below that come the
same numbers per harness, shell programs that failed three or more times (each
linking to its tool calls), MCP server error rates and when each server last worked,
token use per project, and the installed skills and MCP servers nothing called. The Tool calls section lists every
tool your agents called, with harnesses, call count, success rate, failures and last
use; filter it by name and sort by calls, failures or success rate. Open a tool to
read its calls newest first, starting with failures when there are any, each with
its native input, output, duration and session. Claude Code is the only harness
that records interrupts and compactions; the others show them as unknown.
Corrections are messages that open like one ("no,", "actually", "I said", "não"). A Portuguese
"no" ("in the") is not one.

**Turn time** splits finished turns into the model working and the agent waiting for
commands, polling (commands that sleep or watch), subagents, you, and other tools.
Waits are wall-clock, so an approval prompt counts in the command it held up, and
kinds overlap when subagents work in parallel. Antigravity does not record when
turns end. **Slowest programs** ranks shell programs by the time agents waited for them.

**Waiting for you** measures the time from an agent's last activity to your next
message in that session, after the agent worked for at least a minute. Waits over an
hour are counted apart, because you were likely away. Agents waiting side by side
each count. **Repeated reads** is the share of file reads that return a file part the
session already read and did not edit since; an edit made through a shell command is
not seen. Images are left out: agents save new screenshots over old ones. Codex has no
file-reading tool, so it shows none.

**Projects** prices tokens at public API list prices, whatever you pay for a
subscription. Projects that share a name also show their folder.
"≥" marks a project where some usage has no known price. Cache writes
are priced at the five-minute rate, because Cutokyo does not store how long they were
kept; Claude Code's one-hour writes cost more. The prices ship with the app, so no
request is made to look them up.

**Agent tools** is the place to manage installed MCP servers, skills, hooks,
plugins, and instruction files. Search by name or source, filter by harness or
kind, and choose **Manage** to read the actual source. Editable installations
support saving changes and removal with a retained recovery copy. Cutokyo-owned
capture and search entries explain why they cannot be edited here.

**Check MCP servers** connects to each enabled server in your own configuration and
marks it up, down or wanting a login. Servers a project defines run commands from that
repository, so check those one at a time from their panel. If you start Claude Code
with `--mcp-config`, name that file in **Settings** to include its servers.

A skill or supported MCP server can be installed into another harness as an
independent copy. The preview names the destination and explains unavailable
formats or credential substitutions. Existing installations are never
overwritten. Shared sources show every affected harness; removing one shared
source affects all of them. Hook and plugin formats are harness-specific and
are not advertised as portable.

**Sessions** supports literal terms and exact phrases, relevance or newest
ordering, match excerpts, filters, and paginated results. Returning from session
detail keeps the search and page. **Today** means the machine's local calendar
day. Resume preserves the exact native identity and recorded project directory,
then opens a visible interactive terminal. On Linux that is `$TERMINAL`, then the
desktop's default, then the first installed one that starts, among GNOME Terminal,
Ptyxis, Konsole, Xfce Terminal, Kitty, Ghostty, WezTerm, Alacritty, Foot, st and xterm.
On macOS it is the default terminal app, and on Windows a new console window. Missing terminal, harness, or display
access fails with a retryable explanation. Success means the native process
acknowledged a real TTY and survived startup. It does not prove session activation;
check the terminal for native login or session errors. Codex hook session IDs
alone are not verified App Server thread IDs and cannot authorize resume.

**Data controls** separates saving a retention policy from deleting history.
Create a backup with one action at the default private location, then review
and confirm a verified restore without copying a digest. Read the scope and
recovery details in [Local backups and restore](backup-and-restore.md).

**Health** offers scoped retries and a previewed local diagnostic report.
**Settings** checks for a newer release when you click **Check now** and links to its
page. Installing it stays manual.
Unavailable updater or proxy services disclose the reason rather
than implying a working provider or listener. The guardrails feature is not
included; local redaction, explicit egress consent, and file/database integrity
checks remain.
