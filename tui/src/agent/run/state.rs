//! What the tool loop of [`super::run`] knows between two requests: the caps
//! it has reached, the rounds it has taken and what the model has done. Each
//! stop rule of the loop is a method here.

use kimun_core::nfs::VaultPath;

use crate::agent::llm::ChatMessage;
use crate::agent::tools::ToolOutput;

use super::{BUDGET_TEXT, CLOSING_ROUNDS, MALFORMED_LIMIT, call_summary};

/// The tools one request offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Offer {
    /// Every tool of the turn.
    All,
    /// `propose_action` alone, after the read rounds or at the prompt cap.
    Closing,
    /// No tool: the model must answer.
    Nothing,
}

/// What the loop knows between two requests.
pub(super) struct LoopState {
    /// A lint or ingest run that may propose: after the read rounds, or at
    /// the prompt cap, it keeps offering `propose_action` alone.
    closing: bool,
    /// An ingest run, or a lint run that has findings, expects proposals. A
    /// model can answer with text only and call no tool, so no card appears.
    /// The loop then asks once more.
    expects_proposals: bool,
    /// The budget text was sent: no tools are offered any more.
    forced: bool,
    /// The prompt cap was reached in a lint or ingest run: reading is closed,
    /// and `propose_action` stays offered as after the read rounds.
    prompt_capped: bool,
    /// Rounds taken with `propose_action` alone.
    closing_rounds: usize,
    malformed_in_a_row: usize,
    /// The loop asked the model again for its proposals.
    asked_again: bool,
    /// The text-only answer that made the loop ask again. When the retry also
    /// proposes nothing, it is kept.
    first_answer: Option<String>,
    /// Whether a `wiki_catalogue` call returned its list.
    read_catalogue: bool,
    /// The tool rounds of the turn ([`super::Limits::rounds`]).
    max_rounds: usize,
    /// The prompt reached its size limit, in any kind of run.
    reached_prompt_cap: bool,
    /// The names of the tools the model called, for the log.
    called: Vec<String>,
    /// The variants of each `search` call, in order.
    searches: Vec<Vec<String>>,
    /// Each note a `read` or `journal` call served, without duplicates.
    reads: Vec<VaultPath>,
}

impl LoopState {
    pub(super) fn new(closing: bool, expects_proposals: bool, max_rounds: usize) -> Self {
        Self {
            closing,
            expects_proposals,
            forced: false,
            prompt_capped: false,
            closing_rounds: 0,
            malformed_in_a_row: 0,
            asked_again: false,
            first_answer: None,
            read_catalogue: false,
            max_rounds,
            reached_prompt_cap: false,
            called: Vec::new(),
            searches: Vec::new(),
            reads: Vec::new(),
        }
    }

    // ── The caps ──

    /// The read rounds are spent, or the prompt cap closed reading.
    pub(super) fn past_cap(&self, rounds: u8) -> bool {
        usize::from(rounds) >= self.max_rounds || self.prompt_capped
    }

    /// The caps are reached and no closing tool is left: the next request
    /// goes with the budget text and no tools.
    pub(super) fn must_force_answer(&self, rounds: u8) -> bool {
        !self.forced && self.past_cap(rounds) && !self.closing
    }

    /// Sends the budget text: from now on no tool is offered.
    pub(super) fn force_answer(&mut self, messages: &mut Vec<ChatMessage>) {
        self.forced = true;
        messages.push(ChatMessage::User(BUDGET_TEXT.to_string()));
    }

    /// The budget text was sent.
    pub(super) fn answer_forced(&self) -> bool {
        self.forced
    }

    /// The prompt size is still checked: no cap has closed the tools yet.
    pub(super) fn must_check_prompt_size(&self) -> bool {
        !self.forced && !self.prompt_capped
    }

    /// The prompt reached the size cap. A lint or ingest run keeps
    /// `propose_action`, so the fixes it found can still be queued; any other
    /// run must answer.
    pub(super) fn close_for_prompt_cap(&mut self, messages: &mut Vec<ChatMessage>) {
        self.reached_prompt_cap = true;
        if self.closing {
            self.prompt_capped = true;
        } else {
            self.force_answer(messages);
        }
    }

    /// The prompt reached its size limit this turn.
    pub(super) fn reached_prompt_cap(&self) -> bool {
        self.reached_prompt_cap
    }

    /// The tools this request offers.
    pub(super) fn offer(&self, rounds: u8) -> Offer {
        if self.forced {
            Offer::Nothing
        } else if self.past_cap(rounds) {
            Offer::Closing
        } else {
            Offer::All
        }
    }

    /// This request offers no read tool, so a refusal of a tool-less request
    /// is the cap and not a provider failure.
    pub(super) fn tools_withheld(&self, rounds: u8) -> bool {
        self.forced || self.past_cap(rounds)
    }

    /// A closing round is still allowed.
    pub(super) fn closing_round_left(&self) -> bool {
        self.closing_rounds < CLOSING_ROUNDS
    }

    pub(super) fn take_closing_round(&mut self) {
        self.closing_rounds += 1;
    }

    pub(super) fn closing_rounds(&self) -> usize {
        self.closing_rounds
    }

    /// The number of this round for the log, closing rounds included.
    pub(super) fn round_number(&self, rounds: u8) -> usize {
        usize::from(rounds) + self.closing_rounds + 1
    }

    // ── Malformed calls ──

    /// A call that parsed: the run of malformed calls ends.
    pub(super) fn call_parsed(&mut self) {
        self.malformed_in_a_row = 0;
    }

    /// Counts a malformed call. `true` when there are enough in a row to end
    /// the loop.
    pub(super) fn count_malformed_call(&mut self) -> bool {
        self.malformed_in_a_row += 1;
        self.malformed_in_a_row >= MALFORMED_LIMIT
    }

    // ── A text answer ──

    /// The model answered with text only where proposals were expected, and
    /// has not been asked again yet.
    pub(super) fn must_ask_again(&self, no_proposals: bool) -> bool {
        self.expects_proposals && no_proposals && !self.asked_again && !self.forced
    }

    /// Keeps the text-only answer that made the loop ask again.
    pub(super) fn ask_again(&mut self, answer: &str) {
        self.asked_again = true;
        self.first_answer = Some(answer.to_string());
    }

    /// The answer of the turn. When the retry also proposes nothing, the
    /// first answer comes first, unless the retry repeats it.
    pub(super) fn final_answer(&mut self, text: String, no_proposals: bool) -> String {
        match self.first_answer.take() {
            Some(first) if no_proposals && !text.contains(first.trim()) => {
                format!("{}\n\n{}", first.trim_end(), text.trim_start())
            }
            _ => text,
        }
    }

    // ── What the model did ──

    /// Notes the names of the tools the model called, for the log.
    pub(super) fn note_calls(&mut self, names: Vec<String>) {
        self.called.extend(names);
    }

    /// The tools the model called so far as counts, for the log.
    pub(super) fn call_summary(&self) -> String {
        call_summary(&self.called)
    }

    /// Notes that a `wiki_catalogue` call returned its list.
    pub(super) fn note_catalogue_read(&mut self) {
        self.read_catalogue = true;
    }

    pub(super) fn read_catalogue(&self) -> bool {
        self.read_catalogue
    }

    /// Notes a call's search variants and served notes in the outcome lists.
    pub(super) fn record(&mut self, out: &ToolOutput) {
        self.searches.extend(out.search.clone());
        for path in &out.reads {
            if !self.reads.contains(path) {
                self.reads.push(path.clone());
            }
        }
    }

    /// The searches and the reads of the turn, when it ends.
    pub(super) fn into_lists(self) -> (Vec<Vec<String>>, Vec<VaultPath>) {
        (self.searches, self.reads)
    }
}
