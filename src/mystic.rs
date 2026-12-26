use crate::color::Rgb8;
use crate::find_hidraw_by_vid_pid;
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

pub const MSI_VID: u16 = 0x0db0;
pub const MSI_PID: u16 = 0x0076;

pub const REPORT_0X50_LEN: usize = 290;
pub const SLOT_COUNT: usize = 18;
pub const SLOT_BYTES: usize = 16;
pub const SLOT_ALL: usize = 17;
pub const PERSIST_BYTE_INDEX: usize = 289;

/// MSI Mystic Light (`0db0:0076`) report `0x50` hardware mode values:
/// `0x00` = Off, `0x01` = Flowing Wave (supports 4-color custom palette with `bit 5 = 0x20` and `byte[+13] = 3`),
/// `0x02` = Steady/Static, `0x04` = Smooth Breathing (supports 4-color custom palette).
pub const MODE_OFF: u8 = 0x00;
pub const MODE_WAVE: u8 = 0x01;
pub const MODE_STEADY: u8 = 0x02;
pub const MODE_BREATHING: u8 = 0x04;

const fn hidiocsfeature(len: usize) -> libc::c_ulong {
    let dir: libc::c_ulong = 3;
    let ty: libc::c_ulong = b'H' as libc::c_ulong;
    let nr: libc::c_ulong = 0x06;
    (dir << 30) | ((len as libc::c_ulong) << 16) | (ty << 8) | nr
}

const fn hidiocgfeature(len: usize) -> libc::c_ulong {
    let dir: libc::c_ulong = 3;
    let ty: libc::c_ulong = b'H' as libc::c_ulong;
    let nr: libc::c_ulong = 0x07;
    (dir << 30) | ((len as libc::c_ulong) << 16) | (ty << 8) | nr
}

pub fn locate_device() -> io::Result<PathBuf> {
    find_hidraw_by_vid_pid(MSI_VID, MSI_PID)
}

pub fn factory_backup_path() -> PathBuf {
    crate::state::state_dir().join("msi-0x50-factory.bin")
}

#[derive(Debug, Clone, Serialize)]
pub struct DecodedSlot {
    pub index: usize,
    pub label: &'static str,
    pub mode: u8,
    pub colors: [Rgb8; 4],
    pub palette_minus_one: u8,
    pub flags: u8,
    pub sync_bit: bool,
    pub brightness_step: u8,
    pub speed_step: u8,
    pub led_count: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct DecodedReport0x50 {
    pub report_id: u8,
    pub persist_byte: u8,
    pub slots: Vec<DecodedSlot>,
}

pub fn slot_label(idx: usize) -> &'static str {
    match idx {
        0 => "JARGB_V2_1",
        1 => "JARGB_V2_2",
        2 => "JARGB_V2_3",
        3 => "JAF_1",
        17 => "ALL_SYNC",
        _ => "BOARD_ZONE",
    }
}

pub fn decode_report_0x50(raw: &[u8; REPORT_0X50_LEN]) -> DecodedReport0x50 {
    let mut slots = Vec::with_capacity(SLOT_COUNT);
    for idx in 0..SLOT_COUNT {
        let base = 1 + idx * SLOT_BYTES;
        let s = &raw[base..base + SLOT_BYTES];
        let flags = s[14];
        slots.push(DecodedSlot {
            index: idx,
            label: slot_label(idx),
            mode: s[0],
            colors: [
                Rgb8::new(s[1], s[2], s[3]),
                Rgb8::new(s[4], s[5], s[6]),
                Rgb8::new(s[7], s[8], s[9]),
                Rgb8::new(s[10], s[11], s[12]),
            ],
            palette_minus_one: s[13],
            flags,
            sync_bit: (flags & 0x80) != 0,
            brightness_step: (flags >> 2) & 0x07,
            speed_step: flags & 0x03,
            led_count: s[15],
        });
    }
    DecodedReport0x50 {
        report_id: raw[0],
        persist_byte: raw[PERSIST_BYTE_INDEX],
        slots,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SlotProgram {
    pub slot_idx: usize,
    pub mode: u8,
    pub palette: [Rgb8; 4],
    pub color_count: u8,
    pub reverse_dir: bool,
    pub speed_step: u8,
}

/// Construct a volatile (`byte[289] == 0x00`) `0x50` report programming multi-color custom-palette
/// waves/breathing or static colors per header, clearing global sync on slot 17 so all 4 headers run
/// independently on the motherboard MCU at zero host CPU cost!
pub fn build_volatile_0x50_programs(
    base: &[u8; REPORT_0X50_LEN],
    programs: &[SlotProgram],
    unsync_all_slot: bool,
) -> [u8; REPORT_0X50_LEN] {
    let mut out = *base;
    out[0] = 0x50;

    if unsync_all_slot {
        let all_flags_idx = 1 + SLOT_ALL * SLOT_BYTES + 14;
        out[all_flags_idx] &= !0x80;
    }

    for prog in programs {
        if prog.slot_idx >= SLOT_COUNT {
            continue;
        }
        let base_off = 1 + prog.slot_idx * SLOT_BYTES;
        let all_black = prog.palette.iter().all(|&c| c == Rgb8::BLACK) || prog.mode == MODE_OFF;
        if all_black {
            out[base_off] = MODE_OFF;
            for b in &mut out[base_off + 1..base_off + 13] {
                *b = 0;
            }
        } else {
            out[base_off] = prog.mode;
            for (c_idx, rgb) in prog.palette.iter().enumerate() {
                out[base_off + 1 + c_idx * 3] = rgb.r;
                out[base_off + 2 + c_idx * 3] = rgb.g;
                out[base_off + 3 + c_idx * 3] = rgb.b;
            }
            let n_minus_1 = prog.color_count.clamp(1, 4) - 1;
            out[base_off + 13] = n_minus_1;

            // Packed flags: bit7=0 (independent), bit6=dir, bit5=1 (use custom palette!), bits4..2=5 (max hw brightness), bits1..0=speed (0=slow).
            let dir_bit = if prog.reverse_dir { 0x40 } else { 0x00 };
            let speed_bits = prog.speed_step.min(2) & 0x03;
            out[base_off + 14] = dir_bit | 0x20 | (5 << 2) | speed_bits;
        }
    }

    // HARD INVARIANT: never write to onboard MCU flash.
    out[PERSIST_BYTE_INDEX] = 0x00;
    out
}

/// Convenience wrapper for single-color steady writes.
pub fn build_volatile_0x50(
    base: &[u8; REPORT_0X50_LEN],
    steady_mode_byte: u8,
    slot_colors: &[(usize, Rgb8)],
    unsync_all_slot: bool,
) -> [u8; REPORT_0X50_LEN] {
    let progs: Vec<SlotProgram> = slot_colors
        .iter()
        .map(|&(slot_idx, rgb)| SlotProgram {
            slot_idx,
            mode: steady_mode_byte,
            palette: [rgb; 4],
            color_count: 1,
            reverse_dir: false,
            speed_step: 0,
        })
        .collect();
    build_volatile_0x50_programs(base, &progs, unsync_all_slot)
}

pub struct MysticHandle {
    file: File,
}

impl MysticHandle {
    pub fn open_default() -> io::Result<Self> {
        let path = locate_device()?;
        Self::open_path(&path)
    }

    pub fn open_path(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self { file })
    }

    pub fn read_0x50(&self) -> io::Result<[u8; REPORT_0X50_LEN]> {
        let mut buf = [0u8; REPORT_0X50_LEN];
        buf[0] = 0x50;
        // SAFETY: `fd` is a valid open hidraw descriptor and `buf` holds 290 writable bytes matching HIDIOCGFEATURE(290).
        let rc = unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                hidiocgfeature(REPORT_0X50_LEN) as _,
                buf.as_mut_ptr(),
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(buf)
    }

    /// Save the factory `0x50` report once before the very first write so factory state is never lost.
    pub fn ensure_factory_backup(&self) -> io::Result<(PathBuf, [u8; REPORT_0X50_LEN])> {
        let current = self.read_0x50()?;
        let path = factory_backup_path();
        if !path.exists() {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, current)?;
        }
        Ok((path, current))
    }

    pub fn write_volatile_0x50(&self, report: &[u8; REPORT_0X50_LEN]) -> io::Result<()> {
        let mut safe_copy = *report;
        safe_copy[0] = 0x50;
        // Enforce volatile flash-wear invariant directly at the syscall boundary.
        safe_copy[PERSIST_BYTE_INDEX] = 0x00;

        // SAFETY: `fd` is a valid open hidraw descriptor and `safe_copy` holds 290 bytes matching HIDIOCSFEATURE(290).
        let rc = unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                hidiocsfeature(REPORT_0X50_LEN) as _,
                safe_copy.as_mut_ptr(),
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn volatile_builder_never_sets_persist_byte_and_clears_all_sync(
            base_vec in prop::collection::vec(any::<u8>(), REPORT_0X50_LEN),
            mode in 1u8..=10u8,
            slot in 0usize..18usize,
            r in any::<u8>(),
            g in any::<u8>(),
            b in any::<u8>(),
        ) {
            let mut base = [0u8; REPORT_0X50_LEN];
            base.copy_from_slice(&base_vec);
            base[PERSIST_BYTE_INDEX] = 0xff; // Deliberately poisoned input!

            let out = build_volatile_0x50(&base, mode, &[(slot, Rgb8::new(r, g, b))], true);
            prop_assert_eq!(out[0], 0x50);
            prop_assert_eq!(out[PERSIST_BYTE_INDEX], 0x00);
            let all_flags = out[1 + SLOT_ALL * SLOT_BYTES + 14];
            prop_assert_eq!(all_flags & 0x80, 0);
        }
    }
}
