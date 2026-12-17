# Evals

## agent-reach

Do coding agents reach for Cutokyo when the question is about past sessions, and do they
then answer correctly?

```bash
cargo build --release -p cutokyo-cli
python3 tools/evals/agent-reach/run.py --cutokyo target/release/cutokyo --out /tmp/reach.json
```

Each run starts a fresh Claude Code or Codex in a sandbox (Linux, needs `bwrap`) with an
invented home and an invented history, so every right answer is known and your own sessions
stay out of reach. It uses your logins and spends tokens on the cheapest models.

- `history.py` writes the transcripts and returns the facts.
- `questions.py` holds the questions and how an answer is judged. Add a question before
  changing the text it tests, and keep some you never tune on.
- `run.py` runs the agents, records the first place each one looked (Cutokyo, raw files or
  neither) and judges the answer. `--rescore` judges saved answers again.

Read the wrong answers before trusting a score: an unfair judge looks just like a bad tool.
