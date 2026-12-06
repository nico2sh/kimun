//! Task mode (CONTEXT.md: **Task mode**): a turn for a bigger job, with the
//! higher [`Limits::TASK`]. A message that starts with `task:` asks for one.
//! The turn first shows an estimate and waits: nothing goes to the AI
//! provider before the user approves it. Every change inside the task still
//! needs its own confirm. Both frontends draw the estimate from
//! [`estimate_lines`] and use the words here.

use crate::agent::context::group_thousands;
use crate::agent::run::Limits;

/// What a turn is: a chat turn, or a task with the higher limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TurnMode {
    #[default]
    Chat,
    Task,
}

impl TurnMode {
    /// The limits a turn of this mode runs with.
    pub fn limits(self) -> Limits {
        match self {
            TurnMode::Chat => Limits::CHAT,
            TurnMode::Task => Limits::TASK,
        }
    }
}

/// The words that start a task, at the start of a message. The case does
/// not matter, and a space after the colon is optional.
pub const TASK_PREFIX: &str = "task:";

/// What the composer gets from "Start a task" (leader `a t`).
pub const TASK_DRAFT: &str = "task: ";

/// What Ask says to a `task:` with nothing after it. The text stays in the
/// composer.
pub const TASK_HINT: &str =
    "Type the task after task:, for example: task: read my bee notes and write an overview.";

/// The one line a cancelled task leaves in the thread.
pub const TASK_CANCELLED: &str = "Task cancelled.";

/// Why a task that waits for approval cannot run again.
pub const TASK_WAITS: &str = "This task waits for you. Approve it or cancel it first.";

/// The heading of the estimate card.
pub const ESTIMATE_TITLE: &str = "Task estimate";

/// The label of the control that starts the task.
pub const APPROVE_LABEL: &str = "Approve";

/// The label of the control that cancels the task.
pub const CANCEL_LABEL: &str = "Cancel";

/// The text of a task when `text` starts with [`TASK_PREFIX`]: the rest,
/// trimmed. It can be empty (a `task:` alone); the caller then shows
/// [`TASK_HINT`]. `None` for any other text, also for a message that only
/// has `task:` in the middle, or a word such as `tasks`.
pub fn parse_task(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let head = text.get(..TASK_PREFIX.len())?;
    head.eq_ignore_ascii_case(TASK_PREFIX)
        .then(|| text[TASK_PREFIX.len()..].trim())
}

/// The input tokens of a task in the worst case: every request (each tool
/// round, and the final answer) near the prompt size limit. One big read
/// early in the run can put every later request there.
pub fn worst_case_input_tokens(limits: &Limits) -> usize {
    (limits.rounds + 1) * limits.prompt_tokens
}

/// The input tokens a full run usually takes: the prompt grows from small
/// to the size limit, so a request sends about half the limit on average.
pub fn usual_input_tokens(limits: &Limits) -> usize {
    worst_case_input_tokens(limits) / 2
}

/// The lines of the estimate card, in plain words: what a task is, its
/// limits, the worst case of the tokens first and the usual case after it,
/// that each step after a confirm can use as much again (the continuations
/// keep the task limits), and that nothing runs before Approve. No price:
/// Ask does not know what the provider charges.
pub fn estimate_lines(limits: &Limits) -> Vec<String> {
    vec![
        "A task can do more work than a question before it answers, so it can use more tokens."
            .to_string(),
        format!(
            "Limits: up to {} tool rounds, {} read calls, {} characters of tool results, and {} tokens in one request.",
            limits.rounds,
            limits.reads,
            group_thousands(limits.tool_chars),
            group_thousands(limits.prompt_tokens),
        ),
        format!(
            "Estimate: up to about {} tokens of input if it uses all {} rounds and every request is near the {}-token limit. A full run usually uses about half of that. Each step that starts after you confirm a change can use as much again.",
            group_thousands(worst_case_input_tokens(limits)),
            limits.rounds,
            group_thousands(limits.prompt_tokens),
        ),
        "Nothing runs before you approve. Every change still needs your confirm.".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_prefix_parsing() {
        assert_eq!(parse_task("task: do x"), Some("do x"));
        assert_eq!(parse_task("Task:do x"), Some("do x"));
        assert_eq!(parse_task("  TASK:  do x  "), Some("do x"));
        assert_eq!(parse_task("task:"), Some(""), "the caller shows the hint");
        assert_eq!(parse_task("task:   "), Some(""));
        assert_eq!(parse_task("tasks are fun"), None);
        assert_eq!(parse_task("task"), None);
        assert_eq!(parse_task("what is a task: really?"), None);
        assert_eq!(parse_task("my task: write the plan"), None);
        assert_eq!(parse_task(""), None);
        // A multi-byte first character never splits a char.
        assert_eq!(parse_task("tä"), None);
        assert_eq!(parse_task("tâsk: x"), None);
    }

    #[test]
    fn a_chat_turn_has_chat_limits_and_a_task_task_limits() {
        assert_eq!(TurnMode::default(), TurnMode::Chat);
        assert_eq!(TurnMode::Chat.limits(), Limits::CHAT);
        assert_eq!(TurnMode::Task.limits(), Limits::TASK);
    }

    #[test]
    fn the_estimate_names_the_limits_and_the_tokens_in_plain_numbers() {
        let lines = estimate_lines(&Limits::TASK);
        assert_eq!(
            lines[1],
            "Limits: up to 24 tool rounds, 40 read calls, 960,000 characters of tool results, and 180,000 tokens in one request."
        );
        assert_eq!(
            lines[2],
            "Estimate: up to about 4,500,000 tokens of input if it uses all 24 rounds and every request is near the 180,000-token limit. A full run usually uses about half of that. Each step that starts after you confirm a change can use as much again."
        );
        assert_eq!(worst_case_input_tokens(&Limits::TASK), 4_500_000);
        assert_eq!(usual_input_tokens(&Limits::TASK), 2_250_000);
        assert!(lines.iter().all(|l| !l.contains('$') && !l.contains('€')));
    }
}
