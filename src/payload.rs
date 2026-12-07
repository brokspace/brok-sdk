//! Typed payloads for the well-known Brokspace topics.
//!
//! Every struct implements [`Payload`], which binds it to its topic so that
//! [`crate::Event::from_payload`] and [`crate::Event::decode`] stay type safe.
//! Shards are free to define their own payloads for their own topics.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A serializable payload bound to a topic.
pub trait Payload: Serialize + DeserializeOwned {
    /// The topic this payload is published on.
    const TOPIC: &'static str;
}

macro_rules! payload {
    ($ty:ty => $topic:expr) => {
        impl Payload for $ty {
            const TOPIC: &'static str = $topic;
        }
    };
}

/// Well-known topic names.
pub mod topics {
    /// Workspace files changed on disk ([`super::FileChanged`]).
    pub const FILE_CHANGED: &str = "file:changed";
    /// Search request handled by the index service ([`super::SearchRequest`]).
    pub const INDEX_SEARCH: &str = "index:search";
    /// Search reply ([`super::SearchResults`]).
    pub const INDEX_SEARCH_RESULT: &str = "index:search.result";
    /// The index finished an update ([`super::IndexUpdated`]).
    pub const INDEX_UPDATED: &str = "index:updated";
    /// Question for the agent ([`super::AskRequest`]).
    pub const AGENT_ASK: &str = "agent:ask";
    /// Streamed answer fragment ([`super::AskChunk`]).
    pub const AGENT_ASK_CHUNK: &str = "agent:ask.chunk";
    /// Answer complete ([`super::AskDone`]).
    pub const AGENT_ASK_DONE: &str = "agent:ask.done";
    /// Answer failed ([`super::AskFailed`]).
    pub const AGENT_ASK_ERROR: &str = "agent:ask.error";
    /// Pre-indexation review outcome ([`super::ReviewResult`]).
    pub const REVIEW_RESULT: &str = "review:result";
    /// The runtime is shutting down ([`super::Shutdown`]).
    pub const SYSTEM_SHUTDOWN: &str = "system:shutdown";
    /// Whoever asked has left ([`super::RequestCancelled`]).
    pub const SYSTEM_REQUEST_CANCELLED: &str = "system:request.cancelled";
    /// Paths a shard's guard refused ([`super::GuardRefusals`]).
    pub const GUARD_REFUSED: &str = "guard:refused";
}

/// Files changed in the workspace. Paths are relative to the workspace root
/// and always use `/` as separator.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChanged {
    /// Added or modified files.
    #[serde(default)]
    pub changed: Vec<String>,
    /// Removed files.
    #[serde(default)]
    pub deleted: Vec<String>,
    /// The Meta Workspace member the paths belong to: they are then relative
    /// to that member's folder, not to the workspace root. Unset for the
    /// workspace itself, as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}
payload!(FileChanged => topics::FILE_CHANGED);

/// Hybrid search request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SearchRequest {
    /// Free text query.
    pub query: String,
    /// Maximum number of hits.
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// Restrict (or prioritise) a partition, e.g. a submodule path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    /// Where to look. The default, this workspace only, is not sent.
    #[serde(default, skip_serializing_if = "SearchScope::is_default")]
    pub scope: SearchScope,
}
payload!(SearchRequest => topics::INDEX_SEARCH);

impl SearchRequest {
    /// A request for the default number of hits in this workspace only.
    pub fn new(query: impl Into<String>) -> Self {
        Self { query: query.into(), limit: default_limit(), focus: None, scope: SearchScope::Repository }
    }

    /// Sets the maximum number of hits.
    #[must_use]
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    /// Restricts (or prioritises) a partition.
    #[must_use]
    pub fn focus(mut self, focus: Option<String>) -> Self {
        self.focus = focus;
        self
    }

    /// Sets where to look.
    #[must_use]
    pub fn scope(mut self, scope: SearchScope) -> Self {
        self.scope = scope;
        self
    }
}

/// Where a [`SearchRequest`] looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    /// This workspace only.
    #[default]
    Repository,
    /// This workspace and the Meta Workspace members that have a Brokspace.
    /// Hits from a member have their path prefixed with `member:`. An older
    /// index service ignores the scope and answers for this workspace only.
    Workspace,
}

impl SearchScope {
    fn is_default(&self) -> bool {
        *self == Self::Repository
    }
}

fn default_limit() -> usize {
    8
}

/// A single search hit: one AST chunk plus its metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    /// Stable chunk id.
    pub chunk_id: String,
    /// Partition (root workspace or submodule) the chunk belongs to.
    pub partition: String,
    /// Workspace relative file path.
    pub path: String,
    /// Detected language.
    pub language: String,
    /// Syntactic kind (`function`, `class`, `section`, ...).
    pub kind: String,
    /// Symbol name when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// Signature line(s) when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    /// 1-based first line.
    pub start_line: u32,
    /// 1-based last line (inclusive).
    pub end_line: u32,
    /// Fused relevance score (higher is better).
    pub score: f32,
    /// Chunk source text.
    pub content: String,
}

/// Reply to a [`SearchRequest`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchResults {
    /// Ranked hits.
    pub hits: Vec<SearchHit>,
    /// Whether vector search contributed (false = BM25 only).
    #[serde(default)]
    pub semantic: bool,
}
payload!(SearchResults => topics::INDEX_SEARCH_RESULT);

/// Emitted after the index applied an update.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexUpdated {
    /// Files (re)indexed.
    pub files_indexed: usize,
    /// Files removed from the index.
    pub files_removed: usize,
    /// Chunks written.
    pub chunks: usize,
    /// Wall clock time spent.
    pub duration_ms: u64,
}
payload!(IndexUpdated => topics::INDEX_UPDATED);

/// A question for the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRequest {
    /// The user prompt.
    pub prompt: String,
    /// LLM provider override (a key of `llm.providers` in `brok.yml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Number of context chunks to retrieve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_chunks: Option<usize>,
    /// Run the request under a skill's instructions (`brok skill run`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<SkillInvocation>,
    /// Earlier turns of the conversation, oldest first (`brok chat`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<ChatTurn>,
    /// How to answer: a workflow of the agent's orchestration (`review`,
    /// `panel`). Unset: the agent's own default. Agents without
    /// orchestration ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
}

/// Who said a [`ChatTurn`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    /// The person asking.
    User,
    /// The agent.
    Assistant,
}

/// One earlier message of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn {
    /// Speaker.
    pub role: ChatRole,
    /// What was said.
    pub content: String,
}
payload!(AskRequest => topics::AGENT_ASK);

/// A skill applied to an [`AskRequest`]: its instructions steer the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillInvocation {
    /// Skill name, e.g. `code-review`.
    pub name: String,
    /// The body of the skill's `SKILL.md` (frontmatter removed), plus any
    /// reference files the runner chose to inline.
    pub instructions: String,
}

/// A streamed fragment of an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskChunk {
    /// Text to append to the answer.
    pub text: String,
}
payload!(AskChunk => topics::AGENT_ASK_CHUNK);

/// A source used to build the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    /// Workspace relative path.
    pub path: String,
    /// 1-based first line.
    pub start_line: u32,
    /// 1-based last line.
    pub end_line: u32,
    /// Symbol name when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
}

/// The answer finished successfully.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskDone {
    /// Provider key used.
    pub provider: String,
    /// Model used.
    pub model: String,
    /// Context sources fed to the model.
    #[serde(default)]
    pub sources: Vec<SourceRef>,
    /// The model calls a workflow made, in order, when the answer came from
    /// one. Counts and names only, never text. Empty for a single answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<RunStep>,
    /// Tokens the provider reported for this answer, summed over the model
    /// calls of a workflow. Absent when the provider reported none (an
    /// estimate is never sent here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
}

/// Token counts reported by a model provider. Counts only, never text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Tokens of the prompt (instructions, history, context and question).
    #[serde(default)]
    pub input_tokens: u64,
    /// Tokens the model generated.
    #[serde(default)]
    pub output_tokens: u64,
}

/// One model call of a workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunStep {
    /// The role it served (`primary`, `planner`, `reviewer`, `synthesizer`).
    pub role: String,
    /// Provider key.
    pub provider: String,
    /// Model name.
    pub model: String,
    /// Whether the call produced an answer.
    pub ok: bool,
}
payload!(AskDone => topics::AGENT_ASK_DONE);

/// The answer failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskFailed {
    /// What went wrong.
    pub message: String,
}
payload!(AskFailed => topics::AGENT_ASK_ERROR);

/// Verdict of a pre-indexation review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewVerdict {
    /// Nothing to report.
    Pass,
    /// Worth a look.
    Warn,
    /// Likely defect or security problem.
    Fail,
}

/// Outcome of the agent's pre-indexation review of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewResult {
    /// Workspace relative path.
    pub path: String,
    /// Verdict.
    pub verdict: ReviewVerdict,
    /// Short human readable summary.
    pub summary: String,
}
payload!(ReviewResult => topics::REVIEW_RESULT);

/// The runtime is shutting down; shards should exit promptly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shutdown {
    /// Optional reason.
    #[serde(default)]
    pub reason: String,
}
payload!(Shutdown => topics::SYSTEM_SHUTDOWN);

/// The client that published a request left the bus before it was answered:
/// whoever is working on it should stop, including calls it pays for.
///
/// Published by the runtime only, to the sessions that received the request,
/// without a subscription. Today it is sent for [`AskRequest`]; a runtime that
/// predates it never sends it, and a shard that predates it may ignore it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestCancelled {
    /// [`Event::id`](crate::Event::id) of the request.
    pub request: Uuid,
}
payload!(RequestCancelled => topics::SYSTEM_REQUEST_CANCELLED);

/// How many paths a shard's [`Guard`](crate::Guard) refused since it started:
/// totals and counts only, never the paths. The bus names the sender in
/// [`Event::source`](crate::Event::source).
///
/// A shard publishes it about itself, so it is a debugging aid, not an audit
/// record. The manifest must list the topic in `publishes_to`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct GuardRefusals {
    /// Refused read paths.
    #[serde(default)]
    pub read: u64,
    /// Refused write paths.
    #[serde(default)]
    pub write: u64,
}
payload!(GuardRefusals => topics::GUARD_REFUSED);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topic::Topic;

    #[test]
    fn all_topics_are_valid() {
        for topic in [
            FileChanged::TOPIC,
            SearchRequest::TOPIC,
            SearchResults::TOPIC,
            IndexUpdated::TOPIC,
            AskRequest::TOPIC,
            AskChunk::TOPIC,
            AskDone::TOPIC,
            AskFailed::TOPIC,
            ReviewResult::TOPIC,
            Shutdown::TOPIC,
            RequestCancelled::TOPIC,
            GuardRefusals::TOPIC,
        ] {
            Topic::new(topic).unwrap();
        }
    }

    #[test]
    fn a_cancellation_names_its_request() {
        let request = Uuid::new_v4();
        let json = serde_json::to_value(RequestCancelled { request }).unwrap();
        assert_eq!(json, serde_json::json!({ "request": request.to_string() }));
        assert_eq!(serde_json::from_value::<RequestCancelled>(json).unwrap().request, request);
        assert!(RequestCancelled::TOPIC.starts_with("system:"), "only the runtime may publish it");
    }

    #[test]
    fn search_request_defaults() {
        let req: SearchRequest = serde_json::from_str(r#"{"query":"bus"}"#).unwrap();
        assert_eq!(req.limit, 8);
        assert_eq!(req.focus, None);
        assert_eq!(req.scope, SearchScope::Repository);
    }

    #[test]
    fn scope_is_only_sent_when_it_widens_the_search() {
        let json = serde_json::to_value(SearchRequest::new("bus")).unwrap();
        assert!(json.get("scope").is_none());
        let wide = SearchRequest::new("bus").limit(3).scope(SearchScope::Workspace);
        let json = serde_json::to_value(&wide).unwrap();
        assert_eq!(json["scope"], "workspace");
        assert_eq!(serde_json::from_value::<SearchRequest>(json).unwrap(), wide);
    }

    #[test]
    fn usage_is_optional_and_counts_only() {
        use serde_json::json;
        // An answer of an agent that does not report usage parses, and none is written.
        let old: AskDone = serde_json::from_value(json!({ "provider": "p", "model": "m", "sources": [] })).unwrap();
        assert_eq!(old.usage, None);
        assert!(serde_json::to_value(&old).unwrap().get("usage").is_none());

        let done = AskDone {
            provider: "p".into(),
            model: "m".into(),
            usage: Some(TokenUsage { input_tokens: 1200, output_tokens: 80 }),
            ..Default::default()
        };
        let json = serde_json::to_value(&done).unwrap();
        assert_eq!(json["usage"], json!({ "input_tokens": 1200, "output_tokens": 80 }));
        assert_eq!(serde_json::from_value::<AskDone>(json).unwrap(), done);
        // A provider that reports only one of the two still parses.
        let partial: TokenUsage = serde_json::from_value(json!({ "output_tokens": 5 })).unwrap();
        assert_eq!(partial, TokenUsage { input_tokens: 0, output_tokens: 5 });
    }

    #[test]
    fn the_fields_of_0_4_are_additive() {
        use serde_json::json;
        // Payloads of 0.3 still parse, and nothing new is written when unused.
        let old: FileChanged = serde_json::from_value(json!({ "changed": ["a.rs"], "deleted": [] })).unwrap();
        assert_eq!(old.member, None);
        assert!(serde_json::to_value(&old).unwrap().get("member").is_none());
        let ask: AskRequest = serde_json::from_value(json!({ "prompt": "q" })).unwrap();
        assert_eq!(ask.workflow, None);
        assert!(serde_json::to_value(&ask).unwrap().get("workflow").is_none());
        let done: AskDone = serde_json::from_value(json!({ "provider": "p", "model": "m" })).unwrap();
        assert!(done.steps.is_empty());
        assert!(serde_json::to_value(&done).unwrap().get("steps").is_none());

        // And they round trip.
        let member =
            FileChanged { changed: vec!["src/api.rs".into()], member: Some("api".into()), ..Default::default() };
        assert_eq!(serde_json::from_value::<FileChanged>(serde_json::to_value(&member).unwrap()).unwrap(), member);
        let steps = AskDone {
            provider: "p".into(),
            model: "m".into(),
            sources: vec![],
            steps: vec![RunStep { role: "reviewer".into(), provider: "p".into(), model: "m".into(), ok: true }],
            usage: None,
        };
        assert_eq!(serde_json::from_value::<AskDone>(serde_json::to_value(&steps).unwrap()).unwrap(), steps);
    }
}
