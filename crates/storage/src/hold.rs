use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(all(unix, not(target_os = "macos")))]
pub fn hold(path: &Path) -> io::Result<File> {
    let file = File::open(path)?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

#[cfg(windows)]
pub fn hold(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .share_without_delete()
        .open(path)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn create_held(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

#[cfg(windows)]
pub fn create_held(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_without_delete()
        .open(path)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn claim(path: &Path) -> io::Result<Option<File>> {
    let file = File::open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(windows)]
pub fn claim(path: &Path) -> io::Result<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;

    const GENERIC_READ: u32 = 0x8000_0000;
    const DELETE: u32 = 0x0001_0000;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    match std::fs::OpenOptions::new()
        .access_mode(GENERIC_READ | DELETE)
        .open(path)
    {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(target_os = "macos")]
pub fn hold(path: &Path) -> io::Result<File> {
    let marker = marker(path)?;
    marker.try_lock().map_err(io::Error::from)?;
    Ok(marker)
}

#[cfg(target_os = "macos")]
pub fn create_held(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    hold(path)
}

#[cfg(target_os = "macos")]
pub fn claim(path: &Path) -> io::Result<Option<File>> {
    let marker = marker(path)?;
    match marker.try_lock() {
        Ok(()) => Ok(Some(marker)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(target_os = "macos")]
fn marker(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    let resolved = path.canonicalize()?;
    let name = crate::sha256_text(&resolved.to_string_lossy());
    let directory = std::env::temp_dir().join("database-backup-utility-locks");
    std::fs::create_dir_all(&directory)?;
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(directory.join(format!("{name}.lock")))
}

pub fn release_before_moving(held: &mut Option<File>) {
    if cfg!(windows) {
        held.take();
    }
}

#[cfg(windows)]
trait ShareWithoutDelete {
    fn share_without_delete(&mut self) -> &mut Self;
}

#[cfg(windows)]
impl ShareWithoutDelete for std::fs::OpenOptions {
    fn share_without_delete(&mut self) -> &mut Self {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_WRITE: u32 = 2;

        self.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn a_held_file_can_be_written_but_not_claimed_until_released() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.partial");
        let mut held = Some(create_held(&path).unwrap());

        let mut other = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        other.write_all(b"dados").unwrap();
        drop(other);
        assert!(claim(&path).unwrap().is_none());

        held.take();
        assert!(claim(&path).unwrap().is_some());
        let again = hold(&path).unwrap();
        assert!(claim(&path).unwrap().is_none());
        drop(again);
        assert_eq!(std::fs::read(&path).unwrap(), b"dados");
    }
}
