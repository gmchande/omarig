pub mod aura;
pub mod color;
pub mod dial_plate;
pub mod evga;
pub mod mystic;
pub mod nautilus;
pub mod sense;
pub mod state;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Locate a `/dev/hidrawN` character device by 4-hex-digit uppercase or lowercase VID and PID,
/// scanning `/sys/class/hidraw/*/device/uevent` so moving hidraw indices never break across boots.
pub fn find_hidraw_by_vid_pid(vid: u16, pid: u16) -> io::Result<PathBuf> {
    find_hidraw_in_sysfs(Path::new("/sys/class/hidraw"), Path::new("/dev"), vid, pid)
}

pub fn find_hidraw_in_sysfs(
    sys_hidraw: &Path,
    dev_root: &Path,
    vid: u16,
    pid: u16,
) -> io::Result<PathBuf> {
    let needle_suffix = format!(":{vid:08X}:{pid:08X}");
    let mut entries: Vec<_> = fs::read_dir(sys_hidraw)?
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let uevent_path = entry.path().join("device/uevent");
        let Ok(contents) = fs::read_to_string(&uevent_path) else {
            continue;
        };
        for line in contents.lines() {
            if let Some(hid_id) = line.strip_prefix("HID_ID=")
                && hid_id.to_ascii_uppercase().ends_with(&needle_suffix)
            {
                return Ok(dev_root.join(entry.file_name()));
            }
        }
    }

    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("hidraw device {vid:04x}:{pid:04x} not found"),
    ))
}
