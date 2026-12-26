use crate::color::Rgb8;
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

/// EVGA Ampere (v3) onboard ENE lighting MCU slave address on `NVIDIA i2c adapter 1`.
pub const EVGA_V3_ADDR: u16 = 0x2D;

const I2C_RDWR: libc::c_ulong = 0x0707;
const I2C_M_RD: u16 = 0x0001;

const REG_FIRMWARE: u8 = 0xB1;
const REG_ENABLE: u8 = 0xB2;
const REG_MODE: u8 = 0xC0;
const REG_STATIC_BASE: u8 = 0xC1; // + zone (0..=3)
const REG_BREATHING_BASE: u8 = 0xC5; // + zone (0..=3)

const MODE_OFF: u8 = 0x00;
const MODE_STATIC: u8 = 0x01;
const MODE_BREATHING: u8 = 0x02;
const SPEED_SLOWEST_20S: u16 = 0x4E20; // 20,000 ms smooth atmospheric cross-breathe

#[repr(C)]
struct I2cMsg {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

#[repr(C)]
struct I2cRdwrIoctlData {
    msgs: *mut I2cMsg,
    nmsgs: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvgaInfo {
    pub bus_path: String,
    pub firmware: String,
    pub zone_modes: [u8; 4],
    pub zone_leds: [u8; 4],
    pub zone_sync: u8,
}

/// Resolve `/dev/i2c-N` strictly for `"NVIDIA i2c adapter 1 at "`,
/// so we never scan or poke monitor DDC buses or motherboard SMBus adapters.
pub fn locate_nvidia_port1_i2c() -> io::Result<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir("/sys/bus/i2c/devices")?
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let name_path = entry.path().join("name");
        let Ok(name) = fs::read_to_string(&name_path) else {
            continue;
        };
        if name.trim().starts_with("NVIDIA i2c adapter 1 at ") {
            return Ok(PathBuf::from("/dev").join(entry.file_name()));
        }
    }

    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "NVIDIA i2c adapter 1 not found",
    ))
}

pub struct EvgaHandle {
    file: File,
    bus_path: PathBuf,
}

impl EvgaHandle {
    pub fn open_default() -> io::Result<Self> {
        let path = locate_nvidia_port1_i2c()?;
        Self::open_path(&path)
    }

    pub fn open_path(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self {
            file,
            bus_path: path.to_path_buf(),
        })
    }

    /// Read firmware version (`0xB1`, 6 bytes -> `1.{major:02}.{minor:02}`) to verify an EVGA v3 MCU is present at `0x2D`
    /// before ever writing a single byte on the bus.
    pub fn read_firmware(&self) -> io::Result<String> {
        let mut pkt = [0u8; 6];
        self.read_block(REG_FIRMWARE, &mut pkt)?;
        Ok(format!("1.{:02}.{:02}", pkt[4], pkt[5]))
    }

    pub fn read_info(&self) -> io::Result<EvgaInfo> {
        let firmware = self.read_firmware()?;
        let mut mode_pkt = [0u8; 10];
        self.read_block(REG_MODE, &mut mode_pkt)?;
        let mut zone_modes = [0u8; 4];
        let mut zone_leds = [0u8; 4];
        zone_modes.copy_from_slice(&mode_pkt[1..5]);
        zone_leds.copy_from_slice(&mode_pkt[5..9]);
        Ok(EvgaInfo {
            bus_path: self.bus_path.display().to_string(),
            firmware,
            zone_modes,
            zone_leds,
            zone_sync: mode_pkt[9],
        })
    }

    /// Set volatile static color across the EVGA FTW3 zones (0: front horizon bar, 1: end plate, 2: back logo, 3: ARGB header).
    /// Deliberately never writes `REG_SAVE (0x90)` so onboard flash is never worn.
    pub fn set_volatile_horizon(&self, horizon_rgb: Rgb8) -> io::Result<()> {
        // Confirm EVGA v3 MCU answers firmware read before sending any write.
        let _ = self.read_firmware()?;

        if horizon_rgb == Rgb8::BLACK {
            self.unlock()?;
            let mode_off = [
                0x09, MODE_OFF, MODE_OFF, MODE_OFF, MODE_OFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
            ];
            self.write_block(REG_MODE, &mode_off)?;
            return Ok(());
        }

        self.unlock()?;
        let mode_static = [
            0x09,
            MODE_STATIC,
            MODE_STATIC,
            MODE_STATIC,
            MODE_STATIC,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0x00,
        ];
        self.write_block(REG_MODE, &mode_static)?;

        // Front horizon bar & backplate logo take the horizon color; brightness stays 0xFF (linear duty already scaled in RGB).
        let color_pkt = [0x04, 0xFF, horizon_rgb.r, horizon_rgb.g, horizon_rgb.b];
        for zone in 0..4u8 {
            self.write_block(REG_STATIC_BASE + zone, &color_pkt)?;
        }
        Ok(())
    }

    /// Set a zero-CPU 20-second dual-color atmospheric cross-breathe on the EVGA 3080 Ti horizon bar
    /// (`EVGA_GPU_V3_MODE_BREATHING = 0x02`, two custom colors `c1 <-> c2` without dipping to black!).
    pub fn set_volatile_horizon_drift(&self, pair: [Rgb8; 2]) -> io::Result<()> {
        if pair[0] == Rgb8::BLACK && pair[1] == Rgb8::BLACK {
            return self.set_volatile_horizon(Rgb8::BLACK);
        }
        if pair[0] == pair[1] {
            return self.set_volatile_horizon(pair[0]);
        }

        let _ = self.read_firmware()?;
        self.unlock()?;
        let mode_breath = [
            0x09,
            MODE_BREATHING,
            MODE_BREATHING,
            MODE_BREATHING,
            MODE_BREATHING,
            0xFF,
            0xFF,
            0xFF,
            0xFF,
            0x00,
        ];
        self.write_block(REG_MODE, &mode_breath)?;

        let [lsb, msb] = SPEED_SLOWEST_20S.to_le_bytes();
        let breath_pkt = [
            0x09,
            0xFF,
            pair[0].r,
            pair[0].g,
            pair[0].b,
            pair[1].r,
            pair[1].g,
            pair[1].b,
            lsb,
            msb,
        ];
        for zone in 0..4u8 {
            self.write_block(REG_BREATHING_BASE + zone, &breath_pkt)?;
        }
        Ok(())
    }

    fn unlock(&self) -> io::Result<()> {
        let enable_pkt = [0x04, 0xC6, 0xEB, 0xEA, 0x15];
        self.write_block(REG_ENABLE, &enable_pkt)
    }

    fn read_block(&self, reg: u8, out: &mut [u8]) -> io::Result<()> {
        let mut reg_buf = [reg];
        let mut msgs = [
            I2cMsg {
                addr: EVGA_V3_ADDR,
                flags: 0,
                len: 1,
                buf: reg_buf.as_mut_ptr(),
            },
            I2cMsg {
                addr: EVGA_V3_ADDR,
                flags: I2C_M_RD,
                len: out.len() as u16,
                buf: out.as_mut_ptr(),
            },
        ];
        let mut ioctl_data = I2cRdwrIoctlData {
            msgs: msgs.as_mut_ptr(),
            nmsgs: 2,
        };
        // SAFETY: `fd` is a valid open i2c-dev descriptor; `msgs` and buffers remain alive for the blocking ioctl.
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), I2C_RDWR as _, &mut ioctl_data) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn write_block(&self, reg: u8, payload: &[u8]) -> io::Result<()> {
        let mut wire = Vec::with_capacity(1 + payload.len());
        wire.push(reg);
        wire.extend_from_slice(payload);

        let mut msg = I2cMsg {
            addr: EVGA_V3_ADDR,
            flags: 0,
            len: wire.len() as u16,
            buf: wire.as_mut_ptr(),
        };
        let mut ioctl_data = I2cRdwrIoctlData {
            msgs: &mut msg,
            nmsgs: 1,
        };
        // SAFETY: `fd` is a valid open i2c-dev descriptor; `msg` and `wire` remain alive for the blocking ioctl.
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), I2C_RDWR as _, &mut ioctl_data) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
