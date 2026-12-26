use crate::color::Rgb8;
use crate::find_hidraw_by_vid_pid;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ROG_AURA_VID: u16 = 0x0b05;
pub const ROG_AURA_PID: u16 = 0x1d38;

const REPORT_SIZE: usize = 65;

pub fn locate_device() -> io::Result<PathBuf> {
    find_hidraw_by_vid_pid(ROG_AURA_VID, ROG_AURA_PID)
}

pub struct RogMonitorHandle {
    file: File,
}

impl RogMonitorHandle {
    pub fn open_default() -> io::Result<Self> {
        let path = locate_device()?;
        Self::open_path(&path)
    }

    pub fn open_path(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self { file })
    }

    /// Query LED count (`0xEC, 0xB0`, LED count at response byte 32), falling back to 8 LEDs if non-blocking/silent.
    pub fn query_led_count(&mut self) -> usize {
        let mut req = [0u8; REPORT_SIZE];
        req[0] = 0xEC;
        req[1] = 0xB0;
        if self.file.write(&req).is_err() {
            return 8;
        }
        std::thread::sleep(Duration::from_millis(8));
        // Non-blocking read attempt via poll so we never hang if monitor doesn't reply on 1d38.
        let mut pfd = libc::pollfd {
            fd: std::os::unix::io::AsRawFd::as_raw_fd(&self.file),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` references a valid open fd with 15ms timeout.
        let ready = unsafe { libc::poll(&mut pfd, 1, 15) };
        if ready > 0 {
            let mut resp = [0u8; REPORT_SIZE];
            if let Ok(n) = self.file.read(&mut resp)
                && n > 32
                && (1..=20).contains(&resp[32])
            {
                return resp[32] as usize;
            }
        }
        8
    }

    /// Apply a 4-stop Scene Chord gradient across the monitor's desk projection and rear Aura LEDs (`0xEC` HID protocol).
    pub fn set_chord(&mut self, chord: &[Rgb8; 4]) -> io::Result<()> {
        let led_count = self.query_led_count().min(20);

        let mut init = [0u8; REPORT_SIZE];
        init[0] = 0xEC;
        init[1] = 0x35;
        init[5] = 0xFF;
        init[8] = 0x01;
        let _ = self.file.write(&init)?;

        let mut direct = [0u8; REPORT_SIZE];
        direct[0] = 0xEC;
        direct[1] = 0x40;
        direct[2] = 0x84;
        direct[4] = led_count as u8;

        for i in 0..led_count {
            let c = chord[i % 4];
            let base = 5 + i * 3;
            if base + 2 < REPORT_SIZE {
                direct[base] = c.r;
                direct[base + 1] = c.g;
                direct[base + 2] = c.b;
            }
        }
        let _ = self.file.write(&direct)?;
        Ok(())
    }
}
