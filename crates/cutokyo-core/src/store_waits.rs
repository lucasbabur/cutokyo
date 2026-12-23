//! Agent waiting time: how much of each turn went to tools instead of the model, and
//! which programs agents waited for longest.
//!
//! A call's time is wall-clock, from the request to its result, so an approval prompt
//! answered before a command ran counts as command time. Calls that overlap count once
//! per kind; kinds can overlap each other when subagents work in parallel.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::{
    Result,
    inline_programs::{stored_command, without_heredocs},
    metrics::{Bounds, Forks, SHELL_TOOLS, blocked_sql, count, shell_tools_sql, timed_program},
    sqlite_error,
};

/// Most slow programs returned.
const MAX_SLOW_PROGRAMS: usize = 10;
/// Output of a call whose session died before its result was recorded. Its end is when
/// the session was resumed, so its length says nothing.
const LOST_PREFIX: &str = "[Tool call interrupted: the session ended before";
/// Tools that wait for subagents or background work.
const AGENT_TOOLS: [&str; 9] = [
    "Agent",
    "Monitor",
    "Task",
    "TaskOutput",
    "Yield",
    "invoke_subagent",
    "task",
    "wait",
    "wait_agent",
];
/// Tools that wait for the person to answer.
const PERSON_TOOLS: [&str; 4] = [
    "AskUserQuestion",
    "ExitPlanMode",
    "question",
    "request_user_input",
];

/// Where the time of finished turns went, in seconds.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TurnTime {
    /// Length of the turns whose start and end are known.
    pub turn_seconds: u64,
    /// Time with at least one tool call open; the rest is the model working.
    pub waiting_seconds: u64,
    /// Waiting for shell commands, polling excluded.
    pub command_seconds: u64,
    /// Waiting for shell commands that sleep or watch until something else finishes.
    pub polling_seconds: u64,
    /// Waiting for subagents or background work.
    pub agent_seconds: u64,
    /// Waiting for the person to answer a question or refuse a call.
    pub person_seconds: u64,
    /// Waiting for every other tool.
    pub other_tool_seconds: u64,
}

/// One program agents waited for, polling excluded.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SlowProgram {
    /// Program name, without its directory.
    pub program: String,
    /// Native shell tool name that ran it longest.
    pub tool_name: String,
    /// Finished calls.
    pub calls: u64,
    /// Seconds over all calls; parallel calls each count.
    pub seconds: u64,
    /// Longest call in seconds.
    pub longest_seconds: u64,
}

/// Waiting time of one window.
pub(super) struct Waits {
    /// Per harness name; a harness without finished turns is absent.
    pub(super) turn_time: BTreeMap<String, TurnTime>,
    /// Seconds of finished turns by project identity.
    pub(super) project_seconds: BTreeMap<Option<String>, u64>,
    /// Programs by total time, longest first.
    pub(super) slow_programs: Vec<SlowProgram>,
}

#[derive(Clone, Copy)]
enum Wait {
    Command,
    Polling,
    Agents,
    Person,
    Other,
}

/// Start and end in Unix seconds.
type Span = (i64, i64);

#[derive(Default)]
struct ProgramTally {
    calls: u64,
    seconds: u64,
    longest: u64,
    tools: BTreeMap<String, u64>,
}

/// Whether a shell command mostly waits for something else: a loop that sleeps, a
/// GitHub watch, or sleeps that cover at least half its time.
fn is_polling(command: &str, seconds: u64) -> bool {
    let words = command
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '(' | ')' | '&' | '|'))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let has = |names: &[&str]| words.iter().any(|word| names.contains(word));
    let slept = words
        .windows(2)
        .filter(|pair| matches!(pair[0], "sleep" | "Start-Sleep"))
        .filter_map(|pair| sleep_seconds(pair[1]))
        .sum::<u64>();
    (has(&["until", "while", "for"]) && has(&["sleep", "Start-Sleep"]))
        || (has(&["gh"]) && has(&["watch", "--watch"]))
        || (slept > 0 && slept.saturating_mul(2) >= seconds)
}

/// Whole seconds of a `sleep` argument such as `30`, `0.5` or `2m`.
fn sleep_seconds(word: &str) -> Option<u64> {
    let digits = word.trim_end_matches(['s', 'm', 'h']);
    let unit = match &word[digits.len()..] {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3_600,
        _ => return None,
    };
    let whole = digits.split('.').next()?;
    whole.parse::<u64>().ok()?.checked_mul(unit)
}

/// Sorted spans with overlaps joined.
fn joined(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable();
    let mut output = Vec::<Span>::new();
    for (start, end) in spans {
        match output.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => output.push((start, end)),
        }
    }
    output
}

fn length(spans: &[Span]) -> u64 {
    spans.iter().map(|(start, end)| count(end - start)).sum()
}

/// Seconds that fall in both lists of joined spans.
fn shared(left: &[Span], right: &[Span]) -> u64 {
    let (mut i, mut j, mut total) = (0, 0, 0);
    while let (Some(a), Some(b)) = (left.get(i), right.get(j)) {
        total += count(a.1.min(b.1) - a.0.max(b.0));
        if a.1 < b.1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    total
}

/// Reads how long agents waited in the window.
pub(super) fn read_waits(
    transaction: &rusqlite::Transaction<'_>,
    bounds: &Bounds,
) -> Result<Waits> {
    let mut programs = BTreeMap::<String, ProgramTally>::new();
    let calls = read_call_spans(transaction, bounds, &mut programs)?;
    let mut turn_time = BTreeMap::<String, TurnTime>::new();
    let mut project_seconds = BTreeMap::<Option<String>, u64>::new();
    for ((harness, session, project), turns) in read_turn_spans(transaction, bounds)? {
        let turns = joined(turns);
        let time = turn_time.entry(harness).or_default();
        time.turn_seconds += length(&turns);
        *project_seconds.entry(project).or_default() += length(&turns);
        let Some(calls) = calls.get(&session) else {
            continue;
        };
        let all = calls.iter().map(|(_, span)| *span).collect();
        time.waiting_seconds += shared(&joined(all), &turns);
        let within = |test: fn(Wait) -> bool| {
            let spans = calls
                .iter()
                .filter(|(wait, _)| test(*wait))
                .map(|(_, span)| *span)
                .collect();
            shared(&joined(spans), &turns)
        };
        time.command_seconds += within(|wait| matches!(wait, Wait::Command));
        time.polling_seconds += within(|wait| matches!(wait, Wait::Polling));
        time.agent_seconds += within(|wait| matches!(wait, Wait::Agents));
        time.person_seconds += within(|wait| matches!(wait, Wait::Person));
        time.other_tool_seconds += within(|wait| matches!(wait, Wait::Other));
    }
    Ok(Waits {
        turn_time,
        project_seconds,
        slow_programs: slow_programs(programs),
    })
}

/// Harness, session and project identity.
type SessionKey = (String, String, Option<String>);

/// Finished turns by session.
fn read_turn_spans(
    transaction: &rusqlite::Transaction<'_>,
    bounds: &Bounds,
) -> Result<BTreeMap<SessionKey, Vec<Span>>> {
    let mut statement = transaction
        .prepare(
            "SELECT s.harness, s.session_id, 'turn ' || t.native_turn_id, t.started_at_epoch, t.ended_at_epoch,
                    s.project_id
             FROM sessions s CROSS JOIN turns t
             WHERE t.session_id = s.session_id AND t.started_at_epoch >= ?1 AND t.started_at_epoch < ?2
               AND (?3 IS NULL OR s.harness = ?3) AND t.ended_at_epoch >= t.started_at_epoch
             ORDER BY s.started_at_epoch, s.session_id",
        )
        .map_err(|error| sqlite_error("prepare turn times", &error))?;
    let rows = statement
        .query_map(bounds.params(), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                (row.get::<_, i64>(3)?, row.get::<_, i64>(4)?),
                row.get::<_, Option<String>>(5)?,
            ))
        })
        .map_err(|error| sqlite_error("query turn times", &error))?;
    let mut forks = Forks::default();
    let mut turns = BTreeMap::<SessionKey, Vec<Span>>::new();
    for row in rows {
        let (harness, session, native, span, project) =
            row.map_err(|error| sqlite_error("read turn times", &error))?;
        if forks.keeps(&harness, &session, native) {
            turns
                .entry((harness, session, project))
                .or_default()
                .push(span);
        }
    }
    Ok(turns)
}

/// Finished calls by session with what each waited for. Also tallies shell programs.
fn read_call_spans(
    transaction: &rusqlite::Transaction<'_>,
    bounds: &Bounds,
    programs: &mut BTreeMap<String, ProgramTally>,
) -> Result<HashMap<String, Vec<(Wait, Span)>>> {
    let mut statement = transaction
        .prepare(&format!(
            "SELECT s.harness, s.session_id, t.native_tool_call_id, t.started_at_epoch, t.ended_at_epoch,
                    t.tool_name, {blocked},
                    CASE WHEN t.tool_name IN ({shell}) THEN t.input_json END
             FROM sessions s CROSS JOIN tool_calls t
             WHERE t.session_id = s.session_id AND t.started_at_epoch >= ?1 AND t.started_at_epoch < ?2
               AND (?3 IS NULL OR s.harness = ?3) AND t.ended_at_epoch >= t.started_at_epoch
               AND t.state IN ('succeeded', 'failed')
               AND substr(coalesce(t.output_json, ''), 2, {lost}) <> '{LOST_PREFIX}'
             ORDER BY s.started_at_epoch, s.session_id, t.started_at_epoch, t.tool_call_id",
            blocked = blocked_sql(),
            shell = shell_tools_sql(),
            lost = LOST_PREFIX.len(),
        ))
        .map_err(|error| sqlite_error("prepare call times", &error))?;
    let mut rows = statement
        .query(bounds.params())
        .map_err(|error| sqlite_error("query call times", &error))?;
    let mut forks = Forks::default();
    let mut calls = HashMap::<String, Vec<(Wait, Span)>>::new();
    while let Some(row) = rows
        .next()
        .map_err(|error| sqlite_error("read call times", &error))?
    {
        let field = |error| sqlite_error("read call time field", &error);
        let harness = row.get::<_, String>(0).map_err(field)?;
        let session = row.get::<_, String>(1).map_err(field)?;
        if !forks.keeps(&harness, &session, row.get(2).map_err(field)?) {
            continue;
        }
        let span = (row.get(3).map_err(field)?, row.get(4).map_err(field)?);
        let seconds = length(&[span]);
        let tool = row.get::<_, String>(5).map_err(field)?;
        let blocked = row.get::<_, bool>(6).map_err(field)?;
        let input = row.get::<_, Option<String>>(7).map_err(field)?;
        let wait = if AGENT_TOOLS.contains(&tool.as_str()) {
            Wait::Agents
        } else if blocked || PERSON_TOOLS.contains(&tool.as_str()) {
            Wait::Person
        } else if SHELL_TOOLS.contains(&tool.as_str()) {
            let command = input
                .as_deref()
                .and_then(stored_command)
                .map(|(command, _)| without_heredocs(&command));
            if command
                .as_deref()
                .is_some_and(|command| is_polling(command, seconds))
            {
                Wait::Polling
            } else {
                if let Some(program) = command.as_deref().and_then(timed_program) {
                    let tally = programs.entry(program).or_default();
                    tally.calls += 1;
                    tally.seconds += seconds;
                    tally.longest = tally.longest.max(seconds);
                    *tally.tools.entry(tool).or_default() += seconds;
                }
                Wait::Command
            }
        } else {
            Wait::Other
        };
        calls.entry(session).or_default().push((wait, span));
    }
    Ok(calls)
}

/// Programs that took any time, longest total first.
fn slow_programs(programs: BTreeMap<String, ProgramTally>) -> Vec<SlowProgram> {
    let mut programs = programs
        .into_iter()
        .filter(|(_, tally)| tally.seconds > 0)
        .filter_map(|(program, tally)| {
            let (tool_name, _) = tally.tools.into_iter().max_by_key(|(_, time)| *time)?;
            Some(SlowProgram {
                program,
                tool_name,
                calls: tally.calls,
                seconds: tally.seconds,
                longest_seconds: tally.longest,
            })
        })
        .collect::<Vec<_>>();
    programs.sort_by(|a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| a.program.cmp(&b.program))
    });
    programs.truncate(MAX_SLOW_PROGRAMS);
    programs
}

#[cfg(test)]
#[path = "store_waits_tests.rs"]
mod tests;
