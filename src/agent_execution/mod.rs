//! The contract for agent-execution providers: Brokspace hands an installed
//! coding agent one bounded task (brokspace/brok-agent#28, brok-agent ADR 0001).
//!
//! It lives here so a shard can implement a provider. `brok-agent` implements
//! it for Claude Code, Codex, Gemini CLI, Qwen Code and declared commands.
//!
//! The rules every provider lives under:
//!
//! - **Capability based.** [`AgentProvider::detect`] reports what an installed
//!   agent can do ([`Capabilities`]); a request for anything else is refused by
//!   [`policy::authorize`], never silently narrowed or widened.
//! - **An unforgeable policy envelope.** [`AgentProvider::run`] takes an
//!   [`Authorized`], whose fields are private and which only
//!   [`policy::authorize`] builds, in this crate. A provider in any crate can
//!   read it but cannot make one, so it cannot be run without the checks.
//! - **Approval boundaries.** Writes, commands, network access and connector
//!   tools need an approval the level does not waive; a destructive action is
//!   never approved in advance.
//! - **No success the provider did not confirm.** [`event::Recorder`] decides
//!   the [`event::Status`] in one place.
//! - **Secrets stay out.** Text is masked by a redactor the host injects
//!   ([`event::Redactor`]); manifests and logs carry names, never values.
//!
//! The JSON lines a declared program prints (`brok-agent-events`) are in
//! [`wire`].

pub mod connector;
pub mod event;
pub mod policy;
pub mod wire;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use tokio::sync::watch;

pub use event::{Event, TaskResult};
pub use policy::Authorized;

/// Version of this contract. It grows when a type or a rule changes in a way
/// an adapter has to follow.
pub const CONTRACT_VERSION: u32 = 1;

/// What a run may do to the repositories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// Reads and searches; changes nothing.
    ReadOnly,
    /// Reads and answers with a plan; changes nothing.
    Plan,
    /// May change files inside the scope.
    Edit,
}

impl Mode {
    /// Its name on the wire (`read-only`, `plan`, `edit`).
    pub fn name(self) -> &'static str {
        match self {
            Mode::ReadOnly => "read-only",
            Mode::Plan => "plan",
            Mode::Edit => "edit",
        }
    }

    /// Reads a name given by [`Mode::name`].
    pub fn parse(text: &str) -> Option<Mode> {
        [Mode::ReadOnly, Mode::Plan, Mode::Edit].into_iter().find(|mode| mode.name() == text)
    }

    /// Whether the mode leaves the repositories as they are.
    pub fn is_read_only(self) -> bool {
        !matches!(self, Mode::Edit)
    }
}

/// A kind of tool an agent may use, the unit of the allowlist of a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolClass {
    /// Reads files.
    Read,
    /// Searches files by name or content.
    Search,
    /// Creates, changes or deletes files.
    Write,
    /// Runs commands.
    Shell,
    /// Reaches the network.
    Web,
    /// Calls a tool of a connector.
    Connector,
    /// A tool the adapter does not know. No policy allows it, so a run that
    /// uses one fails.
    Other,
}

impl ToolClass {
    /// Its name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            ToolClass::Read => "read",
            ToolClass::Search => "search",
            ToolClass::Write => "write",
            ToolClass::Shell => "shell",
            ToolClass::Web => "web",
            ToolClass::Connector => "connector",
            ToolClass::Other => "other",
        }
    }

    /// Reads a name given by [`ToolClass::name`]; `other` is not accepted.
    pub fn parse(text: &str) -> Option<ToolClass> {
        [ToolClass::Read, ToolClass::Search, ToolClass::Write, ToolClass::Shell, ToolClass::Web, ToolClass::Connector]
            .into_iter()
            .find(|class| class.name() == text)
    }
}

/// How well a provider keeps an agent inside the repositories of the scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeSupport {
    /// The agent's own permission system confines it to the folders given.
    Enforced,
    /// The agent is only told where it may work: it could read elsewhere. A
    /// policy must say it accepts that.
    Advisory,
}

/// What an installed agent can do, as far as its adapter implements it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// [`CONTRACT_VERSION`] the adapter was written against.
    pub contract: u32,
    /// Modes it can run.
    pub modes: BTreeSet<Mode>,
    /// Tool classes a run can be limited to.
    pub tools: BTreeSet<ToolClass>,
    /// Events are read from structured output, not scraped from text.
    pub structured_output: bool,
    /// A finished session can be continued ([`Task::resume`]).
    pub session_resume: bool,
    /// The agent reports the tokens it used.
    pub reports_tokens: bool,
    /// How the scope is kept.
    pub scope: ScopeSupport,
    /// Tools of connectors ([`connector`]) can be handed to the agent.
    pub connectors: bool,
}

/// What [`AgentProvider::detect`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    /// Installed and usable.
    Available {
        /// The version it reported.
        version: String,
        /// What it can do.
        capabilities: Capabilities,
    },
    /// Not installed, not runnable or not declared.
    Unavailable(String),
    /// Installed, but a version the adapter has not been checked against.
    Unsupported {
        /// The version it reported.
        version: String,
        /// Why it is not used.
        reason: String,
    },
}

/// One repository of the scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// Its stable Brokspace id (not a path).
    pub id: String,
    /// Its folder on this machine.
    pub path: PathBuf,
}

/// Where a task may work: repositories of one Meta Workspace, named one by
/// one. A task is never given "the machine".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    /// The Meta Workspace the task belongs to.
    pub workspace: String,
    /// The repositories, at least one.
    pub repositories: Vec<Repository>,
}

/// One bounded task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// Brokspace's id of the task, echoed in the result.
    pub id: String,
    /// What to do.
    pub prompt: String,
    /// A session of the same provider to continue.
    pub resume: Option<String>,
    /// Let the agent keep the session so it can be resumed.
    pub keep_session: bool,
    /// A model of the agent; empty or `None` keeps its own default.
    pub model: Option<String>,
}

/// Stops a run. The handle is the caller's, the receiver goes to the provider.
#[derive(Debug, Clone)]
pub struct Cancel {
    receiver: watch::Receiver<bool>,
    _keep: Option<Arc<watch::Sender<bool>>>,
}

/// The caller's end of a [`Cancel`].
#[derive(Debug)]
pub struct CancelHandle(watch::Sender<bool>);

impl CancelHandle {
    /// Asks the run to stop.
    pub fn cancel(&self) {
        let _ = self.0.send(true);
    }
}

impl Cancel {
    /// A new token and its handle.
    pub fn new() -> (CancelHandle, Cancel) {
        let (sender, receiver) = watch::channel(false);
        (CancelHandle(sender), Cancel { receiver, _keep: None })
    }

    /// A token that is never cancelled.
    pub fn never() -> Cancel {
        let (sender, receiver) = watch::channel(false);
        Cancel { receiver, _keep: Some(Arc::new(sender)) }
    }

    /// Whether the run was asked to stop.
    pub fn is_cancelled(&self) -> bool {
        *self.receiver.borrow()
    }

    /// Completes when cancelled; never when the handle is dropped unused.
    pub async fn cancelled(&mut self) {
        loop {
            if *self.receiver.borrow() {
                return;
            }
            if self.receiver.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
}

/// Receives the events of a run as they happen.
pub type Sink<'a> = &'a mut (dyn FnMut(Event) + Send);

/// An external coding agent Brokspace can hand a bounded task to.
pub trait AgentProvider: Send + Sync {
    /// Its stable id (`claude`, `codex`, or the name of a declared command).
    fn id(&self) -> &str;

    /// Finds out whether the agent is installed and what it can do. Never
    /// starts a task.
    fn detect(&self) -> BoxFuture<'_, Availability>;

    /// Runs the task under the envelope. A failure of any kind is a
    /// [`event::Status`], not a panic or an error that could be read as
    /// success.
    fn run<'a>(&'a self, authorized: &'a Authorized, events: Sink<'a>, cancel: Cancel) -> BoxFuture<'a, TaskResult>;
}

/// The providers the user declared and switched on. Empty unless they did.
#[derive(Default)]
pub struct ProviderRegistry {
    providers: BTreeMap<String, Arc<dyn AgentProvider>>,
}

impl ProviderRegistry {
    /// No providers.
    pub fn empty() -> ProviderRegistry {
        ProviderRegistry::default()
    }

    /// Adds a provider; a second one with the same id is refused.
    pub fn register(&mut self, provider: Arc<dyn AgentProvider>) -> Result<(), String> {
        let id = provider.id().to_owned();
        if self.providers.contains_key(&id) {
            return Err(format!("an agent provider called `{id}` is already registered"));
        }
        self.providers.insert(id, provider);
        Ok(())
    }

    /// The provider `id`.
    pub fn get(&self, id: &str) -> Option<Arc<dyn AgentProvider>> {
        self.providers.get(id).cloned()
    }

    /// Ids of the providers, sorted.
    pub fn ids(&self) -> Vec<String> {
        self.providers.keys().cloned().collect()
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_tool_classes_round_trip_their_names() {
        for mode in [Mode::ReadOnly, Mode::Plan, Mode::Edit] {
            assert_eq!(Mode::parse(mode.name()), Some(mode));
        }
        assert!(Mode::ReadOnly.is_read_only() && Mode::Plan.is_read_only() && !Mode::Edit.is_read_only());
        assert_eq!(Mode::parse("yolo"), None);
        for class in [ToolClass::Read, ToolClass::Search, ToolClass::Write, ToolClass::Shell, ToolClass::Web] {
            assert_eq!(ToolClass::parse(class.name()), Some(class));
        }
        assert_eq!(ToolClass::parse("other"), None);
    }

    #[tokio::test]
    async fn a_cancel_token_fires_once_and_never_by_itself() {
        let (handle, mut cancel) = Cancel::new();
        assert!(!cancel.is_cancelled());
        handle.cancel();
        cancel.cancelled().await;
        assert!(cancel.is_cancelled());
        let mut never = Cancel::never();
        let waited = tokio::time::timeout(std::time::Duration::from_millis(30), never.cancelled()).await;
        assert!(waited.is_err());
        let (handle, mut cancel) = Cancel::new();
        drop(handle);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(30), cancel.cancelled()).await.is_err());
    }

    #[test]
    fn an_empty_registry_has_no_providers() {
        let registry = ProviderRegistry::empty();
        assert!(registry.is_empty() && registry.ids().is_empty() && registry.get("claude").is_none());
    }
}
