//! What tells one file or folder from another made later under the same name.

use std::io;
use std::path::Path;

/// The file system's own number for what is at `path` now. One deleted and made again gets
/// another, which its times don't show: Windows gives a name that comes back within seconds its
/// old creation time.
pub fn file_id(path: &Path) -> io::Result<String> {
    platform::file_id(path)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod platform {
    use std::fs::OpenOptions;
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
    };

    pub(super) fn file_id(path: &Path) -> io::Result<String> {
        // Asking for no access at all is enough for its number, whoever has it open. A folder
        // opens only with backup semantics.
        let file = OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open for the whole call, as `file` outlives it, and `info` is a
        // valid, writable structure of the type the function fills in.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &raw mut info) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(format!(
            "{:08x}-{:08x}{:08x}",
            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
        ))
    }
}

#[cfg(unix)]
mod platform {
    use std::io;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    pub(super) fn file_id(path: &Path) -> io::Result<String> {
        let meta = std::fs::metadata(path)?;
        // An inode's number is used again soon; with when it was made, where that is known.
        let made = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        Ok(format!("{:x}-{:x}-{made:x}", meta.dev(), meta.ino()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_made_again_under_its_name_is_another_one() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("shop");
        std::fs::create_dir(&folder).unwrap();
        let first = file_id(&folder).unwrap();
        std::fs::write(folder.join("a"), "x").unwrap();
        assert_eq!(file_id(&folder).unwrap(), first, "used, it is the same one");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(file_id(&folder).is_err());
        std::fs::create_dir(&folder).unwrap();
        assert_ne!(file_id(&folder).unwrap(), first);
    }
}
