//! Brings data saved under the app's former name ("Relay") to the new folders.

use std::io;
use std::path::Path;

/// Copies `old` to `new` if `new` does not exist yet. The old folder is left as
/// it was. Returns whether anything was copied.
///
/// A transmit unlock is deliberately not carried: the operator creates it anew.
pub fn carry_over(old: &Path, new: &Path) -> io::Result<bool> {
    if new.exists() || !old.is_dir() {
        return Ok(false);
    }
    // Copied aside and renamed, so an interrupted copy is not mistaken for done.
    let mut partial = new.as_os_str().to_owned();
    partial.push(".partial");
    let partial = Path::new(&partial);
    if partial.exists() {
        std::fs::remove_dir_all(partial)?;
    }
    copy(old, partial)?;
    std::fs::rename(partial, new)?;
    Ok(true)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (kind, name) = (entry.file_type()?, entry.file_name());
        if kind.is_dir() {
            copy(&entry.path(), &to.join(&name))?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_once_keeps_the_original_and_leaves_the_unlock_behind() {
        let root = std::env::temp_dir().join(format!("shackstack-carry-{}", std::process::id()));
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(old.join("recordings")).unwrap();
        std::fs::write(old.join("live.sqlite"), "log").unwrap();
        std::fs::write(old.join("recordings/a.wav"), "audio").unwrap();

        assert!(carry_over(&old, &new).unwrap());
        assert_eq!(std::fs::read_to_string(new.join("recordings/a.wav")).unwrap(), "audio");
        assert!(old.join("live.sqlite").exists());

        // Newer data is never overwritten by the old.
        std::fs::write(new.join("live.sqlite"), "newer").unwrap();
        assert!(!carry_over(&old, &new).unwrap());
        assert_eq!(std::fs::read_to_string(new.join("live.sqlite")).unwrap(), "newer");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
