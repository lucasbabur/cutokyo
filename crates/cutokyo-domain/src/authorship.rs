//! Who wrote a user-role message.

/// Claude writes this user message when the person interrupts a turn.
pub const CLAUDE_INTERRUPT_PREFIX: &str = "[Request interrupted by user";
/// Claude starts the first user message after a compaction with this text.
pub const CLAUDE_COMPACTION_PREFIX: &str =
    "This session is being continued from a previous conversation";
/// User-role messages that the harness, not the person, wrote.
const MACHINE_PREFIXES: [&str; 15] = [
    CLAUDE_INTERRUPT_PREFIX,
    CLAUDE_COMPACTION_PREFIX,
    "<task-notification>",
    "<command-name>",
    "<command-message>",
    "<local-command-stdout>",
    "<local-command-stderr>",
    "<local-command-caveat>",
    "<system-reminder>",
    "Caveat: The messages below",
    "Base directory for this skill:",
    "Stop hook feedback:",
    "<bash-stdout>",
    "<bash-stderr>",
    "<artifact-content-authored-by-others/>",
];

/// T3 Code sends these through the agent the way it sends what the person types: prompts
/// from other agents, scheduled tasks and its own restarts.
const T3_CODE_PREFIXES: [&str; 3] = [
    "[T3 Code: ",
    "Delegated task node:",
    "Continue where you left off. Your last turn was cut short,",
];

/// Whether T3 Code, not the person using it, wrote a prompt.
#[must_use]
pub fn is_t3_code_message(text: &str) -> bool {
    T3_CODE_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

/// Whether a user-role message opens the way only harness-written ones do.
#[must_use]
pub fn is_machine_message(text: &str) -> bool {
    MACHINE_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
}
