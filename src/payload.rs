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
    /// Context Pack request handled by the index service ([`super::PackRequest`]).
    pub const INDEX_PACK: &str = "index:pack";
    /// Context Pack reply ([`super::PackReply`]).
    pub const INDEX_PACK_RESULT: &str = "index:pack.result";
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

/// Asks the index service for a Context Pack: what bears on one task, as
/// `brok pack` and the MCP tool `brok_pack` build it. Publishing `index:pack`
/// must be allowed by the shard's `publishes_to`. A pack holds what matches of
/// the code, memories (private and global ones included, as search does), ADR
/// files and recent commit subjects.
///
/// Only a runtime that lists `index:pack` in [`crate::env::REQUESTS`] answers:
/// with an older one nobody does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PackRequest {
    /// The task, in words.
    pub task: String,
    /// Files or folders it is about, relative to the workspace root.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Functions, types and other names it is about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<String>,
    /// At most this many estimated tokens of text; unset, the runtime's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<usize>,
    /// At most this many bytes of text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
}
payload!(PackRequest => topics::INDEX_PACK);

impl PackRequest {
    /// A pack for `task` with the runtime's default limits.
    pub fn new(task: impl Into<String>) -> Self {
        Self { task: task.into(), ..Self::default() }
    }

    /// Names the files or folders the task is about.
    #[must_use]
    pub fn paths(mut self, paths: Vec<String>) -> Self {
        self.paths = paths;
        self
    }

    /// Names the symbols the task is about.
    #[must_use]
    pub fn symbols(mut self, symbols: Vec<String>) -> Self {
        self.symbols = symbols;
        self
    }

    /// Limits the estimated tokens of the pack's text.
    #[must_use]
    pub fn max_tokens(mut self, max_tokens: Option<usize>) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    /// Limits the bytes of the pack's text.
    #[must_use]
    pub fn max_bytes(mut self, max_bytes: Option<usize>) -> Self {
        self.max_bytes = max_bytes;
        self
    }
}

/// Reply to a [`PackRequest`]: the pack, or why there is none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PackReply {
    /// The pack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<ContextPack>,
    /// Why the request could not be answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
payload!(PackReply => topics::INDEX_PACK_RESULT);

/// A Context Pack, the document `brok pack --json` prints. `schema` is 1: it
/// grows when a field is removed or changes meaning, not when one is added.
/// Words such as `section`, `standing` and `status` are strings, so a new value
/// does not break a reader.
///
/// Everything copied from sources is untrusted data: put `text` in a prompt as
/// it is, not your own rendering of the items.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ContextPack {
    /// Version of this shape.
    pub schema: u32,
    /// The task, secrets masked.
    pub task: String,
    /// The paths it was built for.
    pub paths: Vec<String>,
    /// The symbols looked up.
    pub symbols: Vec<String>,
    /// The state of the index behind it.
    pub index: PackIndex,
    /// The limits applied to `text`.
    pub limits: PackLimits,
    /// Estimated tokens of `text`.
    pub estimated_tokens: usize,
    /// Bytes of `text`.
    pub bytes: usize,
    /// What is in it, in the order of `text`.
    pub items: Vec<PackItem>,
    /// What matched and is not in it.
    pub omitted: PackOmitted,
    /// What could not be done.
    pub notes: Vec<String>,
    /// The pack as text for a prompt, within the limits.
    pub text: String,
}

/// The state of the index behind a [`ContextPack`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PackIndex {
    /// `current`, `stale`, `partial` or `missing`.
    pub status: String,
    /// Files that differ from the index.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stale_files: Vec<String>,
}

/// The limits a [`ContextPack`] was built with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PackLimits {
    /// Estimated tokens of the text.
    pub max_tokens: usize,
    /// Bytes of the text.
    pub max_bytes: usize,
}

/// One thing in a [`ContextPack`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PackItem {
    /// `decisions`, `risks`, `conventions`, `code` or `changes`.
    pub section: String,
    /// `code`, `test`, `doc`, `commit`, or the kind of a memory.
    pub kind: String,
    /// What to cite it by: `path:start-end`, `<scope>:<id>`, `adr:<id>`,
    /// `commit:<hash>`.
    #[serde(rename = "ref")]
    pub reference: String,
    /// A title, a symbol or a commit subject.
    pub title: String,
    /// The scope of knowledge; absent for code and commits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The memory id, or the name of the ADR file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The linked workspace it comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Its file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// First line, only when the file is what was indexed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    /// Last line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// When a commit was made or knowledge last changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// How far it can be relied on: `confirmed`, `repository` or `suggestion`.
    pub standing: String,
    /// `active`, `needs-review`, `stale` or `superseded`.
    pub status: String,
    /// The file changed since it was indexed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub index_stale: bool,
    /// Why it is here.
    pub why: Vec<String>,
    /// What knowledge is linked to, as in the JSON of memories.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<serde_json::Value>,
    /// Why it should be reviewed, as in the JSON of memories.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub signals: Vec<serde_json::Value>,
    /// What it replaces.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub supersedes: Vec<String>,
    /// What replaced it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub superseded_by: Vec<String>,
    /// The text, or an excerpt of it.
    pub content: String,
    /// `content` is a part of the whole.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// Of its part of the text.
    pub estimated_tokens: usize,
}

/// What a [`ContextPack`] left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PackOmitted {
    /// All of it.
    pub total: usize,
    /// How many for each reason (`size`, `section-limit`, `low-relevance`,
    /// `duplicate`, `superseded`, `gone`).
    pub by_reason: std::collections::BTreeMap<String, usize>,
    /// Some of them by name.
    pub items: Vec<PackLeft>,
}

/// One thing a [`ContextPack`] left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PackLeft {
    /// As the item would have been named.
    #[serde(rename = "ref")]
    pub reference: String,
    /// Where it would have been.
    pub section: String,
    /// Why not.
    pub reason: String,
}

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
    /// 1-based first line; 0 when the source has no line numbers.
    pub start_line: u32,
    /// 1-based last line; 0 when the source has no line numbers.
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
    /// Whether a Context Pack was part of the prompt, when the agent looked for
    /// one. Counts and a reason, never text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<PackUse>,
}

/// What became of the Context Pack of an answer ([`AskDone::pack`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PackUse {
    /// Whether the pack was part of the prompt.
    pub used: bool,
    /// Items of the pack in the prompt.
    pub items: usize,
    /// Everything the pack left out (`omitted.total`), weak matches and
    /// duplicates included.
    pub omitted: usize,
    /// Of those, what did not fit in the size limit.
    pub cut_to_fit: usize,
    /// Why no pack was used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl PackUse {
    /// A pack that is part of the prompt.
    pub fn included(items: usize, omitted: usize, cut_to_fit: usize) -> Self {
        Self { used: true, items, omitted, cut_to_fit, reason: None }
    }

    /// No pack, and why.
    pub fn not_used(reason: impl Into<String>) -> Self {
        Self { reason: Some(reason.into()), ..Self::default() }
    }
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
            pack: None,
        };
        assert_eq!(serde_json::from_value::<AskDone>(serde_json::to_value(&steps).unwrap()).unwrap(), steps);
    }

    #[test]
    fn a_pack_request_and_reply_round_trip() {
        use serde_json::json;
        assert_eq!(serde_json::to_value(PackRequest::new("t")).unwrap(), json!({ "task": "t" }));
        let request = PackRequest::new("t").paths(vec!["src".into()]).max_tokens(Some(700));
        let sent = serde_json::to_value(&request).unwrap();
        assert_eq!(sent, json!({ "task": "t", "paths": ["src"], "max_tokens": 700 }));
        assert_eq!(serde_json::from_value::<PackRequest>(sent).unwrap(), request);

        // The names of `brok pack --json`; a field added later is ignored.
        let document = json!({
            "pack": {
                "schema": 1, "text": "# Context Pack", "later": true,
                "index": { "status": "current" },
                "items": [{ "section": "decisions", "kind": "decision", "ref": "shared:a",
                            "standing": "repository", "status": "stale", "path": "a.md", "content": "c" }],
                "omitted": { "total": 3, "by_reason": { "size": 1 },
                             "items": [{ "ref": "shared:b", "section": "decisions", "reason": "size" }] }
            }
        });
        let reply: PackReply = serde_json::from_value(document).unwrap();
        let pack = reply.pack.clone().unwrap();
        assert_eq!((pack.items[0].reference.as_str(), pack.items[0].status.as_str()), ("shared:a", "stale"));
        assert_eq!((pack.omitted.total, pack.omitted.by_reason["size"]), (3, 1));
        assert_eq!(reply.error, None);
        let written = serde_json::to_value(&reply).unwrap();
        assert_eq!(written["pack"]["items"][0]["ref"], "shared:a");
        assert_eq!(serde_json::from_value::<PackReply>(written).unwrap(), reply);
        let failed: PackReply = serde_json::from_value(json!({ "error": "no" })).unwrap();
        assert!(failed.pack.is_none() && failed.error.is_some());
    }

    #[test]
    fn the_pack_of_an_answer_is_additive() {
        use serde_json::json;
        let old: AskDone = serde_json::from_value(json!({ "provider": "p", "model": "m" })).unwrap();
        assert_eq!(old.pack, None);
        assert!(serde_json::to_value(&old).unwrap().get("pack").is_none());
        let done = AskDone { pack: Some(PackUse::included(2, 5, 1)), ..AskDone::default() };
        let json = serde_json::to_value(&done).unwrap();
        assert_eq!(json["pack"], json!({ "used": true, "items": 2, "omitted": 5, "cut_to_fit": 1 }));
        assert_eq!(serde_json::from_value::<AskDone>(json).unwrap(), done);
        assert_eq!(serde_json::to_value(PackUse::not_used("why")).unwrap()["reason"], "why");
    }
}
