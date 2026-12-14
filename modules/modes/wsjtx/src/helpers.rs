//! The WSJT-X programs embedded in this crate, written out where they can run.

use shackstack_domain::module::ModuleError;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

macro_rules! embedded {
    ($name:literal) => {
        ($name, include_bytes!(concat!(env!("OUT_DIR"), "/", $name)) as &[u8])
    };
}

const PROGRAMS: [(&str, &[u8]); 4] = [
    embedded!("shackstack-jt9"),
    embedded!("shackstack-wsprd"),
    embedded!("shackstack-gen"),
    embedded!("shackstack-msk144"),
];

fn fail(what: impl std::fmt::Display) -> ModuleError {
    ModuleError(format!("WSJT-X helper: {what}"))
}

/// The operator's own cache directory, so no one else can plant a program there.
fn cache() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Caches"))
    } else if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|h| h.join(".cache")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("shackstack-wsjtx")
}

fn unique() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// The path of an embedded program, writing it out first if need be.
pub fn program(name: &str) -> Result<PathBuf, ModuleError> {
    let (_, bytes) = PROGRAMS.iter().find(|p| p.0 == name).ok_or_else(|| fail("unknown program"))?;
    let mut hash = std::hash::DefaultHasher::new();
    bytes.hash(&mut hash);
    let dir = cache().join(format!("{:016x}", hash.finish()));
    let path = dir.join(if cfg!(windows) { format!("{name}.exe") } else { name.to_string() });
    if std::fs::read(&path).is_ok_and(|have| have == *bytes) {
        return Ok(path);
    }
    std::fs::create_dir_all(&dir).map_err(fail)?;
    // Written aside and renamed, so no one ever runs half a file.
    let temporary = dir.join(format!("{name}.{}", unique()));
    std::fs::write(&temporary, bytes).map_err(fail)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).map_err(fail)?;
    }
    if let Err(e) = std::fs::rename(&temporary, &path) {
        // Windows will not replace a program that is running: another session
        // may have written this one and started it in the meantime.
        let _ = std::fs::remove_file(&temporary);
        if !std::fs::read(&path).is_ok_and(|have| have == *bytes) {
            return Err(fail(e));
        }
    }
    Ok(path)
}

/// A scratch directory removed when dropped.
pub struct Work(pub PathBuf);

impl Work {
    pub fn new() -> Result<Self, ModuleError> {
        let path = cache().join(format!("work-{}", unique()));
        std::fs::create_dir_all(&path).map_err(fail)?;
        Ok(Self(path))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs a program in `dir` and returns what it printed.
pub fn run(name: &str, args: &[&str], dir: &Path) -> Result<String, ModuleError> {
    let mut command = Command::new(program(name)?);
    command.args(args).current_dir(dir).stdin(Stdio::null());
    // A program just written out can be unavailable for a moment. On Linux
    // another thread starting a process briefly holds a copy of the open file;
    // Windows denies access while it is being replaced or scanned.
    let mut tries = 0;
    let out = loop {
        match command.output() {
            Err(e)
                if tries < 100
                    && (e.kind() == std::io::ErrorKind::ExecutableFileBusy
                        || cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied) =>
            {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            result => break result.map_err(fail)?,
        }
    };
    if !out.status.success() {
        return Err(fail(format!("{name} stopped with {}", out.status)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
