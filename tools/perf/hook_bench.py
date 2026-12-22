"""Hook latency benchmark: runs `cutokyo native-hook` as Claude Code calls it, after
every turn of a growing session, in a throwaway home.

usage: python3 tools/perf/hook_bench.py <cutokyo binary> <empty work dir> [hooks] [lines per turn]

Fails when one hook writes more than one spool entry, or when the last hooks are
much slower than the first: a hook's cost must not grow with the session."""
import json, os, shutil, statistics, subprocess, sys, time, uuid
from pathlib import Path
binary, out = str(Path(sys.argv[1]).resolve()), Path(sys.argv[2]).resolve(); hooks = int(sys.argv[3]) if len(sys.argv) > 3 else 200
per = int(sys.argv[4]) if len(sys.argv) > 4 else 4
shutil.rmtree(out, ignore_errors=True)
home = out / "home"; data = out / "data"; work = out / "work"
for d in (home, data, work): d.mkdir(parents=True)
env = {**os.environ, "HOME": str(home), "USERPROFILE": str(home), "XDG_DATA_HOME": str(home / "d"), "XDG_CONFIG_HOME": str(home / "c"),
       "XDG_STATE_HOME": str(home / "s"), "XDG_CACHE_HOME": str(home / "k"), "APPDATA": str(home / "AppData" / "Roaming"), "LOCALAPPDATA": str(home / "AppData" / "Local")}
for k in ("CLAUDE_CONFIG_DIR", "CODEX_HOME", "CUTOKYO_DATA_DIR", "CUTOKYO_CONFIG_FILE"): env.pop(k, None)
sid = str(uuid.uuid4()); proj = home / ".claude" / "projects" / "-work"; proj.mkdir(parents=True)
transcript = proj / f"{sid}.jsonl"
base = {"sessionId": sid, "cwd": str(work), "version": "2.1.354", "isSidechain": False, "userType": "external"}
parent = None; times = []
def line(kind, text):
    global parent
    u = str(uuid.uuid4()); ts = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())
    if kind == "user": rec = {**base, "type": "user", "uuid": u, "parentUuid": parent, "timestamp": ts, "message": {"role": "user", "content": text}}
    else: rec = {**base, "type": "assistant", "uuid": u, "parentUuid": parent, "timestamp": ts, "message": {"id": "m" + u[:8], "type": "message", "role": "assistant", "model": "claude-haiku-5-5", "content": [{"type": "text", "text": text}], "usage": {"input_tokens": 10, "output_tokens": 5}}}
    parent = u; return json.dumps(rec)
spool = data / "spool"
for i in range(hooks):
    with transcript.open("a") as f:
        for j in range(per): f.write(line("user" if j % 2 == 0 else "assistant", f"turn {i} line {j} " + "lorem ipsum " * 40) + "\n")
    event = {"session_id": sid, "transcript_path": str(transcript), "cwd": str(work), "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": "ls"}, "tool_response": {"stdout": "x"}}
    t = time.perf_counter()
    r = subprocess.run([binary, "--data-dir", str(data), "--config-file", str(out / "config.toml"), "native-hook", "--harness", "claude_code", "--version", "2.1.354"], input=json.dumps(event).encode(), env=env, cwd=work, capture_output=True)
    times.append((time.perf_counter() - t) * 1000)
    if r.returncode != 0 or r.stderr: print("hook said:", r.returncode, r.stderr.decode()[:200]); break
files = [p for p in spool.iterdir() if p.suffix == ".jsonl"] if spool.exists() else []
mb = sum(p.stat().st_size for p in files) / 1e6
q = lambda xs, p: sorted(xs)[min(len(xs) - 1, int(len(xs) * p))]
result = {"hooks": len(times), "transcript_lines": len(times) * per, "first10_ms": round(statistics.mean(times[:10]), 1),
  "last10_ms": round(statistics.mean(times[-10:]), 1), "p50_ms": round(q(times, .5), 1), "p95_ms": round(q(times, .95), 1), "max_ms": round(max(times), 1),
  "spool_files": len(files), "spool_mb": round(mb, 1)}
print(json.dumps(result))
problems = []
if len(times) != hooks:
    problems.append("a hook failed")
if len(files) != len(times):
    problems.append(f"{len(files)} spool entries for {len(times)} hooks")
if result["last10_ms"] > 3 * result["first10_ms"] + 50:
    problems.append("hooks slow down as the session grows")
if problems:
    sys.exit("FAIL: " + "; ".join(problems))
print("PASS")
