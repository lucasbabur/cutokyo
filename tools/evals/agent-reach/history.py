"""Write an invented agent history whose every answer is known.

The transcripts use the native Claude Code and Codex formats, so Cutokyo imports them
the way it imports a real person's. Dates are relative to today, in UTC.
"""

import collections
import datetime as dt
import json
import random
import statistics
import uuid
from pathlib import Path

HOME = "/home/dev"
UTC = dt.timezone.utc
PROJECTS = ["harbor-api", "tide-app", "lighthouse"]
CHORES = [
    ("rename the {} helper", "Renamed it and updated its callers."),
    ("add a test for {}", "Added the test; it passes."),
    ("explain what {} does", "It validates its input and returns the parsed value."),
    ("clean up the {} module", "Removed the dead branches."),
]
THINGS = ["parser", "cache", "router", "scheduler", "uploader", "mailer", "ledger"]
# The stories a question can ask about: project, agent, days ago, prompts and replies.
STORIES = {
    "webhook": ("harbor-api", "claude", 9, [
        ("the webhook endpoint needs a rate limit, what do you suggest?",
         "Two options: a fixed window of 100 per minute, or a token bucket."),
        ("a fixed window lets bursts through. go with the bucket, smaller",
         "Decided: token bucket, 40 requests per minute per customer."),
    ]),
    "csv": ("tide-app", "claude", 6, [
        ("the csv export breaks on accented names",
         "The export wrote Latin-1. It now writes UTF-8 with a byte order mark."),
        ("nice, also quote the commas", "Quoted every field that holds a comma."),
    ]),
    "login": ("harbor-api", "codex", 5, [
        ("why is the login test flaky?",
         "The login test is flaky because the fake clock is shared between two workers."),
    ]),
    "dns": ("lighthouse", "codex", 8, [
        ("fix the dns timeout in the lighthouse probe",
         "I raised the DNS timeout to 12 seconds but the probe still fails; "
         "the resolver address in staging is wrong."),
    ]),
}


def iso(moment):
    return moment.strftime("%Y-%m-%dT%H:%M:%S.000Z")


class Claude:
    """One Claude Code session file."""

    def __init__(self, rng, home, project, start, sdk=False):
        self.rng, self.now, self.sdk = rng, start, sdk
        self.id = str(uuid.UUID(int=rng.getrandbits(128), version=4))
        self.cwd = f"{HOME}/{project}"
        folder = home / ".claude/projects" / self.cwd.replace("/", "-")
        folder.mkdir(parents=True, exist_ok=True)
        self.path, self.parent = folder / f"{self.id}.jsonl", None

    def _write(self, kind, at, **fields):
        own = str(uuid.UUID(int=self.rng.getrandbits(128), version=4))
        record = {
            "parentUuid": self.parent, "isSidechain": False, "type": kind, "uuid": own,
            "timestamp": iso(at), "userType": "external", "cwd": self.cwd,
            "entrypoint": "sdk-cli" if self.sdk else "cli", "sessionId": self.id,
            "version": "2.1.350", "gitBranch": "main", **fields,
        }
        self.parent = own
        with self.path.open("a") as out:
            out.write(json.dumps(record) + "\n")

    def _assistant(self, block, at):
        number = self.rng.getrandbits(60)
        self._write("assistant", at, message={
            "model": "claude-sonnet-5-5", "id": f"msg_{number}", "type": "message",
            "role": "assistant", "content": [block],
            "usage": {"input_tokens": 900, "output_tokens": 120,
                      "cache_read_input_tokens": 8000, "cache_creation_input_tokens": 300},
        })

    def turn(self, text, reply, seconds, calls=(), source="typed"):
        """Run one turn from `self.now`; afterwards `self.now` is when it ended."""
        prompt = str(uuid.UUID(int=self.rng.getrandbits(128), version=4))
        origin = {"typed": "human", "system": "task-notification"}.get(source)
        extra = {"origin": {"kind": origin}} if origin else {}
        self._write("user", self.now, promptId=prompt, promptSource=source,
                    message={"role": "user", "content": text}, **extra)
        end = self.now + dt.timedelta(seconds=seconds)
        for index, (tool, given, output, failed) in enumerate(calls, 1):
            at = self.now + dt.timedelta(seconds=seconds * index / (len(calls) + 2))
            call = f"toolu_{self.rng.getrandbits(60)}"
            self._assistant({"type": "tool_use", "id": call, "name": tool, "input": given}, at)
            self._write("user", at + dt.timedelta(seconds=1), promptId=prompt, message={
                "role": "user", "content": [{"type": "tool_result", "tool_use_id": call,
                                             "content": output, "is_error": failed}]})
        self._assistant({"type": "text", "text": reply}, end)
        if not self.sdk:
            self._write("system", end, subtype="turn_duration", isMeta=False,
                        durationMs=seconds * 1000, messageCount=2)
        self.now = end


def codex(rng, home, project, start, turns):
    """Write one Codex session and return its ID."""
    own = str(uuid.UUID(int=rng.getrandbits(128), version=4))
    folder = home / ".codex/sessions" / start.strftime("%Y/%m/%d")
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / f"rollout-{start:%Y-%m-%dT%H-%M-%S}-{own}.jsonl"
    cwd, rows = f"{HOME}/{project}", []

    def add(at, kind, **payload):
        rows.append({"timestamp": iso(at), "ordinal": len(rows), "type": kind, "payload": payload})

    add(start, "session_meta", id=own, session_id=own, timestamp=iso(start), cwd=cwd,
        originator="codex_cli", cli_version="0.177.1", source="cli", model_provider="openai")
    now = start
    for text, reply in turns:
        turn = str(uuid.UUID(int=rng.getrandbits(128), version=4))
        end = now + dt.timedelta(seconds=rng.randint(40, 200))
        add(now, "event_msg", type="task_started", turn_id=turn, started_at=int(now.timestamp()))
        add(now, "turn_context", turn_id=turn, cwd=cwd, model="gpt-6-luna")
        for at, kind, body in ((now, "UserMessage", [{"type": "text", "text": text}]),
                               (end, "AgentMessage", [{"type": "Text", "text": reply}])):
            stamp = int(at.timestamp() * 1000)
            add(at, "event_msg", type="item_completed", thread_id=own, turn_id=turn,
                item={"type": kind, "id": f"item_{rng.getrandbits(50)}", "content": body},
                started_at_ms=stamp, completed_at_ms=stamp)
        add(end, "event_msg", type="task_complete", turn_id=turn, last_agent_message=reply,
            started_at=int(now.timestamp()), completed_at=int(end.timestamp()))
        now = end + dt.timedelta(minutes=rng.randint(1, 6))
    path.write_text("".join(json.dumps(row) + "\n" for row in rows))
    return own


def calls(rng, broken):
    """Tool calls of one turn. `broken` makes one WebFetch fail."""
    made = [("Bash", {"command": "pytest -q"}, "12 passed", False)]
    if rng.random() < 0.5:
        made.append(("Read", {"file_path": "src/main.py"}, "import sys", False))
    if broken:
        made.append(("WebFetch", {"url": "https://docs.example.test"}, "403 Forbidden", True))
    return made


def build(home: Path, seed=7):
    """Write the history under `home` and return the facts the questions ask about."""
    rng = random.Random(seed)
    today = dt.datetime.now(UTC).replace(hour=0, minute=0, second=0, microsecond=0)
    typed_by_day, typed_by_hour = collections.Counter(), collections.Counter()
    typed_by_project, waits, work, ids = collections.Counter(), [], [], {}
    sessions, failed_fetches, scripted = collections.Counter(), 0, 0

    def talk(session, project, turns):
        nonlocal failed_fetches
        for index, (text, reply) in enumerate(turns):
            if index:
                wait = rng.choice([20, 45, 90, 150, 210, 300, 600, 1500])
                waits.append(wait)
                session.now += dt.timedelta(seconds=wait)
            typed_by_day[session.now.date()] += 1
            typed_by_hour[session.now.hour] += 1
            typed_by_project[project] += 1
            broken = rng.random() < 0.35
            failed_fetches += broken
            seconds = rng.choice([30, 60, 80, 130, 200, 260])
            work.append(seconds)
            session.turn(text, reply, seconds, calls(rng, broken))

    for days in range(12, 0, -1):
        day = today - dt.timedelta(days=days)
        for slot in range(rng.randint(2, 3)):
            project = rng.choices(PROJECTS, [6, 3, 2])[0]
            session = Claude(rng, home, project, day + dt.timedelta(
                hours=rng.choice([9, 14, 14, 14, 20]), minutes=rng.randint(0, 20)))
            sessions["claude"] += 1
            turns = []
            for _ in range(rng.randint(2, 5)):
                ask, answer = rng.choice(CHORES)
                turns.append((ask.format(rng.choice(THINGS)), answer))
            talk(session, project, turns)
            # A finished background task wakes Claude up: nobody typed this.
            for _ in range(rng.randint(1, 3)):
                session.now += dt.timedelta(seconds=rng.randint(2, 9))
                session.turn("<task-notification>\n<task-id>b1</task-id>\n<status>completed"
                             "</status>\n</task-notification>", "The build finished.", 5,
                             source="system")
        if days % 2:
            # A script ran Claude: nobody typed this either.
            script = Claude(rng, home, "harbor-api", day + dt.timedelta(hours=3), sdk=True)
            script.turn("Summarise last night's error log in one line", "No new errors.", 12,
                        source="sdk")
            sessions["claude"] += 1
            scripted += 1
    for name, (project, agent, days, turns) in STORIES.items():
        start = today - dt.timedelta(days=days) + dt.timedelta(hours=16, minutes=5)
        sessions[agent] += 1
        if agent == "codex":
            ids[name] = codex(rng, home, project, start, turns)
        else:
            session = Claude(rng, home, project, start)
            talk(session, project, turns)
            ids[name] = session.id
    for days in (2, 4, 7):
        ask, answer = rng.choice(CHORES)
        codex(rng, home, "tide-app", today - dt.timedelta(days=days, hours=-11),
              [(ask.format(rng.choice(THINGS)), answer)])
        sessions["codex"] += 1
    busiest = max(typed_by_day, key=lambda day: typed_by_day[day])
    return {
        "day": busiest.isoformat(), "typed_on_day": typed_by_day[busiest],
        "typed_total": sum(typed_by_day.values()),
        "top_hour": typed_by_hour.most_common(1)[0][0],
        "top_project": typed_by_project.most_common(1)[0][0],
        "median_wait_seconds": statistics.median(waits),
        "median_work_seconds": statistics.median(work),
        "longest_work_seconds": max(work), "scripted": scripted,
        "typed_evening": sum(n for hour, n in typed_by_hour.items() if hour >= 20),
        "failed_fetches": failed_fetches, "sessions": dict(sessions), "ids": ids,
    }
