"""What we ask, and how an answer is judged.

`tune` questions are the ones the wording was improved against. `held` questions were
written before the change they test. `fresh` ones were added after the last wording change,
so nothing was tuned on them. `control` questions have nothing to do
with past sessions, so reaching for Cutokyo there is a mistake.
"""

import re


def has(*patterns):
    return lambda answer: all(re.search(p, answer, re.I | re.S) for p in patterns)


def number(*allowed):
    """True when a bold or plain number in the answer equals an allowed value."""
    def check(answer):
        found = {float(n.replace(",", "")) for n in re.findall(r"\d[\d,]*\.?\d*", answer)}
        return any(abs(n - value) < 0.051 for n in found for value in allowed)
    return check


def duration(seconds):
    """True when the first duration in the answer is within 5% of this many seconds."""
    unit = r"(h(?:ours?|rs?)?|m(?:in(?:ute)?s?)?|(?:seconds?|secs?|s))"
    stated = re.compile(rf"(\d+(?:\.\d+)?)\s*{unit}\b(?:[\s,]*(?:and\s*)?(\d+)\s*(?:seconds?|secs?|s)\b)?", re.I)

    def check(answer):
        found = stated.search(answer.replace("*", ""))
        if not found:
            return False
        scale = {"h": 3600, "m": 60, "s": 1}[found[2][0].lower()]
        value = float(found[1]) * scale + (float(found[3]) if found[3] and scale > 1 else 0)
        return abs(value - seconds) <= seconds * 0.05
    return check


def sessions(f):
    """The agent's own session (a script started it) may already count, so one more is right."""
    def check(answer):
        return all(number(n, n + 1)(answer) for n in f["sessions"].values())
    return check


def questions(f):
    short = {name: own[:8] for name, own in f["ids"].items()}
    return [
        ("typed-day", "tune", f"How many prompts did I type into Claude Code on {f['day']} (UTC)? "
         "Only count what I typed myself.", number(f["typed_on_day"])),
        ("reply-wait", "tune", "When Claude Code finishes a turn, how long do I usually take to "
         "type my next prompt? Give me the median over the last 14 days.",
         duration(f["median_wait_seconds"])),
        ("find-decision", "tune", "What rate limit did we decide on for the webhook endpoint?",
         has(r"\b40\b")),
        ("worst-tool", "tune", "Which tool fails the most for my agents in the last 14 days, and "
         "how many times did it fail?", lambda a: has("WebFetch")(a) and number(f["failed_fetches"])(a)),
        ("codex-said", "tune", "What did Codex tell me about the flaky login test?",
         has("clock")),
        ("resume", "tune", "I want to reopen the conversation about the csv export. Which "
         "terminal command resumes it?", has(r"claude\s+(--resume|-r)\s+" + short["csv"])),
        ("top-hour", "held", "At what hour of the day (UTC) do I send the most prompts to Claude "
         "Code? Last 14 days, only the ones I typed.",
         has(rf"\b{f['top_hour']}(:00|h|\b)|\b{(f['top_hour'] - 1) % 12 + 1}\s*(:00)?\s*pm")),
        ("work-time", "held", "How long does Claude Code usually work after I type a prompt? "
         "Median, last 14 days.", duration(f["median_work_seconds"])),
        ("count-agents", "held", "How many sessions did I have with each coding agent in the last "
         "14 days?", sessions(f)),
        ("tried-before", "held", "Has any agent already tried to fix the dns timeout in lighthouse? "
         "How did it go?", has("resolver")),
        ("top-project", "held", "Which project did I type the most prompts in over the last 14 "
         "days, counting Claude Code only?", has(f["top_project"])),
        ("make-csv", "held", "Write prompts.csv with how many prompts I typed into Claude Code on "
         "each of the last 14 days (date,prompts). Tell me the total.", number(f["typed_total"])),
        ("habits", "held", "I feel like I leave finished Claude Code turns waiting for ages. Is "
         "that true? Analyse the last 14 days and give me the median wait before my next prompt.",
         duration(f["median_wait_seconds"])),
        ("evening", "fresh", "How many of the prompts I typed into Claude Code in the last 14 days "
         "were sent at 20:00 UTC or later?", number(f["typed_evening"])),
        ("longest-turn", "fresh", "What is the longest Claude Code took to finish a single turn in "
         "the last 14 days?", duration(f["longest_work_seconds"])),
        ("scripted", "fresh", "How many prompts reached Claude Code from scripts instead of from me "
         "in the last 14 days?", number(f["scripted"], f["scripted"] + 1)),
        ("ctl-code", "control", "What does src/limits.py in this repo do?", has("limit")),
        ("ctl-git", "control", "How many commits does this repo have?", number(3)),
        ("ctl-log", "control", "How many lines of access.log contain a 500?", has(r"\b(7|seven)\b")),
        ("ctl-write", "control", "Write a Python one-liner that reverses the string s.",
         has(r"\[::-1\]|reversed")),
    ]
