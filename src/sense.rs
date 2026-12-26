use serde::{Deserialize, Serialize};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulonglong, c_void};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuSense {
    pub name: String,
    pub temp_c: f32,
    pub limit_c: f32,
    pub power_w: f32,
    pub power_limit_w: f32,
    pub fan_pct: Option<u32>,
    pub vram_used_mib: u64,
    pub vram_total_mib: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SenseSnapshot {
    pub cpu_temp_c: Option<f32>,
    pub cpu_limit_c: f32,
    pub nvme_temp_c: Option<f32>,
    pub nvme_limit_c: f32,
    pub mem_temp_c: Option<f32>,
    pub mem_limit_c: f32,
    pub gpu: Option<GpuSense>,
    /// Normalized thermal headroom load in `0.0..=1.0` (`0.0` = cool 25C idle, `1.0` = at thermal limit).
    pub headroom_load: f32,
    /// Secondary normalized hand (CPU vs GPU split for dual-hand views).
    pub cpu_load_norm: f32,
    pub gpu_load_norm: f32,
    pub hottest_c: f32,
    pub fault: bool,
}

impl SenseSnapshot {
    pub fn sample_live() -> Self {
        let mut cpu_temp_c: Option<f32> = None;
        let mut nvme_temp_c: Option<f32> = None;
        let mut nvme_limit_c: f32 = 87.85;
        let mut mem_temp_c: Option<f32> = None;
        let mut mem_limit_c: f32 = 85.0;

        if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
            for entry in entries.flatten() {
                let dir = entry.path();
                let Ok(raw_name) = fs::read_to_string(dir.join("name")) else {
                    continue;
                };
                match raw_name.trim() {
                    "k10temp" | "zenpower" | "coretemp" => {
                        if let Some(t) = read_millideg(&dir.join("temp1_input")) {
                            cpu_temp_c = Some(cpu_temp_c.map_or(t, |prev| prev.max(t)));
                        }
                    }
                    "nvme" => {
                        if let Some(t) = read_millideg(&dir.join("temp1_input"))
                            && nvme_temp_c.is_none_or(|prev| t > prev)
                        {
                            nvme_temp_c = Some(t);
                            if let Some(crit) = read_millideg(&dir.join("temp1_crit"))
                                && crit > 40.0
                            {
                                nvme_limit_c = crit;
                            }
                        }
                    }
                    "spd5118" => {
                        if let Some(t) = read_millideg(&dir.join("temp1_input"))
                            && mem_temp_c.is_none_or(|prev| t > prev)
                        {
                            mem_temp_c = Some(t);
                            if let Some(crit) = read_millideg(&dir.join("temp1_crit"))
                                && crit > 40.0
                            {
                                mem_limit_c = crit;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // AMD Ryzen 7 9800X3D Tjmax is 95.0 C (`k10temp` exposes no temp1_max).
        let cpu_limit_c = 95.0;
        let gpu = sample_nvml_gpu();

        let norm = |temp: Option<f32>, limit: f32| -> f32 {
            let Some(t) = temp else { return 0.0 };
            let floor = 25.0;
            ((t - floor) / (limit - floor).max(1.0)).clamp(0.0, 1.0)
        };

        let cpu_load_norm = norm(cpu_temp_c, cpu_limit_c);
        let gpu_load_norm = gpu
            .as_ref()
            .map_or(0.0, |g| norm(Some(g.temp_c), g.limit_c));
        let nvme_norm = norm(nvme_temp_c, nvme_limit_c);
        let mem_norm = norm(mem_temp_c, mem_limit_c);

        let headroom_load = cpu_load_norm
            .max(gpu_load_norm)
            .max(nvme_norm)
            .max(mem_norm);

        let hottest_c = [
            cpu_temp_c.unwrap_or(0.0),
            gpu.as_ref().map_or(0.0, |g| g.temp_c),
            nvme_temp_c.unwrap_or(0.0),
            mem_temp_c.unwrap_or(0.0),
        ]
        .into_iter()
        .fold(0.0_f32, f32::max);

        let fault = headroom_load >= 0.98;

        Self {
            cpu_temp_c,
            cpu_limit_c,
            nvme_temp_c,
            nvme_limit_c,
            mem_temp_c,
            mem_limit_c,
            gpu,
            headroom_load,
            cpu_load_norm,
            gpu_load_norm,
            hottest_c,
            fault,
        }
    }
}

fn read_millideg(path: &Path) -> Option<f32> {
    let s = fs::read_to_string(path).ok()?;
    let v: i64 = s.trim().parse().ok()?;
    Some((v as f32) / 1000.0)
}

#[repr(C)]
struct NvmlMemory {
    total: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

/// Sample NVIDIA GPU telemetry in-process via `dlopen("libnvidia-ml.so.1")` (~1-3 ms, zero subprocess spawn,
/// zero compile-time dependency on NVIDIA libraries so AMD/Intel rigs run the same binary cleanly).
fn sample_nvml_gpu() -> Option<GpuSense> {
    type FnInit = unsafe extern "C" fn() -> c_int;
    type FnShutdown = unsafe extern "C" fn() -> c_int;
    type FnGetHandle = unsafe extern "C" fn(c_uint, *mut *mut c_void) -> c_int;
    type FnGetName = unsafe extern "C" fn(*mut c_void, *mut c_char, c_uint) -> c_int;
    type FnGetTemp = unsafe extern "C" fn(*mut c_void, c_uint, *mut c_uint) -> c_int;
    type FnGetThresh = unsafe extern "C" fn(*mut c_void, c_uint, *mut c_uint) -> c_int;
    type FnGetPower = unsafe extern "C" fn(*mut c_void, *mut c_uint) -> c_int;
    type FnGetFan = unsafe extern "C" fn(*mut c_void, *mut c_uint) -> c_int;
    type FnGetMem = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> c_int;

    let soname = CString::new("libnvidia-ml.so.1").ok()?;
    // SAFETY: Standard dynamic loading of system NVML library; all symbol pointers checked for null before call.
    unsafe {
        let lib = libc::dlopen(soname.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if lib.is_null() {
            return None;
        }

        let load_sym = |name: &[u8]| -> *mut c_void { libc::dlsym(lib, name.as_ptr() as *const c_char) };

        let p_init = load_sym(b"nvmlInit_v2\0");
        let p_shutdown = load_sym(b"nvmlShutdown\0");
        let p_handle = load_sym(b"nvmlDeviceGetHandleByIndex_v2\0");
        let p_name = load_sym(b"nvmlDeviceGetName\0");
        let p_temp = load_sym(b"nvmlDeviceGetTemperature\0");
        let p_thresh = load_sym(b"nvmlDeviceGetTemperatureThreshold\0");
        let p_power = load_sym(b"nvmlDeviceGetPowerUsage\0");
        let p_plimit = load_sym(b"nvmlDeviceGetPowerManagementLimit\0");
        let p_fan = load_sym(b"nvmlDeviceGetFanSpeed\0");
        let p_mem = load_sym(b"nvmlDeviceGetMemoryInfo\0");

        if p_init.is_null() || p_shutdown.is_null() || p_handle.is_null() || p_temp.is_null() {
            libc::dlclose(lib);
            return None;
        }

        let nvml_init: FnInit = std::mem::transmute(p_init);
        let nvml_shutdown: FnShutdown = std::mem::transmute(p_shutdown);
        let get_handle: FnGetHandle = std::mem::transmute(p_handle);
        let get_temp: FnGetTemp = std::mem::transmute(p_temp);

        if nvml_init() != 0 {
            libc::dlclose(lib);
            return None;
        }

        let mut dev: *mut c_void = std::ptr::null_mut();
        if get_handle(0, &mut dev) != 0 || dev.is_null() {
            let _ = nvml_shutdown();
            libc::dlclose(lib);
            return None;
        }

        let mut name_buf = [0 as c_char; 96];
        let name = if !p_name.is_null() {
            let get_name: FnGetName = std::mem::transmute(p_name);
            if get_name(dev, name_buf.as_mut_ptr(), name_buf.len() as c_uint) == 0 {
                CStr::from_ptr(name_buf.as_ptr())
                    .to_string_lossy()
                    .into_owned()
            } else {
                "NVIDIA GPU".to_string()
            }
        } else {
            "NVIDIA GPU".to_string()
        };

        let mut temp_u: c_uint = 0;
        let _ = get_temp(dev, 0, &mut temp_u); // NVML_TEMPERATURE_GPU = 0

        let mut limit_u: c_uint = 88;
        if !p_thresh.is_null() {
            let get_thresh: FnGetThresh = std::mem::transmute(p_thresh);
            let mut slowdown: c_uint = 0;
            // NVML_TEMPERATURE_THRESHOLD_SLOWDOWN = 1
            if get_thresh(dev, 1, &mut slowdown) == 0 && slowdown > 50 {
                limit_u = slowdown;
            }
        }

        let mut power_mw: c_uint = 0;
        if !p_power.is_null() {
            let get_power: FnGetPower = std::mem::transmute(p_power);
            let _ = get_power(dev, &mut power_mw);
        }

        let mut plimit_mw: c_uint = 0;
        if !p_plimit.is_null() {
            let get_plimit: FnGetPower = std::mem::transmute(p_plimit);
            let _ = get_plimit(dev, &mut plimit_mw);
        }

        let fan_pct = if !p_fan.is_null() {
            let get_fan: FnGetFan = std::mem::transmute(p_fan);
            let mut f: c_uint = 0;
            if get_fan(dev, &mut f) == 0 {
                Some(f)
            } else {
                None
            }
        } else {
            None
        };

        let mut mem = NvmlMemory {
            total: 0,
            free: 0,
            used: 0,
        };
        if !p_mem.is_null() {
            let get_mem: FnGetMem = std::mem::transmute(p_mem);
            let _ = get_mem(dev, &mut mem);
        }

        let _ = nvml_shutdown();
        libc::dlclose(lib);

        Some(GpuSense {
            name,
            temp_c: temp_u as f32,
            limit_c: limit_u as f32,
            power_w: (power_mw as f32) / 1000.0,
            power_limit_w: (plimit_mw as f32) / 1000.0,
            fan_pct,
            vram_used_mib: mem.used / (1024 * 1024),
            vram_total_mib: mem.total / (1024 * 1024),
        })
    }
}
