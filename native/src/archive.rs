//! Independent local copies. Thread rotation never owns the user's archive.
use crate::state::{store_audio, Config, Row};
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

pub const WARNING: &str =
    "Не вдалося записати в архів. Перевірте місце на диску та доступ до папки.";

fn folder(home: &Path) -> io::Result<PathBuf> {
    let mut dir = home.to_owned();
    for part in ["Golos", "Recordings"] {
        dir.push(part);
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || (part == "Recordings" && meta.permissions().mode() & 0o077 != 0) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(dir)
}
pub fn path() -> io::Result<PathBuf> {
    folder(Path::new(
        &std::env::var_os("HOME").ok_or(io::ErrorKind::NotFound)?,
    ))
}

fn write(dir: &Path, id: u64, ext: &str, data: &[u8]) -> io::Result<()> {
    let file = dir.join(format!("{id}.{ext}"));
    match store_audio(&file, data) {
        Err(e)
            if e.kind() == io::ErrorKind::AlreadyExists
                && file.symlink_metadata()?.is_file()
                && file.metadata()?.len() == data.len() as u64
                && fs::read(file)? == data =>
        {
            Ok(())
        }
        other => other,
    }
}
fn enabled(c: &Config, row: &Row) -> bool {
    c.archive
        && c.retain
        && c.history
        && !matches!(row.status.as_str(), "private" | "cancelled" | "test")
}
pub fn original(c: &Config, row: &Row, original: Option<&[u8]>) -> io::Result<()> {
    if let Some(bytes) = original.filter(|_| enabled(c, row)) {
        write(&path()?, row.id, "full.wav", bytes)?;
    }
    Ok(())
}
pub fn audio(c: &Config, row: &Row, wav: &[u8]) -> io::Result<()> {
    if enabled(c, row) {
        write(&path()?, row.id, "wav", wav)?;
    }
    Ok(())
}
pub fn transcript(c: &Config, row: &Row) -> io::Result<()> {
    if enabled(c, row) && !row.text.is_empty() {
        write(&path()?, row.id, "txt", row.text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_archive_does_not_track_pruned_files_or_overwrite_edits() {
        let home = tempfile::tempdir().unwrap();
        let dir = folder(home.path()).unwrap();
        let old = home.path().join("1.wav");
        store_audio(&old, b"sound").unwrap();
        write(&dir, 1, "wav", &fs::read(&old).unwrap()).unwrap();
        fs::remove_file(old).unwrap();
        write(&dir, 1, "wav", b"sound").unwrap();
        write(&dir, 1, "full.wav", b"sound + command").unwrap();
        assert_eq!(
            fs::read(dir.join("1.full.wav")).unwrap(),
            b"sound + command"
        );
        assert!(write(&dir, 1, "full.wav", b"replace").is_err());
        assert!(write(&dir, 1, "wav", b"other").is_err());
        assert_eq!(fs::read(dir.join("1.wav")).unwrap(), b"sound");
        assert_eq!(
            dir.join("1.wav").metadata().unwrap().permissions().mode() & 0o077,
            0
        );
        std::os::unix::fs::symlink(dir.join("1.wav"), dir.join("2.txt")).unwrap();
        assert!(write(&dir, 2, "txt", b"sound").is_err());
        let second = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(home.path(), second.path().join("Golos")).unwrap();
        assert!(folder(second.path()).is_err());
    }
    #[test]
    fn archive_requires_opt_in_and_excludes_private_audio() {
        let mut c = Config {
            retain: true,
            ..Default::default()
        };
        let mut r = Row {
            status: "error".into(),
            ..Default::default()
        };
        assert!(!enabled(&c, &r));
        c.archive = true;
        assert!(enabled(&c, &r));
        for status in ["private", "cancelled", "test"] {
            r.status = status.into();
            assert!(!enabled(&c, &r));
        }
        r.status = "recovered".into();
        assert!(enabled(&c, &r));
        c.retain = false;
        assert!(!enabled(&c, &r));
    }
}
