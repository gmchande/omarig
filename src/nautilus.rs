use crate::find_hidraw_by_vid_pid;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

pub const NAUTILUS_VID: u16 = 0x1b1c;
pub const NAUTILUS_PID: u16 = 0x0c57;

pub const REPORT_LEN: usize = 1024;
pub const CHUNK_PAYLOAD_CAP: usize = 1016;
pub const MAX_PACKETS: usize = 256;
pub const MAX_JPEG_BYTES: usize = MAX_PACKETS * CHUNK_PAYLOAD_CAP; // 260,096 B

/// Linux `_IOC(_IOC_WRITE | _IOC_READ, 'H', 0x06, len)` -> `HIDIOCSFEATURE(len)`.
const fn hidiocsfeature(len: usize) -> libc::c_ulong {
    let dir: libc::c_ulong = 3; // _IOC_READ | _IOC_WRITE
    let ty: libc::c_ulong = b'H' as libc::c_ulong;
    let nr: libc::c_ulong = 0x06;
    (dir << 30) | ((len as libc::c_ulong) << 16) | (ty << 8) | nr
}

pub fn locate_device() -> io::Result<PathBuf> {
    find_hidraw_by_vid_pid(NAUTILUS_VID, NAUTILUS_PID)
}

/// Encode a 480x480 RGB24 buffer into a 4:4:4 JPEG (no chroma subsampling so 1-2px accent lines stay razor-sharp).
pub fn encode_480_rgb_to_jpeg_444(rgb: &[u8], quality: u8) -> io::Result<Vec<u8>> {
    if rgb.len() != 480 * 480 * 3 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("expected 691200 RGB bytes, got {}", rgb.len()),
        ));
    }
    let mut out = Vec::with_capacity(32 * 1024);
    let mut enc = Encoder::new(&mut out, quality);
    enc.set_sampling_factor(SamplingFactor::R_4_4_4);
    enc.encode(rgb, 480, 480, ColorType::Rgb)
        .map_err(|e| io::Error::other(format!("jpeg encode error: {e}")))?;
    if out.len() > MAX_JPEG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("encoded JPEG {} B exceeds Nautilus 260096 B cap", out.len()),
        ));
    }
    Ok(out)
}

/// Slice a JPEG frame (<= 260,096 B) into 1024-byte HID Output Reports (`0x02, 0x05`).
pub fn chunk_jpeg_reports(jpeg: &[u8]) -> io::Result<Vec<[u8; REPORT_LEN]>> {
    if jpeg.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty JPEG payload"));
    }
    if jpeg.len() > MAX_JPEG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("JPEG payload {} B exceeds {} B limit", jpeg.len(), MAX_JPEG_BYTES),
        ));
    }

    let chunks: Vec<&[u8]> = jpeg.chunks(CHUNK_PAYLOAD_CAP).collect();
    let total = chunks.len();
    let mut reports = Vec::with_capacity(total);

    for (idx, slice) in chunks.into_iter().enumerate() {
        let mut buf = [0u8; REPORT_LEN];
        buf[0] = 0x02; // Report ID
        buf[1] = 0x05; // LCD data command
        buf[2] = 0x00;
        buf[3] = if idx + 1 == total { 0x01 } else { 0x00 };
        buf[4] = idx as u8;
        buf[5] = 0x00;
        let len_le = (slice.len() as u16).to_le_bytes();
        buf[6] = len_le[0];
        buf[7] = len_le[1];
        buf[8..8 + slice.len()].copy_from_slice(slice);
        reports.push(buf);
    }

    Ok(reports)
}

pub struct NautilusHandle {
    file: File,
}

impl NautilusHandle {
    pub fn open_default() -> io::Result<Self> {
        let path = locate_device()?;
        Self::open_path(&path)
    }

    pub fn open_path(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self { file })
    }

    pub fn push_jpeg(&mut self, jpeg: &[u8]) -> io::Result<usize> {
        let reports = chunk_jpeg_reports(jpeg)?;
        for rep in &reports {
            let written = self.file.write(rep)?;
            if written != REPORT_LEN {
                return Err(io::Error::other(format!(
                    "short hidraw write on Nautilus LCD: {written} != {REPORT_LEN}"
                )));
            }
        }
        Ok(reports.len())
    }

    /// Return the Nautilus LCD cap cleanly to its onboard hardware screen (`03 1e 01 01` -> `03 1d 00 01`).
    pub fn release_to_hardware(&self) -> io::Result<()> {
        let mut r1 = [0u8; 32];
        r1[0] = 0x03;
        r1[1] = 0x1e;
        r1[2] = 0x01;
        r1[3] = 0x01;

        let mut r2 = [0u8; 32];
        r2[0] = 0x03;
        r2[1] = 0x1d;
        r2[2] = 0x00;
        r2[3] = 0x01;

        send_feature_32(self.file.as_raw_fd(), &mut r1)?;
        send_feature_32(self.file.as_raw_fd(), &mut r2)?;
        Ok(())
    }
}

fn send_feature_32(fd: i32, buf: &mut [u8; 32]) -> io::Result<()> {
    // SAFETY: `fd` is a valid open hidraw descriptor and `buf` points to 32 writable bytes matching HIDIOCSFEATURE(32).
    let rc = unsafe { libc::ioctl(fd, hidiocsfeature(32) as _, buf.as_mut_ptr()) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn rejects_empty_and_oversized_jpegs() {
        assert!(chunk_jpeg_reports(&[]).is_err());
        assert!(chunk_jpeg_reports(&vec![0xff; MAX_JPEG_BYTES + 1]).is_err());
    }

    proptest! {
        #[test]
        fn chunk_reassembly_is_exact(payload in prop::collection::vec(any::<u8>(), 1..=25_000)) {
            let reports = chunk_jpeg_reports(&payload).unwrap();
            let mut rebuilt = Vec::with_capacity(payload.len());

            for (i, rep) in reports.iter().enumerate() {
                prop_assert_eq!(rep[0], 0x02);
                prop_assert_eq!(rep[1], 0x05);
                prop_assert_eq!(rep[2], 0x00);
                let expected_final = if i + 1 == reports.len() { 0x01 } else { 0x00 };
                prop_assert_eq!(rep[3], expected_final);
                prop_assert_eq!(rep[4], i as u8);
                prop_assert_eq!(rep[5], 0x00);

                let len = u16::from_le_bytes([rep[6], rep[7]]) as usize;
                prop_assert!((1..=CHUNK_PAYLOAD_CAP).contains(&len));
                rebuilt.extend_from_slice(&rep[8..8 + len]);
                // Trailing bytes must be strictly zero-padded.
                prop_assert!(rep[8 + len..].iter().all(|&b| b == 0));
            }
            prop_assert_eq!(rebuilt, payload);
        }
    }
}
