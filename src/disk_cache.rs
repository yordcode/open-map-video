use std::{fs, path::PathBuf, time::SystemTime};

pub(crate) fn prune(
    mut entries: Vec<(SystemTime, u64, PathBuf)>,
    byte_limit: u64,
    file_limit: usize,
    byte_headroom: u64,
    file_headroom: usize,
) {
    let mut bytes = entries.iter().map(|(_, size, _)| size).sum::<u64>();
    let mut files = entries.len();
    if bytes <= byte_limit && files <= file_limit {
        return;
    }
    let target_bytes = byte_limit.saturating_sub(byte_headroom);
    let target_files = file_limit.saturating_sub(file_headroom);
    entries.sort_unstable();
    for (modified, size, path) in entries {
        if bytes <= target_bytes && files <= target_files {
            break;
        }
        // Another process may have replaced or touched this file after the scan.
        if fs::symlink_metadata(&path).is_ok_and(|metadata| {
            metadata.is_file()
                && metadata.len() == size
                && metadata.modified().is_ok_and(|current| current == modified)
        }) && fs::remove_file(path).is_ok()
        {
            bytes -= size;
            files -= 1;
        }
    }
}
