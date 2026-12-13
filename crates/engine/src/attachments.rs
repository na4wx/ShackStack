//! Winlink attachments, kept as plain files in `<data>/attachments/<message>`.
//! Names from the network are reduced to safe ASCII; nothing is ever
//! overwritten or run.

use crate::Station;
use shackstack_domain::module::from_base64;
use shackstack_domain::protocol::{Message, MessageState, Reply, StationError};
use shackstack_domain::records::AttachmentInfo;
use shackstack_winlink::Attachment;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Winlink gateways refuse large messages; this is well inside the protocol's limit.
const MAX_DRAFT_BYTES: usize = 1024 * 1024;
const MAX_FILES: usize = 10;
/// Longer text is shown shortened and kept whole as a file.
const MAX_SHOWN: usize = 4_000;

fn fail(e: impl ToString) -> StationError {
    StationError::new("attachment", e.to_string())
}

/// A file name that stays inside its folder on every system.
fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || " .-_()".contains(c) { c } else { '_' })
        .collect();
    let clean = clean.trim_matches([' ', '.']);
    let (stem, ext) = clean.rsplit_once('.').map_or((clean, ""), |(s, e)| (s, e));
    let stem: String = stem.chars().take(80).collect();
    let ext: String = ext.chars().take(10).collect();
    // Windows reserves these whatever the extension.
    let device = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    let stem = match stem.as_str() {
        "" => "attachment".to_string(),
        s if device.iter().any(|d| d.eq_ignore_ascii_case(s)) => format!("_{s}"),
        _ => stem,
    };
    if ext.is_empty() {
        stem
    } else {
        format!("{stem}.{ext}")
    }
}

/// Writes under `dir` without replacing anything already there.
fn save(dir: &Path, name: &str, data: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let name = safe_name(name);
    let (stem, ext) = name.rsplit_once('.').map_or((name.as_str(), ""), |(s, e)| (s, e));
    for n in 1..1000 {
        let numbered = match (n, ext) {
            (1, _) => name.clone(),
            (_, "") => format!("{stem}-{n}"),
            _ => format!("{stem}-{n}.{ext}"),
        };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(numbered)) {
            Ok(mut file) => return file.write_all(data),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("too many files with that name"))
}

impl Station {
    /// Named from the message's own id and time, so a reused id cannot pick up
    /// the files of a deleted message.
    fn attachment_dir(&self, m: &Message) -> PathBuf {
        self.data_dir.join("attachments").join(format!("{}-{}", m.id, m.time_unix_s as u64))
    }

    fn files_of(&self, m: &Message) -> Vec<(String, PathBuf, u64)> {
        let entries = std::fs::read_dir(self.attachment_dir(m)).into_iter().flatten().flatten();
        let mut files: Vec<(String, PathBuf, u64)> = entries
            .filter_map(|e| {
                let meta = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
                Some((e.file_name().into_string().ok()?, e.path(), meta.len()))
            })
            .collect();
        files.sort();
        files
    }

    pub(crate) fn draft_attachments(&self, m: &Message) -> Result<Vec<Attachment>, StationError> {
        self.files_of(m)
            .into_iter()
            .map(|(name, path, _)| Ok(Attachment { name, data: std::fs::read(path).map_err(fail)? }))
            .collect()
    }

    /// Stores one fetched message and its files.
    pub(crate) fn keep_mail(
        &mut self,
        from: String,
        to: String,
        body: String,
        files: Vec<Attachment>,
    ) -> Result<(), StationError> {
        let long = body.chars().count() > MAX_SHOWN;
        let shown = if long {
            let start: String = body.chars().take(MAX_SHOWN).collect();
            format!("{start}\n(shortened; the whole text is saved with the attachments)")
        } else {
            body.clone()
        };
        let list = self.push(from.clone(), to, shown.clone(), "Winlink".into(), MessageState::Received)?;
        let stored = list
            .iter()
            .rev()
            .find(|m| m.from == from && m.body == shown)
            .ok_or_else(|| fail("The message store is full."))?;
        let dir = self.attachment_dir(stored);
        // A gateway may deliver the same message again.
        if !self.files_of(stored).is_empty() {
            return Ok(());
        }
        if long {
            save(&dir, "message.txt", body.as_bytes()).map_err(fail)?;
        }
        for file in files {
            save(&dir, &file.name, &file.data).map_err(fail)?;
        }
        Ok(())
    }

    fn winlink_draft(&self, id: u64) -> Result<Message, StationError> {
        self.messages()?
            .into_iter()
            .find(|m| m.id == id && m.state == MessageState::Draft && m.transport == "Winlink")
            .ok_or_else(|| fail("Files can be added to Winlink drafts."))
    }

    pub(crate) fn list_attachments(&self) -> Result<Reply, StationError> {
        let mut out = Vec::new();
        for m in self.messages()? {
            out.extend(self.files_of(&m).into_iter().map(|(name, path, bytes)| AttachmentInfo {
                message_id: m.id,
                name,
                bytes: u32::try_from(bytes).unwrap_or(u32::MAX),
                path: path.display().to_string(),
            }));
        }
        Ok(Reply::Attachments(out))
    }

    pub(crate) fn attach_file(&mut self, id: u64, name: &str, data: &str) -> Result<Reply, StationError> {
        let message = self.winlink_draft(id)?;
        let data = from_base64(data).ok_or_else(|| fail("That file did not arrive intact."))?;
        let files = self.files_of(&message);
        let held: u64 = files.iter().map(|f| f.2).sum();
        if files.len() >= MAX_FILES || held as usize + data.len() > MAX_DRAFT_BYTES {
            return Err(fail("A message takes up to 10 files and 1 MB in all."));
        }
        save(&self.attachment_dir(&message), name, &data).map_err(fail)?;
        self.list_attachments()
    }

    /// Removes a file from a draft. Received files are left alone.
    pub(crate) fn remove_attachment(&mut self, id: u64, name: &str) -> Result<Reply, StationError> {
        let message = self.winlink_draft(id)?;
        // Only a listed name is removed, so a request cannot reach other files.
        let found = self.files_of(&message).into_iter().find(|f| f.0 == name);
        let (_, path, _) = found.ok_or_else(|| fail("No such file."))?;
        std::fs::remove_file(path).map_err(fail)?;
        self.list_attachments()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_the_folder_and_nothing_is_replaced() {
        for (given, safe) in [
            ("../../etc/passwd", "passwd"),
            ("C:\\x\\..\\run.exe", "run.exe"),
            (".hidden", "hidden"),
            ("..", "attachment"),
            ("con.txt", "_con.txt"),
            ("ics 213 (2).pdf", "ics 213 (2).pdf"),
            ("caf\u{e9}\u{0}.txt", "caf__.txt"),
        ] {
            assert_eq!(safe_name(given), safe, "{given}");
        }
        assert!(safe_name(&"a".repeat(500)).len() <= 80);
        let dir = std::env::temp_dir().join(format!("shackstack-attach-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        save(&dir, "a.txt", b"one").unwrap();
        save(&dir, "../a.txt", b"two").unwrap();
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"one");
        assert_eq!(std::fs::read(dir.join("a-2.txt")).unwrap(), b"two");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fetched_mail_keeps_its_files_and_long_text() {
        let dir = std::env::temp_dir().join(format!("shackstack-mail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let registry = crate::Registry::new(shackstack_builtins::providers()).unwrap();
        let mut s = Station::new(registry, dir.clone(), dir.join("none")).unwrap();
        s.winlink_finished(crate::mail::MailResult {
            received: vec![(
                "N0AAA".into(),
                // A copy to someone else is still this station's mail.
                "N0BBB, N0CALL".into(),
                "x".repeat(30_000),
                vec![Attachment { name: "../form.xml".into(), data: b"<a/>".to_vec() }],
            )],
            sent: vec![],
            summary: "Winlink: 0 sent, 1 received.".into(),
        });
        let messages = s.messages().unwrap();
        assert!(messages[0].body.len() < 4_200);
        let Reply::Attachments(files) = s.list_attachments().unwrap() else { panic!() };
        let names: Vec<_> = files.iter().map(|f| (f.name.as_str(), f.bytes)).collect();
        assert_eq!(names, [("form.xml", 4), ("message.txt", 30_000)]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
