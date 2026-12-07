//! Cooperative guardrails for a shard's own code.
//!
//! **This is not a security boundary.** Permissions in `shard.json` are
//! consent, not protection, until the operating system enforces them
//! ([brokspace/brok#6](https://github.com/brokspace/brok/issues/6)). A
//! [`Guard`] only helps a well meaning shard stay inside what it declared:
//!
//! - nothing makes a shard use it: `std::fs`, a dependency or a child process
//!   can open any file the user can;
//! - the variables it reads can be set by anyone who starts the program;
//! - a path is checked when asked, so a link created or changed afterwards is
//!   not seen, and hard links are never detected;
//! - it covers files only, not the network, programs or the environment.
//!
//! ```no_run
//! use brok_sdk::prelude::*;
//! use brok_sdk::Guard;
//!
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let guard = Guard::from_env()?; // fails unless `brok run` started us
//! let (client, _inbox) = BrokClient::connect_from_env("my-shard", "0.1.0").await?;
//!
//! let source = std::fs::read_to_string(guard.read_path("src/main.rs")?)?;
//!
//! // Needs `guard:refused` in `publishes_to`.
//! client.emit(&guard.refusals()).await?;
//! # let _ = source;
//! # Ok(())
//! # }
//! ```

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::env;
use crate::error::GuardError;
use crate::manifest::FsPermissions;
use crate::payload::GuardRefusals;

/// Checks paths against the ones a shard declared, and counts what it refused.
///
/// A convention the shard follows, not a sandbox: see the [module docs](self).
#[derive(Debug)]
pub struct Guard {
    workspace: PathBuf,
    read: Vec<PathBuf>,
    write: Vec<PathBuf>,
    refused_reads: AtomicU64,
    refused_writes: AtomicU64,
}

impl Guard {
    /// The guard of a shard started by `brok run`, from the variables it sets.
    ///
    /// Fails with [`GuardError::NotLaunched`] when the endpoint, token or
    /// workspace is missing, so a shard started by hand can refuse to run.
    pub fn from_env() -> Result<Self, GuardError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    fn from_lookup(var: impl Fn(&str) -> Option<String>) -> Result<Self, GuardError> {
        let required =
            |name: &'static str| var(name).filter(|value| !value.is_empty()).ok_or(GuardError::NotLaunched(name));
        required(env::ENDPOINT)?;
        required(env::TOKEN)?;
        let workspace = PathBuf::from(required(env::WORKSPACE)?);
        if !workspace.is_absolute() {
            return Err(GuardError::NotLaunched(env::WORKSPACE));
        }
        // An unset list allows nothing.
        let list =
            |name| var(name).unwrap_or_default().split(';').filter(|p| !p.is_empty()).map(str::to_owned).collect();
        Ok(Self::new(workspace, &FsPermissions { read: list(env::FS_READ), write: list(env::FS_WRITE) }))
    }

    /// A guard for `workspace` (an absolute path) with the given declared
    /// paths, for tests and tools. Shards use [`Guard::from_env`].
    pub fn new(workspace: impl Into<PathBuf>, declared: &FsPermissions) -> Self {
        // A declared path that would leave the workspace allows nothing.
        let normalize = |paths: &[String]| paths.iter().filter_map(|p| relative(Path::new(p))).collect();
        Self {
            workspace: workspace.into(),
            read: normalize(&declared.read),
            write: normalize(&declared.write),
            refused_reads: AtomicU64::new(0),
            refused_writes: AtomicU64::new(0),
        }
    }

    /// The workspace root.
    pub fn workspace(&self) -> &Path {
        &self.workspace
    }

    /// The full path of `path` if it is inside a declared read path.
    ///
    /// `path` is relative to the workspace root, or absolute inside it. It is
    /// refused when it contains `..`, or when a symbolic link takes it outside
    /// the declared paths. The file does not have to exist. Declaring a write
    /// path does not make it readable.
    pub fn read_path(&self, path: impl AsRef<Path>) -> Result<PathBuf, GuardError> {
        self.check(path.as_ref(), &self.read, &self.refused_reads, "read")
    }

    /// The full path of `path` if it is inside a declared write path, with the
    /// same rules as [`Guard::read_path`].
    pub fn write_path(&self, path: impl AsRef<Path>) -> Result<PathBuf, GuardError> {
        self.check(path.as_ref(), &self.write, &self.refused_writes, "write")
    }

    /// How many paths were refused since the guard was created: counts only,
    /// never the paths. Publish it with
    /// [`BrokClient::emit`](crate::BrokClient::emit).
    pub fn refusals(&self) -> GuardRefusals {
        GuardRefusals {
            read: self.refused_reads.load(Ordering::Relaxed),
            write: self.refused_writes.load(Ordering::Relaxed),
        }
    }

    fn check(
        &self,
        path: &Path,
        declared: &[PathBuf],
        refused: &AtomicU64,
        access: &'static str,
    ) -> Result<PathBuf, GuardError> {
        self.allowed(path, declared).ok_or_else(|| {
            refused.fetch_add(1, Ordering::Relaxed);
            GuardError::Refused { access, path: path.to_owned() }
        })
    }

    fn allowed(&self, path: &Path, declared: &[PathBuf]) -> Option<PathBuf> {
        let inside = if path.is_absolute() {
            // The workspace may be reached through a link (`/var` on macOS).
            match path.strip_prefix(&self.workspace) {
                Ok(inside) => inside.to_owned(),
                Err(_) => path.strip_prefix(self.workspace.canonicalize().ok()?).ok()?.to_owned(),
            }
        } else {
            path.to_owned()
        };
        let inside = relative(&inside)?;
        if !declared.iter().any(|d| inside.starts_with(d)) {
            return None;
        }
        let full = self.workspace.join(&inside);
        // Where links really lead must be declared too. The declared paths are
        // taken as written, so a declared folder that is itself a link out of
        // them is refused.
        let root = self.workspace.canonicalize().ok()?;
        let real = resolve(&full)?;
        declared.iter().any(|d| real.starts_with(root.join(d))).then_some(full)
    }
}

/// `path` without `.` components; `None` when it could leave its base.
fn relative(path: &Path) -> Option<PathBuf> {
    path.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| match c {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect()
}

/// The real location of `path`: links of the part that exists are followed,
/// the rest is appended. `None` when that cannot be told, e.g. a broken link.
fn resolve(path: &Path) -> Option<PathBuf> {
    let mut existing = path;
    let mut missing = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return Some(missing.iter().rev().fold(real, |path, name| path.join(name)));
        }
        match existing.symlink_metadata() {
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            _ => return None,
        }
        missing.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared(read: &[&str], write: &[&str]) -> FsPermissions {
        let owned = |paths: &[&str]| paths.iter().map(|p| (*p).to_owned()).collect();
        FsPermissions { read: owned(read), write: owned(write) }
    }

    fn workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["src", "out", "secret"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        std::fs::write(dir.path().join("src/a.rs"), "a").unwrap();
        std::fs::write(dir.path().join("secret/key"), "k").unwrap();
        dir
    }

    #[test]
    fn refuses_to_start_outside_brok_run() {
        let set =
            [(env::ENDPOINT, "e"), (env::TOKEN, "t"), (env::WORKSPACE, if cfg!(windows) { r"C:\w" } else { "/w" })];
        let lookup = |skip: &'static str| {
            move |name: &str| set.iter().find(|(k, _)| *k == name && *k != skip).map(|(_, v)| (*v).to_owned())
        };
        for missing in [env::ENDPOINT, env::TOKEN, env::WORKSPACE] {
            assert!(
                matches!(Guard::from_lookup(lookup(missing)), Err(GuardError::NotLaunched(name)) if name == missing)
            );
        }
        // Without the lists nothing is allowed.
        let guard = Guard::from_lookup(lookup("")).unwrap();
        assert!(guard.read_path("a").is_err() && guard.write_path("a").is_err());

        let relative = |name: &str| Some(if name == env::WORKSPACE { "w" } else { "x" }.to_owned());
        assert!(matches!(Guard::from_lookup(relative), Err(GuardError::NotLaunched(env::WORKSPACE))));
    }

    #[test]
    fn reads_the_lists_brok_sets() {
        let dir = workspace();
        let root = dir.path().to_str().unwrap().to_owned();
        let guard = Guard::from_lookup(|name| {
            Some(match name {
                env::WORKSPACE => root.clone(),
                env::FS_READ => "src/;secret/key".to_owned(),
                env::FS_WRITE => String::new(),
                _ => "x".to_owned(),
            })
        })
        .unwrap();
        assert!(guard.read_path("src/a.rs").is_ok());
        assert!(guard.read_path("secret/key").is_ok());
        assert!(guard.write_path("src/a.rs").is_err());
    }

    #[test]
    fn keeps_access_inside_the_declared_paths() {
        let dir = workspace();
        let guard = Guard::new(dir.path(), &declared(&["src/"], &["./out"]));

        assert_eq!(guard.read_path("src/a.rs").unwrap(), dir.path().join("src").join("a.rs"));
        assert_eq!(guard.read_path("./src").unwrap(), dir.path().join("src"));
        assert!(guard.read_path(dir.path().join("src/a.rs")).is_ok());
        assert!(guard.read_path(dir.path().canonicalize().unwrap().join("src/a.rs")).is_ok());
        assert!(guard.write_path("out/new/report.txt").is_ok(), "the file need not exist");

        for path in ["secret/key", "srcs", "src/../secret/key", "../src/a.rs", ".", "", "out/report.txt"] {
            assert!(guard.read_path(path).is_err(), "{path} should not be readable");
        }
        assert!(guard.read_path(std::env::temp_dir()).is_err());
        assert!(guard.write_path("src/a.rs").is_err(), "reading does not allow writing");
    }

    #[test]
    fn a_dot_declares_the_whole_workspace_and_nothing_else() {
        let dir = workspace();
        let guard = Guard::new(dir.path(), &declared(&["."], &["../elsewhere"]));
        for path in [".", "secret/key", "new.txt"] {
            assert!(guard.read_path(path).is_ok(), "{path}");
        }
        assert!(guard.read_path("../x").is_err());
        assert!(guard.write_path("elsewhere").is_err(), "an escaping declaration allows nothing");
    }

    #[test]
    fn counts_refusals_without_the_paths() {
        let dir = workspace();
        let guard = Guard::new(dir.path(), &declared(&["src"], &[]));
        assert_eq!(guard.refusals(), GuardRefusals::default());
        let _ = guard.read_path("src/a.rs");
        let error = guard.read_path("secret/key").unwrap_err();
        assert!(error.to_string().contains("read"), "{error}");
        let _ = guard.write_path("src/a.rs");
        let _ = guard.write_path("secret/key");
        let json = serde_json::to_value(guard.refusals()).unwrap();
        assert_eq!(json, serde_json::json!({ "read": 1, "write": 2 }));
    }

    #[cfg(unix)]
    #[test]
    fn follows_links_before_deciding() {
        use std::os::unix::fs::symlink;

        let dir = workspace();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("f"), "f").unwrap();
        let at = |name: &str| dir.path().join(name);
        symlink(at("secret"), at("src/to-secret")).unwrap();
        symlink(outside.path(), at("src/to-outside")).unwrap();
        symlink(outside.path().join("not-there"), at("src/broken")).unwrap();
        symlink(at("src/a.rs"), at("src/alias")).unwrap();
        symlink(outside.path(), at("linked")).unwrap();

        let guard = Guard::new(dir.path(), &declared(&["src", "linked"], &["src"]));
        assert!(guard.read_path("src/alias").is_ok(), "a link that stays inside is fine");
        for path in ["src/to-secret/key", "src/to-outside/f", "src/to-outside/new", "src/broken", "linked/f"] {
            assert!(guard.read_path(path).is_err(), "{path} leaves the declared paths");
        }
        assert!(guard.write_path("src/broken").is_err(), "writing it would create a file outside");

        // A workspace reached through a link works, by either name.
        let alias = outside.path().join("workspace");
        symlink(dir.path(), &alias).unwrap();
        let guard = Guard::new(&alias, &declared(&["src"], &[]));
        assert!(guard.read_path("src/a.rs").is_ok());
        assert!(guard.read_path(alias.join("src/a.rs")).is_ok());
    }
}
