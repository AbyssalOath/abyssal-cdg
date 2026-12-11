//! Is a folder on a network share (SMB / NFS - a NAS, another computer)?
//!
//! The library and music watchers only hear about changes made through
//! this computer there: a file added from another computer, or on the NAS
//! itself, shows up at the next periodic rescan instead. The UI says so.

use std::path::Path;

/// File systems that are a network share.
const NETWORK_FS: [&str; 12] = [
    "cifs",
    "smb3",
    "smbfs",
    "smb",
    "nfs",
    "nfs4",
    "afpfs",
    "webdav",
    "9p",
    "fuse.sshfs",
    "fuse.rclone",
    "fuse.gvfsd-fuse",
];

/// True if `path` is on a network share. False if unsure.
pub fn is_network(path: &Path) -> bool {
    platform::fs_type(path).is_some_and(|t| NETWORK_FS.contains(&t.to_lowercase().as_str()))
}

/// The file system of the mount `path` is under, from mount lines
/// (mount point, type); later lines are mounted on top of earlier ones.
#[cfg_attr(windows, allow(dead_code))]
fn fs_of<'a>(path: &Path, mounts: impl Iterator<Item = (String, &'a str)>) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for (point, fs) in mounts {
        if path.starts_with(&point) {
            let len = point.len();
            if best.is_none_or(|(l, _)| len >= l) {
                best = Some((len, fs));
            }
        }
    }
    best.map(|(_, fs)| fs)
}

/// `/proc/self/mountinfo` writes a space in a mount point as `\040`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn unescape(s: &str) -> String {
    s.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

/// (mount point, fs type) for each line of `/proc/self/mountinfo`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_mountinfo(text: &str) -> Vec<(String, &str)> {
    text.lines()
        .filter_map(|l| {
            let (left, right) = l.split_once(" - ")?;
            let point = left.split(' ').nth(4)?;
            let fs = right.split(' ').next()?;
            Some((unescape(point), fs))
        })
        .collect()
}

/// (mount point, fs type) from macOS's `mount` output:
/// `//user@nas/Media on /Volumes/Media (smbfs, nodev, nosuid, mounted by me)`
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_bsd_mount(text: &str) -> Vec<(String, &str)> {
    text.lines()
        .filter_map(|l| {
            let (_, rest) = l.split_once(" on ")?;
            let (point, opts) = rest.rsplit_once(" (")?;
            let fs = opts.split([',', ')']).next()?.trim();
            Some((point.to_string(), fs))
        })
        .collect()
}

#[cfg(target_os = "linux")]
mod platform {
    use std::path::Path;

    pub fn fs_type(path: &Path) -> Option<String> {
        let text = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
        let mounts = super::parse_mountinfo(&text);
        super::fs_of(path, mounts.into_iter()).map(str::to_string)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::path::Path;

    pub fn fs_type(path: &Path) -> Option<String> {
        let out = std::process::Command::new("/sbin/mount").output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mounts = super::parse_bsd_mount(&text);
        super::fs_of(path, mounts.into_iter()).map(str::to_string)
    }
}

#[cfg(windows)]
mod platform {
    use std::path::{Component, Path, Prefix};
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;

    /// DRIVE_REMOTE from GetDriveTypeW.
    const DRIVE_REMOTE: u32 = 4;

    pub fn fs_type(path: &Path) -> Option<String> {
        let Some(Component::Prefix(p)) = path.components().next() else {
            return None;
        };
        match p.kind() {
            // \\nas\share\...
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => Some("smb".into()),
            // A mapped network drive (Z:\).
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                let root: Vec<u16> = format!("{}:\\", letter as char)
                    .as_str()
                    .encode_utf16()
                    .chain([0])
                    .collect();
                let t = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
                (t == DRIVE_REMOTE).then(|| "smb".into())
            }
            _ => None,
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    pub fn fs_type(_: &std::path::Path) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn reads_linux_mounts() {
        // An automounted NAS share: autofs first, the real cifs mount on top.
        let info = "22 1 0:21 / / rw - ext4 /dev/sda1 rw\n\
            34 72 0:38 / /mnt/nas rw,relatime shared:23 - autofs systemd-1 rw,fd=59\n\
            42 34 0:74 / /mnt/nas rw,relatime shared:784 - cifs //192.168.1.10/Media rw,vers=3.1.1\n\
            50 22 0:80 / /mnt/my\\040nas rw - nfs4 nas:/x rw\n";
        let m = parse_mountinfo(info);
        let fs = |p: &str| fs_of(&PathBuf::from(p), m.iter().map(|(a, b)| (a.clone(), *b)));
        assert_eq!(fs("/mnt/nas/Media/Karaoke"), Some("cifs"));
        assert_eq!(fs("/mnt/my nas/songs"), Some("nfs4"));
        assert_eq!(fs("/home/me/Music"), Some("ext4"));
        assert_eq!(
            fs("/mnt/nasX"),
            Some("ext4"),
            "a whole path part, not a prefix"
        );
    }

    #[test]
    fn reads_mac_mounts() {
        let out = "/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)\n\
            //donnie@UNAS._smb._tcp.local/Media on /Volumes/Media (smbfs, nodev, nosuid, mounted by donnie)\n";
        let m = parse_bsd_mount(out);
        let fs = |p: &str| fs_of(&PathBuf::from(p), m.iter().map(|(a, b)| (a.clone(), *b)));
        assert_eq!(fs("/Volumes/Media/Karaoke"), Some("smbfs"));
        assert_eq!(fs("/Users/me/Music"), Some("apfs"));
    }

    #[test]
    fn local_folders_are_local() {
        assert!(!is_network(&std::env::temp_dir()));
    }
}
