//! The `shard.json` manifest.
//!
//! A manifest declares what a shard *is* (name, version, entrypoint) and what
//! it is *allowed to do* (capabilities). The runtime enforces the event
//! capabilities on the bus and uses the rest to build the process sandbox.
//!
//! ```json
//! {
//!   "name": "brok-security-auditor",
//!   "version": "1.0.0",
//!   "entrypoint": "bin/security-auditor",
//!   "runtime": "native",
//!   "permissions": {
//!     "filesystem": { "read": ["src/"], "write": [] },
//!     "network": false
//!   },
//!   "subscribes_to": ["file:changed"],
//!   "publishes_to": ["security:alert"]
//! }
//! ```

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::env::RESERVED_PREFIX;
use crate::error::ManifestError;
use crate::topic::{SYSTEM_NAMESPACE, TopicPattern};

/// File name of the manifest at the root of a shard repository.
pub const MANIFEST_FILE: &str = "shard.json";

/// A parsed `shard.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShardManifest {
    /// Optional JSON schema reference for editor support.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Unique shard name: `^[a-z][a-z0-9-]{1,63}$`.
    pub name: String,
    /// Semantic version.
    pub version: semver::Version,
    /// One line description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Why the shard exists, in a few sentences. When present it is not empty.
    ///
    /// Readers built on `brok-sdk` 0.5 or older refuse a manifest that has it,
    /// as they refuse any field they do not know: leave it out to support them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// Authors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    /// SPDX license expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Source repository URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// Compatible `brok` versions, e.g. `">=0.1, <0.3"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brok: Option<semver::VersionReq>,
    /// Executable path relative to the shard directory. On Windows `.exe` is
    /// appended automatically when missing, unless a [`Runtime::Command`] runs
    /// the file. Omitted by skill-only shards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrypoint: Option<String>,
    /// Directories (relative to the shard) holding agent skills: each
    /// direct subfolder with a `SKILL.md` is one skill. A shard may ship only
    /// skills, only a process, or both.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    /// Directories (relative to the shard) holding Pocket Contexts: each
    /// direct subfolder with a `POCKET.md` is one Pocket Context. A shard may
    /// ship only contexts, or contexts next to skills or a process.
    ///
    /// Readers built on `brok-sdk` 0.7 or older refuse a manifest with
    /// `contexts`: leave it out to support them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contexts: Vec<String>,
    /// Directories (relative to the shard) holding packaged agents: each
    /// direct subfolder with an `AGENT.md` is one agent profile (a role an
    /// agent runtime can load). A shard may ship only agents, or agents next
    /// to skills, contexts or a process.
    ///
    /// Optional. Readers built on `brok-sdk` 0.8 or older refuse a manifest
    /// with `agents`: leave it out to support them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// Extra command line arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Execution runtime: a native executable, or the command that runs the
    /// entrypoint (`["python3"]`, `["node"]`, `["java", "-jar"]`).
    ///
    /// Readers built on `brok-sdk` 0.6 or older, and brok 0.25 or older, refuse
    /// a manifest with a command: leave it as `"native"` to support them.
    #[serde(default)]
    pub runtime: Runtime,
    /// Requested capabilities.
    #[serde(default)]
    pub permissions: Permissions,
    /// Topics the shard may subscribe to.
    #[serde(default)]
    pub subscribes_to: Vec<TopicPattern>,
    /// Topics the shard may publish to.
    #[serde(default)]
    pub publishes_to: Vec<TopicPattern>,
    /// How to build the shard from source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<BuildSpec>,
    /// Prebuilt binaries per platform (`linux-x86_64`, `macos-aarch64`,
    /// `windows-x86_64`, ...). See [`current_platform`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub releases: BTreeMap<String, ReleaseAsset>,
}

/// How a shard is executed: `"native"` or a command, in `shard.json`.
///
/// A script cannot be started on its own on Windows, which does not read a
/// `#!` line. A command names what runs it, on every system: the runtime
/// starts the first entry, a bare program name that it looks up on `PATH`, with
/// the other entries, the entrypoint and the manifest's `args` as its
/// arguments, and no shell. See [`check_runtime`] for what an entry may hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Runtime {
    /// A native executable (`"native"`, the default).
    #[default]
    Native,
    /// The command that runs the entrypoint: `["python3"]`, `["node"]`,
    /// `["java", "-jar"]`.
    Command(Vec<String>),
}

impl Runtime {
    /// The command that runs the entrypoint, empty for a native executable.
    pub fn command(&self) -> &[String] {
        match self {
            Self::Native => &[],
            Self::Command(command) => command,
        }
    }
}

impl Serialize for Runtime {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Native => serializer.serialize_str("native"),
            Self::Command(command) => command.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Runtime {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Name(String),
            Command(Vec<String>),
        }
        match Wire::deserialize(deserializer)? {
            Wire::Name(name) if name == "native" => Ok(Self::Native),
            Wire::Name(name) => Err(serde::de::Error::custom(format!(
                "unknown runtime `{name}`: use \"native\", or the command that runs the entrypoint as a list, \
                 such as [\"python3\"]"
            ))),
            Wire::Command(command) => Ok(Self::Command(command)),
        }
    }
}

/// Most entries a runtime command may have.
const MAX_RUNTIME_ENTRIES: usize = 8;
/// The most entries `contexts` may have.
const MAX_CONTEXT_DIRS: usize = 10;
/// The most entries `agents` may have.
const MAX_AGENT_DIRS: usize = 10;
/// Longest entry of a runtime command.
const MAX_RUNTIME_ENTRY: usize = 64;

/// Problems with the command of a [`Runtime::Command`].
///
/// The first entry is a bare program name, looked up on `PATH` and never a
/// path; the others are its arguments, one per entry. Each entry is 1 to 64
/// letters, digits or `.`, `_`, `+`, `-`, `=`, `,`: no path separator, space,
/// quote or shell metacharacter, since there is no shell and what the user
/// approves must be exactly what runs. At most 8 entries.
pub fn check_runtime(command: &[String]) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(program) = command.first() else {
        return vec!["runtime must not be empty: write \"native\", or the command that runs the entrypoint".to_owned()];
    };
    if command.len() > MAX_RUNTIME_ENTRIES {
        errors.push(format!("runtime has more than {MAX_RUNTIME_ENTRIES} entries"));
    }
    for (n, entry) in command.iter().enumerate() {
        // Quoted as it is, unless it holds anything a terminal could act on.
        let shown =
            if entry.chars().all(|c| c.is_ascii_graphic()) { format!("`{entry}`") } else { format!("{entry:?}") };
        if entry.is_empty() {
            errors.push(format!("runtime[{n}] is empty"));
        } else if entry.len() > MAX_RUNTIME_ENTRY {
            errors.push(format!("runtime[{n}] is longer than {MAX_RUNTIME_ENTRY} characters"));
        } else if entry.contains(['/', '\\']) {
            errors.push(format!("runtime[{n}]: {shown} has a path separator; it is looked up on PATH, not a path"));
        } else if !entry.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-' | '=' | ',')) {
            errors.push(format!(
                "runtime[{n}]: {shown} has a space or a character a shell would read; there is no shell, so write \
                 each argument as its own entry"
            ));
        }
    }
    if program.starts_with(['-', '.']) {
        errors
            .push(format!("runtime[0]: `{program}` must be the name of a program on PATH (`python3`, `node`, `java`)"));
    }
    errors
}

/// Capabilities requested by a shard. Everything defaults to *denied*.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    /// Workspace relative paths the shard may read and write.
    #[serde(default)]
    pub filesystem: FsPermissions,
    /// Whether the shard may open network connections.
    #[serde(default)]
    pub network: bool,
    /// Executables the shard may spawn (e.g. `git`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub process: Vec<String>,
    /// Environment variables forwarded to the shard. A trailing `*` acts as
    /// a prefix wildcard (`OPENAI_*`); a leading `*` as a suffix wildcard
    /// (`*_API_KEY`). Everything else is scrubbed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
}

/// File system capabilities, as workspace relative paths.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FsPermissions {
    /// Readable paths.
    #[serde(default)]
    pub read: Vec<String>,
    /// Writable paths.
    #[serde(default)]
    pub write: Vec<String>,
}

/// Build-from-source instructions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildSpec {
    /// Program and arguments, executed in the shard repository without a
    /// shell, e.g. `["cargo", "build", "--release", "--locked"]`.
    pub command: Vec<String>,
    /// Path of the produced executable, relative to the repository.
    pub artifact: String,
}

/// A prebuilt, checksum-pinned binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseAsset {
    /// HTTPS download URL.
    pub url: String,
    /// Lowercase hex SHA-256 of the file.
    pub sha256: String,
}

/// The platform key used in [`ShardManifest::releases`], e.g. `linux-x86_64`.
pub fn current_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

impl ShardManifest {
    /// Parses and validates a manifest from JSON text. A leading byte order
    /// mark (Notepad, Windows PowerShell 5.1) is ignored.
    pub fn from_json(json: &str) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_str(json.trim_start_matches('\u{feff}'))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Reads, parses and validates `dir/shard.json`.
    pub fn load_from_dir(dir: &Path) -> Result<Self, ManifestError> {
        let path = dir.join(MANIFEST_FILE);
        let json = std::fs::read_to_string(&path).map_err(|source| ManifestError::Io { path, source })?;
        Self::from_json(&json)
    }

    /// Serializes the manifest as pretty JSON.
    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).expect("manifest serialization is infallible")
    }

    /// Absolute path of the executable for a shard installed in `shard_dir`,
    /// or `None` for skill-only shards.
    pub fn entrypoint_path(&self, shard_dir: &Path) -> Option<PathBuf> {
        let path = shard_dir.join(self.entrypoint.as_deref()?);
        // A file that a runtime runs is the file the manifest names.
        let program = matches!(self.runtime, Runtime::Native);
        Some(if cfg!(windows) && program && path.extension().is_none() { path.with_extension("exe") } else { path })
    }

    /// Whether the shard runs a process (as opposed to only shipping skills
    /// or Pocket Contexts).
    pub fn has_process(&self) -> bool {
        self.entrypoint.is_some()
    }

    /// Checks every rule and reports all violations at once.
    pub fn validate(&self) -> Result<(), ManifestError> {
        let mut errors = Vec::new();

        if !is_valid_name(&self.name) {
            errors.push(format!(
                "name `{}` must match ^[a-z][a-z0-9-]{{1,63}}$ (lowercase, digits and dashes)",
                self.name
            ));
        }
        match &self.entrypoint {
            Some(entrypoint) => check_relative("entrypoint", entrypoint, &mut errors),
            None if self.skills.is_empty() && self.contexts.is_empty() && self.agents.is_empty() => {
                errors
                    .push("a shard needs an `entrypoint`, `skills`, `contexts`, `agents`, or a combination".to_owned());
            }
            None => {
                if self.build.is_some() || !self.releases.is_empty() {
                    errors.push("`build` and `releases` require an `entrypoint`".to_owned());
                }
                if !self.subscribes_to.is_empty() || !self.publishes_to.is_empty() {
                    errors.push(
                        "topic permissions require an `entrypoint` (skill-only and contexts-only shards run no process)"
                            .to_owned(),
                    );
                }
            }
        }
        if let Runtime::Command(command) = &self.runtime {
            errors.extend(check_runtime(command));
            if self.entrypoint.is_none() {
                errors.push("runtime needs an `entrypoint`: it is the command that runs it".to_owned());
            }
        }
        if self.purpose.as_deref().is_some_and(|text| text.trim().is_empty()) {
            errors.push("purpose must be text that is not empty; leave it out otherwise".to_owned());
        }
        for dir in &self.skills {
            check_relative("skills", dir, &mut errors);
        }
        if self.contexts.len() > MAX_CONTEXT_DIRS {
            errors.push(format!("contexts has more than {MAX_CONTEXT_DIRS} entries"));
        }
        for dir in &self.contexts {
            check_relative("contexts", dir, &mut errors);
        }
        if self.agents.len() > MAX_AGENT_DIRS {
            errors.push(format!("agents has more than {MAX_AGENT_DIRS} entries"));
        }
        for dir in &self.agents {
            check_relative("agents", dir, &mut errors);
        }

        for path in &self.permissions.filesystem.read {
            check_relative("permissions.filesystem.read", path, &mut errors);
        }
        for path in &self.permissions.filesystem.write {
            check_relative("permissions.filesystem.write", path, &mut errors);
        }
        for program in &self.permissions.process {
            if program.trim().is_empty() || program.contains(['/', '\\']) {
                errors.push(format!("permissions.process: `{program}` must be a bare program name"));
            }
        }
        for var in &self.permissions.env {
            let bare = var.trim_matches('*');
            if bare.is_empty() || !bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                errors.push(format!("permissions.env: `{var}` is not a valid variable name or pattern"));
            } else if var.to_ascii_uppercase().starts_with(RESERVED_PREFIX) {
                errors.push(format!("permissions.env: `{var}` uses the reserved {RESERVED_PREFIX} prefix"));
            }
        }

        for pattern in &self.publishes_to {
            if pattern.touches_namespace(SYSTEM_NAMESPACE) {
                errors.push(format!("publishes_to: `{pattern}` overlaps the reserved `{SYSTEM_NAMESPACE}:` namespace"));
            }
        }

        if let Some(build) = &self.build {
            if build.command.is_empty() {
                errors.push("build.command must not be empty".to_owned());
            }
            check_relative("build.artifact", &build.artifact, &mut errors);
        }
        for (platform, asset) in &self.releases {
            if !platform.contains('-') {
                errors.push(format!("releases: key `{platform}` must look like `<os>-<arch>`"));
            }
            if !asset.url.starts_with("https://") {
                errors.push(format!("releases.{platform}.url must use https://"));
            }
            if asset.sha256.len() != 64 || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                errors.push(format!("releases.{platform}.sha256 must be 64 hex characters"));
            }
        }

        if errors.is_empty() { Ok(()) } else { Err(ManifestError::Invalid(errors)) }
    }

    /// Human readable list of the requested capabilities, used to ask the
    /// user for consent at install time.
    pub fn capability_report(&self) -> Vec<String> {
        let p = &self.permissions;
        let list = |items: &[String]| if items.is_empty() { "none".to_owned() } else { items.join(", ") };
        let topics = |items: &[TopicPattern]| {
            if items.is_empty() {
                "none".to_owned()
            } else {
                items.iter().map(TopicPattern::as_str).collect::<Vec<_>>().join(", ")
            }
        };
        let mut report = vec![
            format!("read files:      {}", list(&p.filesystem.read)),
            format!("write files:     {}", list(&p.filesystem.write)),
            format!("network access:  {}", if p.network { "yes" } else { "no" }),
            format!("run programs:    {}", list(&p.process)),
            format!("env variables:   {}", list(&p.env)),
            format!("subscribes to:   {}", topics(&self.subscribes_to)),
            format!("publishes to:    {}", topics(&self.publishes_to)),
            format!("agent skills:    {}", list(&self.skills)),
        ];
        if !self.contexts.is_empty() {
            report.push(format!("pocket contexts: {}", list(&self.contexts)));
        }
        if !self.agents.is_empty() {
            report.push(format!("agent profiles:  {}", list(&self.agents)));
        }
        let no_process = match (self.skills.is_empty(), self.contexts.is_empty(), self.agents.is_empty()) {
            (_, _, false) => {
                let kinds: Vec<&str> = [(!self.skills.is_empty(), "skills"), (!self.contexts.is_empty(), "contexts")]
                    .into_iter()
                    .filter_map(|(has, kind)| has.then_some(kind))
                    .chain(["agents"])
                    .collect();
                format!("no ({} only)", kinds.join(" and "))
            }
            (true, false, true) => "no (contexts only)".to_owned(),
            (false, false, true) => "no (skills and contexts only)".to_owned(),
            _ => "no (skills only)".to_owned(),
        };
        report.push(format!("runs a process:  {}", if self.has_process() { "yes".to_owned() } else { no_process }));
        if let Runtime::Command(command) = &self.runtime {
            report.push(format!("runs with:       {} <entrypoint> (no shell)", command.join(" ")));
        }
        if self.subscribes_to.iter().any(|t| t.as_str() == "*") {
            report.push("warning: subscribes to every topic on the bus".to_owned());
        }
        if p.filesystem.write.iter().any(|w| w.trim_matches(['.', '/']).is_empty()) {
            report.push("warning: requests write access to the whole workspace".to_owned());
        }
        report
    }
}

/// Whether `name` is a valid shard name.
pub fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    (2..=64).contains(&name.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn check_relative(field: &str, value: &str, errors: &mut Vec<String>) {
    let path = Path::new(value);
    if value.is_empty() {
        errors.push(format!("{field} must not be empty"));
    } else if path.is_absolute() || value.starts_with(['/', '\\']) || path.has_root() {
        errors.push(format!("{field}: `{value}` must be a relative path"));
    } else if path.components().any(|c| matches!(c, Component::ParentDir | Component::Prefix(_))) {
        errors.push(format!("{field}: `{value}` must not escape its directory"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "name": "brok-security-auditor",
      "version": "1.0.0",
      "entrypoint": "bin/security-auditor",
      "runtime": "native",
      "permissions": {
        "filesystem": { "read": ["src/"], "write": [] },
        "network": false
      },
      "subscribes_to": ["file:changed"],
      "publishes_to": ["security:alert"]
    }"#;

    #[test]
    fn a_byte_order_mark_is_ignored() {
        let with_bom = format!("\u{feff}{SAMPLE}");
        assert_eq!(ShardManifest::from_json(&with_bom).unwrap(), ShardManifest::from_json(SAMPLE).unwrap());
    }

    #[test]
    fn parses_the_reference_manifest() {
        let m = ShardManifest::from_json(SAMPLE).unwrap();
        assert_eq!(m.name, "brok-security-auditor");
        assert_eq!(m.version, semver::Version::new(1, 0, 0));
        assert_eq!(m.permissions.filesystem.read, vec!["src/"]);
        assert!(!m.permissions.network);
        assert_eq!(m.publishes_to[0].as_str(), "security:alert");
    }

    #[test]
    fn reports_every_violation() {
        let json = r#"{
          "name": "Bad Name",
          "version": "1.0.0",
          "entrypoint": "../escape",
          "permissions": { "filesystem": { "read": ["/etc"] }, "env": ["BROK_TOKEN"] },
          "publishes_to": ["system:*"],
          "releases": { "linux-x86_64": { "url": "http://x", "sha256": "abc" } }
        }"#;
        let Err(ManifestError::Invalid(errors)) = ShardManifest::from_json(json) else {
            panic!("manifest should be invalid");
        };
        assert_eq!(errors.len(), 7, "{errors:#?}");
    }

    #[test]
    fn rejects_unknown_fields() {
        let json = SAMPLE.replace("\"runtime\"", "\"runtim\"");
        assert!(matches!(ShardManifest::from_json(&json), Err(ManifestError::Parse(_))));
    }

    #[test]
    fn purpose_is_optional_and_never_empty() {
        let with = |purpose: &str| SAMPLE.replace("\"runtime\"", &format!("\"purpose\": {purpose}, \"runtime\""));
        let m = ShardManifest::from_json(&with("\"Keep licenses in order\"")).unwrap();
        assert_eq!(m.purpose.as_deref(), Some("Keep licenses in order"));
        assert_eq!(ShardManifest::from_json(&m.to_json_pretty()).unwrap(), m);

        // Unset stays unwritten, so older readers still accept the manifest.
        for json in [SAMPLE.to_owned(), with("null")] {
            let m = ShardManifest::from_json(&json).unwrap();
            assert_eq!(m.purpose, None);
            assert!(!m.to_json_pretty().contains("purpose"));
        }

        assert!(matches!(ShardManifest::from_json(&with("\" \"")), Err(ManifestError::Invalid(_))));
        assert!(matches!(ShardManifest::from_json(&with("1")), Err(ManifestError::Parse(_))));
    }

    #[test]
    fn the_schema_knows_every_field_that_is_written() {
        let schema: serde_json::Value = serde_json::from_str(include_str!("../shard.schema.json")).unwrap();
        let mut m = ShardManifest::from_json(SAMPLE).unwrap();
        m.purpose = Some("Audit".to_owned());
        m.contexts = vec!["contexts".to_owned()];
        m.agents = vec!["agents".to_owned()];
        let written: serde_json::Value = serde_json::from_str(&m.to_json_pretty()).unwrap();
        for field in written.as_object().unwrap().keys() {
            assert!(schema["properties"].get(field).is_some(), "{field} is missing from shard.schema.json");
        }
    }

    #[test]
    fn rejects_publishing_everything() {
        let json = SAMPLE.replace("\"security:alert\"", "\"*\"");
        assert!(ShardManifest::from_json(&json).is_err());
    }

    #[test]
    fn capability_report_lists_permissions() {
        let m = ShardManifest::from_json(SAMPLE).unwrap();
        let report = m.capability_report().join("\n");
        assert!(report.contains("read files:      src/"));
        assert!(report.contains("network access:  no"));
        assert!(!report.contains("runs with"));
        let script = ShardManifest::from_json(&SAMPLE.replace("\"native\"", r#"["java", "-jar"]"#)).unwrap();
        assert!(script.capability_report().contains(&"runs with:       java -jar <entrypoint> (no shell)".to_owned()));
    }

    #[test]
    fn skill_only_shards() {
        let agents = r#"{ "name": "acme-agents", "version": "0.1.0", "agents": ["agents"] }"#;
        let a: ShardManifest = serde_json::from_str(agents).unwrap();
        a.validate().unwrap();
        assert_eq!(a.agents, ["agents"]);
        assert!(a.capability_report().iter().any(|l| l == "agent profiles:  agents"));
        assert!(a.capability_report().iter().any(|l| l == "runs a process:  no (agents only)"));
        let mut bad = a.clone();
        bad.agents = vec!["../x".to_owned()];
        assert!(bad.validate().is_err());
        bad.agents = (0..11).map(|i| format!("a{i}")).collect();
        assert!(bad.validate().is_err());
        assert!(!serde_json::to_string(&ShardManifest { agents: vec![], ..a }).unwrap().contains("\"agents\""));

        let json = r#"{ "name": "acme-skills", "version": "0.1.0", "skills": ["skills"] }"#;
        let m = ShardManifest::from_json(json).unwrap();
        assert!(!m.has_process());
        assert_eq!(m.entrypoint_path(Path::new("/x")), None);
        assert!(m.capability_report().iter().any(|l| l.contains("skills only")));

        let neither = r#"{ "name": "acme-skills", "version": "0.1.0" }"#;
        assert!(ShardManifest::from_json(neither).is_err());
        let topics_without_process =
            r#"{ "name": "acme-skills", "version": "0.1.0", "skills": ["s"], "subscribes_to": ["file:changed"] }"#;
        assert!(ShardManifest::from_json(topics_without_process).is_err());
    }

    #[test]
    fn contexts_only_shards() {
        let json = r#"{ "name": "acme-backend", "version": "1.0.0", "license": "MIT", "contexts": ["contexts"] }"#;
        let m = ShardManifest::from_json(json).unwrap();
        assert!(!m.has_process());
        assert_eq!(m.contexts, ["contexts"]);
        let report = m.capability_report();
        assert!(report.contains(&"pocket contexts: contexts".to_owned()));
        assert!(report.contains(&"runs a process:  no (contexts only)".to_owned()));
        let written: serde_json::Value = serde_json::from_str(&m.to_json_pretty()).unwrap();
        assert_eq!(written["contexts"], serde_json::json!(["contexts"]));

        let both = r#"{ "name": "acme", "version": "1.0.0", "skills": ["s"], "contexts": ["c"] }"#;
        let both = ShardManifest::from_json(both).unwrap();
        assert!(both.capability_report().contains(&"runs a process:  no (skills and contexts only)".to_owned()));
    }

    #[test]
    fn contexts_are_checked_with_every_error_at_once() {
        let json = r#"{ "name": "acme", "version": "1.0.0", "contexts": ["/abs", "../up"],
            "subscribes_to": ["file:changed"] }"#;
        let Err(ManifestError::Invalid(errors)) = ShardManifest::from_json(json) else { panic!() };
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("topic permissions require an `entrypoint`")));
        assert_eq!(errors.iter().filter(|e| e.contains("contexts")).count(), 3, "{errors:?}");

        let dirs = (0..11).map(|n| format!("\"c{n}\"")).collect::<Vec<_>>().join(", ");
        let many = format!(r#"{{ "name": "acme", "version": "1.0.0", "contexts": [{dirs}] }}"#);
        let Err(ManifestError::Invalid(errors)) = ShardManifest::from_json(&many) else { panic!() };
        assert_eq!(errors, ["contexts has more than 10 entries"]);
        let ten = many.replace(", \"c10\"", "");
        assert!(ShardManifest::from_json(&ten).is_ok());
    }

    #[test]
    fn names() {
        assert!(is_valid_name("brok-agent"));
        assert!(!is_valid_name("a"));
        assert!(!is_valid_name("-agent"));
        assert!(!is_valid_name("Agent"));
    }

    #[test]
    fn a_runtime_is_native_or_the_command_that_runs_the_entrypoint() {
        let with = |runtime: &str| SAMPLE.replace("\"native\"", runtime);
        let native = ShardManifest::from_json(SAMPLE).unwrap();
        assert_eq!(native.runtime, Runtime::Native);
        assert!(native.runtime.command().is_empty());

        let java = ShardManifest::from_json(&with(r#"["java", "-jar"]"#)).unwrap();
        assert_eq!(java.runtime, Runtime::Command(vec!["java".to_owned(), "-jar".to_owned()]));
        assert_eq!(java.runtime.command(), ["java", "-jar"]);
        // Written back as it was read, and `native` as the text.
        assert_eq!(ShardManifest::from_json(&java.to_json_pretty()).unwrap(), java);
        assert!(native.to_json_pretty().contains("\"runtime\": \"native\""));
        assert!(java.to_json_pretty().contains("\"-jar\""));

        // Not text or a list of text.
        for bad in ["\"python\"", "3", "null", "{}", "[1]", "[null]"] {
            assert!(matches!(ShardManifest::from_json(&with(bad)), Err(ManifestError::Parse(_))), "{bad}");
        }
        let Err(ManifestError::Parse(error)) = ShardManifest::from_json(&with("\"python\"")) else { panic!() };
        assert!(error.to_string().contains("unknown runtime `python`"), "{error}");
    }

    #[test]
    fn a_runtime_command_is_a_plain_program_and_plain_arguments() {
        let invalid = |runtime: &str| {
            let Err(ManifestError::Invalid(errors)) = ShardManifest::from_json(&SAMPLE.replace("\"native\"", runtime))
            else {
                panic!("{runtime} should be invalid");
            };
            errors.join("; ")
        };
        for ok in
            [r#"["python3"]"#, r#"["node", "--no-warnings"]"#, r#"["java", "-jar"]"#, r#"["python3.12", "-X", "utf8"]"#]
        {
            assert!(ShardManifest::from_json(&SAMPLE.replace("\"native\"", ok)).is_ok(), "{ok}");
        }
        assert!(invalid("[]").contains("must not be empty"));
        assert!(invalid(r#"["node", ""]"#).contains("runtime[1] is empty"));
        for path in [
            r#""/usr/bin/python3""#,
            r#""./python3""#,
            r#""bin/node""#,
            r#""C:\\Python\\python.exe""#,
            r#""..\\python""#,
        ] {
            assert!(invalid(&format!("[{path}]")).contains("path separator"), "{path}");
        }
        for text in
            ["sh -c x", "node;rm", "a&&b", "$HOME", "`id`", "\\\"node\\\"", "a|b", "n*", "a\\u001bb", "a:b", "nödé"]
        {
            let why = invalid(&format!("[\"{text}\"]"));
            assert!(why.contains("a shell would read"), "{text:?}: {why}");
            assert!(!why.chars().any(|c| c.is_control()), "control character repeated: {why:?}");
        }
        for program in ["-jar", ".", "..", ".hidden"] {
            assert!(invalid(&format!("[\"{program}\"]")).contains("name of a program"), "{program}");
        }
        assert!(invalid(&format!("[\"{}\"]", "x".repeat(65))).contains("longer than 64"));
        assert!(invalid(&format!("[{}]", ["\"node\""; 9].join(","))).contains("more than 8"));
        let skills = r#"{ "name": "acme-skills", "version": "0.1.0", "skills": ["s"], "runtime": ["node"] }"#;
        let Err(ManifestError::Invalid(errors)) = ShardManifest::from_json(skills) else { panic!() };
        assert!(errors.iter().any(|e| e.contains("needs an `entrypoint`")), "{errors:?}");
    }

    #[test]
    fn a_file_a_runtime_runs_gets_no_exe_on_windows() {
        let program = ShardManifest::from_json(SAMPLE).unwrap();
        let script = ShardManifest::from_json(&SAMPLE.replace("\"native\"", r#"["python3"]"#)).unwrap();
        let dir = Path::new("shards");
        let expected = if cfg!(windows) { "shards/bin/security-auditor.exe" } else { "shards/bin/security-auditor" };
        assert_eq!(program.entrypoint_path(dir), Some(PathBuf::from(expected)));
        assert_eq!(script.entrypoint_path(dir), Some(dir.join("bin/security-auditor")));
    }
}
