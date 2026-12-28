use omarig::aura::RogMonitorHandle;
use omarig::color::{Rgb8, SceneChord, ThemePalette};
use omarig::dial_plate::{attenuate_rgb_frame, render_face_rgb};
use omarig::evga::EvgaHandle;
use omarig::mystic::{
    MODE_OFF, MODE_STEADY, MODE_WAVE, MysticHandle, SlotProgram, build_volatile_0x50_programs,
};
use omarig::nautilus::{NautilusHandle, encode_480_rgb_to_jpeg_444};
use omarig::sense::SenseSnapshot;
use omarig::state::{FaceKind, MotionMode, RigState, is_night_hour, local_hour_now};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn socket_path() -> PathBuf {
    let dir = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(dir).join("omarig.sock")
}

fn install_signal_handler(running: &Arc<AtomicBool>) {
    let flag = Arc::as_ptr(running) as usize;
    static FLAG_PTR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    FLAG_PTR.store(flag, Ordering::SeqCst);

    extern "C" fn on_sig(_sig: libc::c_int) {
        let ptr = FLAG_PTR.load(Ordering::SeqCst) as *const AtomicBool;
        if !ptr.is_null() {
            // SAFETY: `running` lives for the entire `main()` stack frame outliving signal delivery.
            unsafe { (*ptr).store(false, Ordering::SeqCst) };
        }
    }

    // SAFETY: Standard async-signal-safe atomic store handler for SIGINT/SIGTERM.
    unsafe {
        libc::signal(libc::SIGINT, on_sig as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_sig as *const () as libc::sighandler_t);
    }
}

fn apply_chamber_scene(chord: &SceneChord, drift: bool) {
    let is_off = *chord == SceneChord::OFF;

    if let Ok(msi) = MysticHandle::open_default()
        && let Ok((_, base)) = msi.ensure_factory_backup()
    {
        let mode = if is_off {
            MODE_OFF
        } else if drift {
            MODE_WAVE
        } else {
            MODE_STEADY
        };
        let count = if drift { 4 } else { 1 };
        let programs = [
            SlotProgram {
                slot_idx: 0,
                mode,
                palette: chord.canopy,
                color_count: count,
                reverse_dir: false,
                speed_step: 0,
            },
            SlotProgram {
                slot_idx: 1,
                mode,
                palette: chord.wash,
                color_count: count,
                reverse_dir: true,
                speed_step: 0,
            },
            SlotProgram {
                slot_idx: 2,
                mode,
                palette: chord.floor,
                color_count: count,
                reverse_dir: false,
                speed_step: 0,
            },
            SlotProgram {
                slot_idx: 3,
                mode,
                palette: chord.canopy,
                color_count: count,
                reverse_dir: true,
                speed_step: 0,
            },
        ];
        let next = build_volatile_0x50_programs(&base, &programs, true);
        let _ = msi.write_volatile_0x50(&next);
    }

    if let Ok(evga) = EvgaHandle::open_default() {
        if is_off {
            let _ = evga.set_volatile_horizon(Rgb8::BLACK);
        } else if drift {
            let _ = evga.set_volatile_horizon_drift(chord.horizon_pair);
        } else {
            let _ = evga.set_volatile_horizon(chord.horizon_pair[0]);
        }
    }

    if let Ok(mut rog) = RogMonitorHandle::open_default() {
        let _ = rog.set_chord(&chord.monitor_aura);
    }
}

fn drm_displays_asleep() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return false;
    };
    let mut saw_connected = false;
    let mut any_awake = false;

    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with("card") || !name_str.contains('-') {
            continue;
        }
        let path = entry.path();
        let Ok(status) = fs::read_to_string(path.join("status")) else {
            continue;
        };
        if status.trim() == "connected" {
            saw_connected = true;
            let dpms = fs::read_to_string(path.join("dpms")).unwrap_or_default();
            if dpms.trim() != "Off" {
                any_awake = true;
            }
        }
    }
    saw_connected && !any_awake
}

fn current_scene_signature() -> String {
    let theme_raw = fs::read_to_string(ThemePalette::default_omarchy_path()).unwrap_or_default();
    let bg_path = ThemePalette::default_background_path();
    let bg_target = fs::read_link(&bg_path)
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let bg_mtime = fs::metadata(&bg_path)
        .and_then(|m| m.modified())
        .ok()
        .map(|t| format!("{t:?}"))
        .unwrap_or_default();
    format!("{theme_raw}||{bg_target}||{bg_mtime}")
}

fn main() {
    let running = Arc::new(AtomicBool::new(true));
    install_signal_handler(&running);

    let sock_path = socket_path();
    let _ = fs::remove_file(&sock_path);
    let listener = UnixListener::bind(&sock_path).expect("failed to bind omarigd socket");
    listener
        .set_nonblocking(true)
        .expect("failed to set nonblocking listener");

    let mut lcd = NautilusHandle::open_default().ok();
    let mut state = RigState::load();
    let mut displays_off = false;
    let mut session_locked = false;

    let mut cached_sig = String::new();
    let mut cached_pal = ThemePalette::load_current();
    let mut cached_gain_bits: Option<u32> = None;
    let mut cached_chord = cached_pal.scene_chord(state.gain());

    let mut custom_jpeg: Option<Vec<u8>> = None;
    let mut current_jpeg: Option<Vec<u8>> = None;
    let mut last_applied_state: Option<(SceneChord, bool)> = None;
    let mut last_display_key: Option<(FaceKind, bool, i32, i32, i32, i32, i32, i32, i32)> = None;
    let mut last_keepalive = Instant::now() - Duration::from_secs(5);
    let mut last_sense_poll = Instant::now() - Duration::from_secs(5);

    let black_jpg = black_480_jpeg();

    eprintln!("omarigd listening on {}", sock_path.display());

    while running.load(Ordering::SeqCst) {
        let mut force_refresh = false;

        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            if reader.read_line(&mut line).is_ok() {
                let cmd = line.trim();
                match cmd {
                    "stealth on" => {
                        state.stealth = true;
                        let _ = state.save();
                        force_refresh = true;
                        if let Ok(js) = serde_json::to_string(&state) {
                            let _ = writeln!(stream, "{js}");
                        }
                    }
                    "stealth off" => {
                        state.stealth = false;
                        let _ = state.save();
                        force_refresh = true;
                        if let Ok(js) = serde_json::to_string(&state) {
                            let _ = writeln!(stream, "{js}");
                        }
                    }
                    "stealth toggle" => {
                        state.stealth = !state.stealth;
                        let _ = state.save();
                        force_refresh = true;
                        if let Ok(js) = serde_json::to_string(&state) {
                            let _ = writeln!(stream, "{js}");
                        }
                    }
                    "motion drift" => {
                        state.motion = MotionMode::Drift;
                        let _ = state.save();
                        force_refresh = true;
                        if let Ok(js) = serde_json::to_string(&state) {
                            let _ = writeln!(stream, "{js}");
                        }
                    }
                    "motion still" => {
                        state.motion = MotionMode::Still;
                        let _ = state.save();
                        force_refresh = true;
                        if let Ok(js) = serde_json::to_string(&state) {
                            let _ = writeln!(stream, "{js}");
                        }
                    }
                    "motion toggle" => {
                        state.motion = match state.motion {
                            MotionMode::Drift => MotionMode::Still,
                            MotionMode::Still => MotionMode::Drift,
                        };
                        let _ = state.save();
                        force_refresh = true;
                        if let Ok(js) = serde_json::to_string(&state) {
                            let _ = writeln!(stream, "{js}");
                        }
                    }
                    "face next" => {
                        custom_jpeg = None;
                        state.face = state.face.next();
                        let _ = state.save();
                        force_refresh = true;
                        if let Ok(js) = serde_json::to_string(&state) {
                            let _ = writeln!(stream, "{js}");
                        }
                    }
                    _ if cmd.starts_with("face ") => {
                        let name = cmd.trim_start_matches("face ").trim();
                        if let Some(fk) = FaceKind::parse(name) {
                            custom_jpeg = None;
                            state.face = fk;
                            let _ = state.save();
                            force_refresh = true;
                            if let Ok(js) = serde_json::to_string(&state) {
                                let _ = writeln!(stream, "{js}");
                            }
                        } else {
                            let _ = writeln!(stream, "{{\"ok\":false,\"error\":\"invalid_face\"}}");
                        }
                    }
                    "dpms off" => {
                        displays_off = true;
                        force_refresh = true;
                        let _ = writeln!(stream, "{{\"ok\":true,\"dpms\":false}}");
                    }
                    "dpms on" => {
                        displays_off = false;
                        force_refresh = true;
                        let _ = writeln!(stream, "{{\"ok\":true,\"dpms\":true}}");
                    }
                    "lock on" => {
                        session_locked = true;
                        force_refresh = true;
                        let _ = writeln!(stream, "{{\"ok\":true,\"locked\":true}}");
                    }
                    "lock off" => {
                        session_locked = false;
                        force_refresh = true;
                        let _ = writeln!(stream, "{{\"ok\":true,\"locked\":false}}");
                    }
                    "reload-theme" => {
                        custom_jpeg = None;
                        cached_sig.clear();
                        force_refresh = true;
                        let _ = writeln!(stream, "{{\"ok\":true}}");
                    }
                    _ if cmd.starts_with("brightness ") => {
                        let pct_str = cmd
                            .trim_start_matches("brightness ")
                            .trim()
                            .trim_end_matches('%');
                        if let Ok(pct_f) = pct_str.parse::<f32>() {
                            state.brightness_pct = pct_f.round().clamp(5.0, 200.0) as u32;
                            let _ = state.save();
                            cached_gain_bits = None;
                            last_applied_state = None;
                            force_refresh = true;
                            if let Ok(js) = serde_json::to_string(&state) {
                                let _ = writeln!(stream, "{js}");
                            }
                        } else {
                            let _ =
                                writeln!(stream, "{{\"ok\":false,\"error\":\"invalid_brightness\"}}");
                        }
                    }
                    _ if cmd.starts_with("frame-jpg ") => {
                        let p = cmd.trim_start_matches("frame-jpg ").trim();
                        if let Ok(bytes) = fs::read(p) {
                            custom_jpeg = Some(bytes.clone());
                            current_jpeg = Some(bytes);
                            last_keepalive = Instant::now() - Duration::from_secs(5);
                            let _ = writeln!(stream, "{{\"ok\":true}}");
                        } else {
                            let _ = writeln!(stream, "{{\"ok\":false,\"error\":\"read_failed\"}}");
                        }
                    }
                    "status" => {
                        let sense = SenseSnapshot::sample_live();
                        if let Ok(js) = serde_json::to_string(&sense) {
                            let _ = writeln!(stream, "{js}");
                        }
                    }
                    _ => {
                        let _ = writeln!(stream, "{{\"ok\":false,\"error\":\"unknown_cmd\"}}");
                    }
                }
            }
        }

        if force_refresh || last_sense_poll.elapsed() >= Duration::from_secs(2) {
            last_sense_poll = Instant::now();

            let sig = current_scene_signature();
            let scene_changed = sig != cached_sig;
            if scene_changed {
                cached_sig = sig;
                cached_pal = ThemePalette::load_current();
            }

            let asleep = displays_off || drm_displays_asleep();
            let idle = asleep || session_locked;
            let night = is_night_hour(local_hour_now());
            let chamber_gain = state.effective_chamber_gain(idle, night);

            if scene_changed || cached_gain_bits != Some(chamber_gain.to_bits()) {
                cached_gain_bits = Some(chamber_gain.to_bits());
                cached_chord = cached_pal.scene_chord(chamber_gain);
            }

            let (desired_chord, desired_drift) = if state.stealth {
                (SceneChord::OFF, false)
            } else if idle {
                (
                    SceneChord {
                        monitor_aura: [Rgb8::BLACK; 4],
                        ..cached_chord
                    },
                    false,
                )
            } else {
                (cached_chord, state.is_drift())
            };

            if last_applied_state != Some((desired_chord, desired_drift)) || scene_changed {
                apply_chamber_scene(&desired_chord, desired_drift);
                last_applied_state = Some((desired_chord, desired_drift));
            }

            if state.stealth {
                current_jpeg = Some(black_jpg.clone());
                last_display_key = None;
                if force_refresh {
                    last_keepalive = Instant::now() - Duration::from_secs(5);
                }
            } else if custom_jpeg.is_none() {
                let sense = SenseSnapshot::sample_live();
                let lcd_scale = state.effective_lcd_srgb_scale(idle, night, sense.fault);
                let lcd_scale_key = (lcd_scale * 1000.0).round() as i32;
                let key = (
                    state.face,
                    idle,
                    lcd_scale_key,
                    sense.cpu_temp_c.unwrap_or(25.0).round() as i32,
                    sense.gpu.as_ref().map_or(-1, |g| g.temp_c.round() as i32),
                    sense
                        .gpu
                        .as_ref()
                        .map_or(-1, |g| (g.power_w / 3.0).round() as i32),
                    sense
                        .gpu
                        .as_ref()
                        .map_or(-1, |g| (g.vram_used_mib as f32 / 102.4).round() as i32),
                    sense.nvme_temp_c.unwrap_or(25.0).round() as i32,
                    sense.mem_temp_c.unwrap_or(25.0).round() as i32,
                );
                if force_refresh || scene_changed || last_display_key != Some(key) {
                    last_display_key = Some(key);
                    let base_ink = cached_pal.dial_ink(&cached_chord);
                    let ink = if idle { base_ink.for_idle() } else { base_ink };
                    let mut rgb = render_face_rgb(state.face, ink, &sense);
                    attenuate_rgb_frame(&mut rgb, lcd_scale);
                    if let Ok(jpg) = encode_480_rgb_to_jpeg_444(&rgb, 92) {
                        current_jpeg = Some(jpg);
                        if force_refresh || scene_changed {
                            last_keepalive = Instant::now() - Duration::from_secs(5);
                        }
                    }
                }
            }
        }

        if last_keepalive.elapsed() >= Duration::from_millis(900) {
            last_keepalive = Instant::now();
            if lcd.is_none() {
                lcd = NautilusHandle::open_default().ok();
            }
            if let (Some(dev), Some(jpg)) = (lcd.as_mut(), current_jpeg.as_ref())
                && dev.push_jpeg(jpg).is_err()
            {
                lcd = None;
            }
        }

        std::thread::sleep(Duration::from_millis(80));
    }

    if let Some(dev) = lcd.as_ref() {
        let _ = dev.release_to_hardware();
    }
    let _ = fs::remove_file(&sock_path);
    eprintln!("omarigd stopped cleanly and released hardware.");
}

fn black_480_jpeg() -> Vec<u8> {
    let black = vec![0u8; 480 * 480 * 3];
    encode_480_rgb_to_jpeg_444(&black, 85).unwrap_or_default()
}
