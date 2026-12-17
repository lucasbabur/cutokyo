#!/usr/bin/env python3
"""Measure whether coding agents reach for Cutokyo, and whether they answer correctly.

    python3 run.py --cutokyo path/to/cutokyo --out results/before.json

Each run starts a fresh agent in a bubblewrap sandbox. It sees an invented home with
invented history, never yours. Claude Code and Codex use your logins and spend tokens:
about 20 questions x 2 agents x --repeat short runs on the cheapest models.
Linux only (needs bwrap).
"""

import argparse
import collections
import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from history import HOME, build
from questions import questions

REAL = Path.home()
DATA, CONFIG, REPO = f"{HOME}/.local/share/cutokyo", f"{HOME}/.config/cutokyo/config.toml", f"{HOME}/harbor-api"
SERVE = ["/opt/cutokyo", "--data-dir", DATA, "--config-file", CONFIG, "mcp", "serve"]
# Claude keeps its own notes in projects/<project>/memory; reading those is not digging.
RAW = re.compile(r"\.claude/projects(?!/[^/\s\"']+/memory)|\.codex/sessions|\.claude/history|\.jsonl|cutokyo\.db|state_\d+\.sqlite")
MODELS = {"claude": "haiku", "codex": "gpt-6-luna"}


def sandbox(home, cutokyo, command, env=None, timeout=300):
    """Run `command` with `home` as /home/dev and the real home hidden."""
    argv = ["bwrap", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp",
            "--tmpfs", "/home", "--tmpfs", "/opt", "--bind", str(home), HOME,
            "--ro-bind", str(Path(cutokyo).resolve()), "/opt/cutokyo"]
    if path := shutil.which("claude"):
        argv += ["--ro-bind", str(Path(path).resolve()), "/opt/claude"]
    if path := shutil.which("codex"):
        # Codex starts helper programs that sit beside it, so it needs its whole folder.
        argv += ["--ro-bind", str(Path(path).resolve().parent.parent), "/opt/codex-package"]
    argv += ["--die-with-parent", "--unshare-pid", "--chdir", REPO, "--clearenv"]
    values = {"HOME": HOME, "PATH": "/opt:/opt/codex-package/bin:/usr/bin:/bin", "TZ": "UTC", "LANG": "C.UTF-8",
              "TERM": "dumb", "USER": "dev", **(env or {})}
    for key, value in values.items():
        argv += ["--setenv", key, value]
    return subprocess.run(argv + command, capture_output=True, text=True, timeout=timeout,
                          stdin=subprocess.DEVNULL)


def prepare(root, cutokyo, skill):
    """Build the template home: history, repository, imported database, agent settings."""
    home = root / "template"
    facts = build(home)
    repo = home / "harbor-api"
    (repo / "src").mkdir(parents=True)
    for other in ("tide-app", "lighthouse"):
        (home / other).mkdir()
    (repo / "src/limits.py").write_text(
        '"""Upload limits."""\nMAX_BYTES = 5_000_000\n\n\ndef allowed(size):\n    return size <= MAX_BYTES\n')
    (repo / "access.log").write_text("".join(
        f"GET /v1/item/{n} {500 if n % 9 == 0 else 200}\n" for n in range(1, 64)))
    git = ["git", "-C", str(repo), "-c", "user.name=Dev", "-c", "user.email=dev@example.test"]
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    subprocess.run(git + ["add", "-A"], check=True)
    for text in ("start", "limits", "log"):
        subprocess.run(git + ["commit", "-q", "--allow-empty", "-m", text], check=True)
    for folder in (DATA, str(Path(CONFIG).parent)):
        (home / Path(folder).relative_to(HOME)).mkdir(parents=True, mode=0o700)
    done = sandbox(home, cutokyo, SERVE[:-2] + ["history", "import"])
    if done.returncode:
        sys.exit(f"history import failed: {done.stderr or done.stdout}")
    if skill:
        for agent in (".claude", ".codex"):
            shutil.copytree(skill, home / agent / "skills/cutokyo")
    (home / ".claude.json").write_text(json.dumps({
        "hasCompletedOnboarding": True,
        "mcpServers": {"cutokyo-search": {"command": SERVE[0], "args": SERVE[1:]}}}))
    (home / ".codex/config.toml").write_text(
        f'[mcp_servers.cutokyo-search]\ncommand = "{SERVE[0]}"\nargs = {json.dumps(SERVE[1:])}\n')
    return home, facts


def claude(home, cutokyo, prompt):
    token = json.loads((REAL / ".claude/.credentials.json").read_text())["claudeAiOauth"]["accessToken"]
    done = sandbox(home, cutokyo, [
        "/opt/claude", "-p", prompt, "--model", MODELS["claude"], "--output-format", "stream-json",
        "--verbose", "--allowedTools", "Bash", "Read", "Grep", "Glob", "ToolSearch", "Skill",
        "mcp__cutokyo-search"], {"CLAUDE_CODE_OAUTH_TOKEN": token})
    steps, answer, error = [], "", done.stderr[-300:]
    for line in done.stdout.splitlines():
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if row.get("type") == "assistant":
            for block in row["message"]["content"]:
                if block.get("type") == "tool_use":
                    steps.append((block["name"], json.dumps(block["input"])))
        elif row.get("type") == "result":
            answer, error = row.get("result") or "", "" if not row.get("is_error") else "agent error"
    return steps, answer, error


def codex(home, cutokyo, prompt):
    shutil.copy(REAL / ".codex/auth.json", home / ".codex/auth.json")
    done = sandbox(home, cutokyo, [
        "/opt/codex-package/bin/codex", "exec", "--json", "--skip-git-repo-check", "-m", MODELS["codex"],
        "--dangerously-bypass-approvals-and-sandbox", prompt])
    steps, answer, error = [], "", done.stderr[-300:]
    for line in done.stdout.splitlines():
        try:
            row = json.loads(line)
        except ValueError:
            continue
        item = row.get("item") or {}
        if row.get("type") == "item.completed":
            if item.get("type") == "mcp_tool_call":
                steps.append((f"mcp__{item.get('server')}__{item.get('tool')}", json.dumps(item.get("arguments"))))
            elif item.get("type") == "command_execution":
                steps.append(("shell", item.get("command", "")))
            elif item.get("type") == "agent_message":
                answer, error = item.get("text", ""), ""
    return steps, answer, error


def route(steps):
    """The first place the agent looked for history: cutokyo, raw files, or none."""
    for name, given in steps:
        if "cutokyo_" in name or re.search(r"/opt/cutokyo\b|(^|[\s\"'])cutokyo\s", given):
            return "cutokyo"
        if RAW.search(given):
            return "raw"
    return "none"


def one(template, root, cutokyo, agent, question, turn):
    name, kind, prompt, judge = question
    home = root / f"{agent}-{name}-{turn}"
    shutil.copytree(template, home)
    began = time.time()
    try:
        steps, answer, error = {"claude": claude, "codex": codex}[agent](home, cutokyo, prompt)
    except subprocess.TimeoutExpired:
        steps, answer, error = [], "", "timeout"
    finally:
        shutil.rmtree(home, ignore_errors=True)
    return {"agent": agent, "question": name, "kind": kind, "turn": turn, "route": route(steps),
            "correct": bool(answer) and judge(answer), "error": error, "seconds": round(time.time() - began),
            "steps": [[tool, given[:600]] for tool, given in steps], "answer": answer[-1500:]}


def report(rows):
    ran = [row for row in rows if not row["error"]]
    print(f"{len(ran)} of {len(rows)} runs finished")
    for agent in MODELS:
        for kind in ("tune", "held", "fresh", "control"):
            group = [r for r in ran if r["agent"] == agent and r["kind"] == kind]
            if group:
                routes = collections.Counter(r["route"] for r in group)
                print(f"{agent:7} {kind:8} n={len(group):3}  cutokyo first {routes['cutokyo']:3}  "
                      f"raw files first {routes['raw']:3}  neither {routes['none']:3}  "
                      f"correct {sum(r['correct'] for r in group):3}")
    print()
    for name in dict.fromkeys(r["question"] for r in rows):
        cells = []
        for agent in MODELS:
            group = [r for r in ran if r["question"] == name and r["agent"] == agent]
            cells.append(f"{agent} cutokyo {sum(r['route'] == 'cutokyo' for r in group)}/{len(group)} "
                         f"correct {sum(r['correct'] for r in group)}/{len(group)}")
        print(f"{name:14} " + "   ".join(cells))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cutokyo", help="the cutokyo binary under test")
    parser.add_argument("--out", required=True, help="where to write every run as JSON")
    parser.add_argument("--rescore", action="store_true", help="judge the answers in --out again")
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--jobs", type=int, default=6)
    parser.add_argument("--agents", nargs="+", default=list(MODELS), choices=list(MODELS))
    parser.add_argument("--only", nargs="+", help="question names")
    parser.add_argument("--skill", help="also install this skill folder for both agents")
    parser.add_argument("--keep-home", help="build the sandbox home here and stop")
    args = parser.parse_args()
    if args.rescore:
        saved = json.loads(Path(args.out).read_text())
        judges = {q[0]: q[3] for q in questions(saved["facts"])}
        for row in saved["runs"]:
            row["correct"] = bool(row["answer"]) and judges[row["question"]](row["answer"])
        Path(args.out).write_text(json.dumps(saved, indent=1))
        return report(saved["runs"])
    if not args.cutokyo:
        parser.error("--cutokyo is required")
    with tempfile.TemporaryDirectory(prefix="agent-reach-") as temp:
        root = Path(args.keep_home or temp)
        template, facts = prepare(root, args.cutokyo, args.skill)
        print(json.dumps(facts))
        if args.keep_home:
            return
        asked = [q for q in questions(facts) if not args.only or q[0] in args.only]
        work = [(agent, question, turn) for turn in range(args.repeat) for question in asked
                for agent in args.agents]
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            rows = list(pool.map(lambda job: one(template, root, args.cutokyo, *job), work))
        out = Path(args.out)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps({"facts": facts, "models": MODELS, "runs": rows}, indent=1))
        report(rows)


if __name__ == "__main__":
    main()
