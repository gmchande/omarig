use omarig::aura::RogMonitorHandle;
use omarig::color::{Rgb8, SceneChord, ThemePalette};
use omarig::dial_plate::{attenuate_rgb_frame, render_face_rgb};
use omarig::evga::EvgaHandle;
use omarig::mystic::{
    MODE_STEADY, MODE_WAVE, MysticHandle, SlotProgram, build_volatile_0x50,
    build_volatile_0x50_programs, decode_report_0x50,
};
use omarig::nautilus::{NautilusHandle, encode_480_rgb_to_jpeg_444};
use omarig::sense::SenseSnapshot;
use omarig::state::{FaceKind, MotionMode, RigState, is_night_hour, local_hour_now};
use serde::Serialize;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Serialize)]
struct StatusReport {
    state: RigState,
    theme: ThemePalette,
    scene_srgb_stops: [String; 4],
    scene_chord: SceneChord,
    sense: SenseSnapshot,
    devices: DevicePresence,
}

#[derive(Serialize)]
struct DevicePresence {
    nautilus_lcd: Option<String>,
    msi_mystic_light: Option<String>,
    evga_i2c_bus: Option<String>,
    rog_monitor_aura: Option<String>,
}

fn detect_devices() -> DevicePresence {
    DevicePresence {
        nautilus_lcd: omarig::nautilus::locate_device()
            .ok()
            .map(|p| p.display().to_string()),
        msi_mystic_light: omarig::mystic::locate_device()
            .ok()
            .map(|p| p.display().to_string()),
        evga_i2c_bus: omarig::evga::locate_nvidia_port1_i2c()
            .ok()
            .map(|p| p.display().to_string()),
        rog_monitor_aura: omarig::aura::locate_device()
            .ok()
            .map(|p| p.display().to_string()),
    }
}

fn daemon_socket_path() -> PathBuf {
    let dir = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(dir).join("omarig.sock")
}

fn notify_daemon(cmd: &str) -> Option<String> {
    let mut stream = UnixStream::connect(daemon_socket_path()).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    writeln!(stream, "{cmd}").ok()?;
    let mut reply = String::new();
    let mut reader = BufReader::new(&stream);
    reader.read_line(&mut reply).ok()?;
    Some(reply.trim().to_string())
}

pub fn apply_scene_direct(chord: &SceneChord, drift: bool) -> Result<Vec<String>, String> {
    let mut applied = Vec::new();
    let is_off = *chord == SceneChord::OFF;

    if let Ok(msi) = MysticHandle::open_default() {
        let (_, base) = msi.ensure_factory_backup().map_err(|e| e.to_string())?;
        let mode = if is_off {
            omarig::mystic::MODE_OFF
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
        msi.write_volatile_0x50(&next).map_err(|e| e.to_string())?;
        applied.push(format!("msi:0x50(mode=0x{mode:02x})"));
    }

    if let Ok(evga) = EvgaHandle::open_default() {
        if is_off {
            evga.set_volatile_horizon(Rgb8::BLACK)
                .map_err(|e| format!("EVGA 0x2D error: {e}"))?;
        } else if drift {
            evga.set_volatile_horizon_drift(chord.horizon_pair)
                .map_err(|e| format!("EVGA 0x2D error: {e}"))?;
        } else {
            evga.set_volatile_horizon(chord.horizon_pair[0])
                .map_err(|e| format!("EVGA 0x2D error: {e}"))?;
        }
        applied.push(format!(
            "evga:0x2d({} <-> {})",
            chord.horizon_pair[0].to_hex(),
            chord.horizon_pair[1].to_hex()
        ));
    }

    if let Ok(mut rog) = RogMonitorHandle::open_default()
        && rog.set_chord(&chord.monitor_aura).is_ok()
    {
        applied.push("rog:0xEC".to_string());
    }

    Ok(applied)
}

fn apply_persisted_state_direct(st: &RigState) -> Result<Vec<String>, String> {
    let _ = st.save();
    if st.stealth {
        apply_scene_direct(&SceneChord::OFF, false)
    } else {
        let night = is_night_hour(local_hour_now());
        let pal = ThemePalette::load_current();
        apply_scene_direct(
            &pal.scene_chord(st.effective_chamber_gain(false, night)),
            st.is_drift(),
        )
    }
}

fn push_current_face_direct(st: &RigState) {
    if st.stealth {
        return;
    }
    if let Ok(mut lcd) = NautilusHandle::open_default() {
        let night = is_night_hour(local_hour_now());
        let pal = ThemePalette::load_current();
        let chord = pal.scene_chord(st.effective_chamber_gain(false, night));
        let sense = SenseSnapshot::sample_live();
        let mut rgb = render_face_rgb(st.face, pal.dial_ink(&chord), &sense);
        attenuate_rgb_frame(&mut rgb, st.effective_lcd_srgb_scale(false, night, sense.fault));
        if let Ok(jpg) = encode_480_rgb_to_jpeg_444(&rgb, 92) {
            let _ = lcd.push_jpeg(&jpg);
        }
    }
}

fn usage() {
    eprintln!(
        "Usage:
  omarig status [--json]
  omarig face <block|mark|columns|next>
  omarig lights <theme|off|toggle>
  omarig motion <drift|still|toggle>
  omarig brightness <10..200>
  omarig dpms <on|off>
  omarig reload-theme
  omarig dial release
  omarig probe evga-read
  omarig probe msi-read [--json]
  omarig probe msi-slot <slot 0..17> <hex #rrggbb>
  omarig probe msi-restore
  omarig probe lcd [--face <block|mark|columns>] [--hold-sec <seconds>] [--release] [--save <path.jpg>]
  omarig probe lcd-burst [--frames <count>]"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        usage();
        return ExitCode::SUCCESS;
    }

    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("omarig: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args[0].as_str() {
        "status" => {
            let state = RigState::load();
            let palette = ThemePalette::load_current();
            let chord = palette.scene_chord(state.gain());
            let scene_srgb_stops = [
                chord.srgb_stops[0].to_hex(),
                chord.srgb_stops[1].to_hex(),
                chord.srgb_stops[2].to_hex(),
                chord.srgb_stops[3].to_hex(),
            ];
            let report = StatusReport {
                state,
                theme: palette,
                scene_srgb_stops,
                scene_chord: chord,
                sense: SenseSnapshot::sample_live(),
                devices: detect_devices(),
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "dial" if args.get(1).map(String::as_str) == Some("release") => {
            let handle = NautilusHandle::open_default().map_err(|e| e.to_string())?;
            handle.release_to_hardware().map_err(|e| e.to_string())?;
            println!("Nautilus LCD returned to hardware mode.");
            Ok(())
        }
        "face" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("block");
            if sub == "next" || sub == "cycle" || sub == "toggle" {
                if let Some(rep) = notify_daemon("face next") {
                    println!("{rep}");
                    return Ok(());
                }
                let mut st = RigState::load();
                st.face = st.face.next();
                let _ = st.save();
                push_current_face_direct(&st);
                println!("Set LCD face to {}", st.face.as_str());
                return Ok(());
            }
            let face = FaceKind::parse(sub)
                .ok_or_else(|| format!("unknown face '{sub}' (expected block|mark|columns|next)"))?;
            let cmd = format!("face {}", face.as_str());
            if let Some(rep) = notify_daemon(&cmd) {
                println!("{rep}");
            } else {
                let mut st = RigState::load();
                st.face = face;
                let _ = st.save();
                push_current_face_direct(&st);
                println!("Set LCD face to {}", face.as_str());
            }
            Ok(())
        }
        "motion" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("drift");
            if sub == "toggle" {
                if let Some(rep) = notify_daemon("motion toggle") {
                    println!("{rep}");
                    return Ok(());
                }
                let mut st = RigState::load();
                st.motion = match st.motion {
                    MotionMode::Drift => MotionMode::Still,
                    MotionMode::Still => MotionMode::Drift,
                };
                let applied = apply_persisted_state_direct(&st)?;
                println!("Applied motion={:?}: {}", st.motion, applied.join(", "));
                return Ok(());
            }

            let mode = match sub {
                "drift" | "wave" | "dynamic" => MotionMode::Drift,
                "still" | "static" => MotionMode::Still,
                other => return Err(format!("unknown motion '{other}' (expected drift|still|toggle)")),
            };
            let cmd = match mode {
                MotionMode::Drift => "motion drift",
                MotionMode::Still => "motion still",
            };
            if let Some(rep) = notify_daemon(cmd) {
                println!("{rep}");
            } else {
                let mut st = RigState::load();
                st.motion = mode;
                let applied = apply_persisted_state_direct(&st)?;
                println!("Applied {cmd}: {}", applied.join(", "));
            }
            Ok(())
        }
        "brightness" => {
            let pct_str = args.get(1).ok_or("missing brightness percentage (e.g. 100)")?;
            let pct: u32 = pct_str
                .trim_end_matches('%')
                .parse::<f32>()
                .map_err(|_| "invalid brightness percentage")?
                .round()
                .clamp(5.0, 200.0) as u32;
            if let Some(rep) = notify_daemon(&format!("brightness {pct}")) {
                println!("{rep}");
            } else {
                let mut st = RigState::load();
                st.brightness_pct = pct;
                let applied = apply_persisted_state_direct(&st)?;
                println!(
                    "Set chamber brightness to {pct}%: {}",
                    applied.join(", ")
                );
            }
            Ok(())
        }
        "reload-theme" => {
            if let Some(rep) = notify_daemon("reload-theme") {
                println!("{rep}");
            } else {
                let st = RigState::load();
                let applied = apply_persisted_state_direct(&st)?;
                println!("Applied scene chord directly: {}", applied.join(", "));
            }
            Ok(())
        }
        "dpms" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("on");
            match sub {
                "off" => {
                    if let Some(rep) = notify_daemon("dpms off") {
                        println!("{rep}");
                    } else {
                        let st = RigState::load();
                        if st.stealth {
                            let _ = apply_scene_direct(&SceneChord::OFF, false)?;
                        } else {
                            let night = is_night_hour(local_hour_now());
                            let pal = ThemePalette::load_current();
                            let idle_chord = SceneChord {
                                monitor_aura: [Rgb8::BLACK; 4],
                                ..pal.scene_chord(st.effective_chamber_gain(true, night))
                            };
                            let _ = apply_scene_direct(&idle_chord, false)?;
                        }
                    }
                    Ok(())
                }
                "on" => {
                    if let Some(rep) = notify_daemon("dpms on") {
                        println!("{rep}");
                    } else {
                        let st = RigState::load();
                        let _ = apply_persisted_state_direct(&st)?;
                    }
                    Ok(())
                }
                other => Err(format!("unknown dpms state '{other}' (expected on|off)")),
            }
        }
        "lights" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("theme");
            match sub {
                "toggle" => {
                    if let Some(rep) = notify_daemon("stealth toggle") {
                        println!("{rep}");
                        return Ok(());
                    }
                    let mut st = RigState::load();
                    st.stealth = !st.stealth;
                    let applied = apply_persisted_state_direct(&st)?;
                    println!("Toggled stealth={}: {}", st.stealth, applied.join(", "));
                    Ok(())
                }
                "off" | "stealth" => {
                    if let Some(rep) = notify_daemon("stealth on") {
                        println!("{rep}");
                        return Ok(());
                    }
                    let mut st = RigState::load();
                    st.stealth = true;
                    let applied = apply_persisted_state_direct(&st)?;
                    println!("Applied stealth blackout: {}", applied.join(", "));
                    Ok(())
                }
                "theme" | "on" => {
                    if let Some(rep) = notify_daemon("stealth off") {
                        println!("{rep}");
                        return Ok(());
                    }
                    let mut st = RigState::load();
                    st.stealth = false;
                    let applied = apply_persisted_state_direct(&st)?;
                    println!("Applied scene chord: {}", applied.join(", "));
                    Ok(())
                }
                other => Err(format!("unknown lights mode '{other}' (expected theme|off|toggle)")),
            }
        }
        "probe" => run_probe(&args[1..]),
        other => Err(format!("unknown command '{other}'")),
    }
}

fn run_probe(args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    match sub {
        "evga-read" => {
            let evga = EvgaHandle::open_default().map_err(|e| e.to_string())?;
            let info = evga.read_info().map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "msi-read" => {
            let msi = MysticHandle::open_default().map_err(|e| e.to_string())?;
            let (backup_path, raw) = msi.ensure_factory_backup().map_err(|e| e.to_string())?;
            let decoded = decode_report_0x50(&raw);
            if args.iter().any(|a| a == "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&decoded).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Factory 0x50 backup: {} (persist_byte=0x{:02x})",
                    backup_path.display(),
                    decoded.persist_byte
                );
                for s in &decoded.slots {
                    if s.index <= 4 || s.index == 17 || s.mode != 0 || s.led_count != 0 {
                        println!(
                            "  slot {:2} ({:<10}): mode=0x{:02x} c0={} c1={} c2={} c3={} n={} flags=0x{:02x} (sync={} bright={} spd={}) leds={}",
                            s.index,
                            s.label,
                            s.mode,
                            s.colors[0].to_hex(),
                            s.colors[1].to_hex(),
                            s.colors[2].to_hex(),
                            s.colors[3].to_hex(),
                            s.palette_minus_one + 1,
                            s.flags,
                            s.sync_bit,
                            s.brightness_step,
                            s.speed_step,
                            s.led_count
                        );
                    }
                }
            }
            Ok(())
        }
        "msi-slot" => {
            let slot: usize = args
                .get(1)
                .ok_or("missing <slot 0..17>")?
                .parse()
                .map_err(|_| "invalid slot index")?;
            let hex = args.get(2).ok_or("missing <#rrggbb>")?;
            let rgb = Rgb8::from_hex(hex).ok_or("invalid hex color")?;
            let msi = MysticHandle::open_default().map_err(|e| e.to_string())?;
            let (_, base) = msi.ensure_factory_backup().map_err(|e| e.to_string())?;
            let next = build_volatile_0x50(&base, MODE_STEADY, &[(slot, rgb)], slot != 17);
            msi.write_volatile_0x50(&next).map_err(|e| e.to_string())?;
            println!("Wrote volatile slot {} -> {}", slot, rgb.to_hex());
            Ok(())
        }
        "msi-restore" => {
            let msi = MysticHandle::open_default().map_err(|e| e.to_string())?;
            let path = omarig::mystic::factory_backup_path();
            let bytes = fs::read(&path)
                .map_err(|e| format!("cannot read factory backup {}: {e}", path.display()))?;
            if bytes.len() != 290 {
                return Err(format!("invalid backup length {}", bytes.len()));
            }
            let mut report = [0u8; 290];
            report.copy_from_slice(&bytes);
            report[289] = 0x00;
            msi.write_volatile_0x50(&report).map_err(|e| e.to_string())?;
            println!("Restored factory 0x50 report from {}.", path.display());
            Ok(())
        }
        "lcd" => {
            let mut hold_sec: u64 = 5;
            let mut face_override: Option<FaceKind> = None;
            let mut release_after = false;
            let mut save_path: Option<String> = None;

            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--hold-sec" => {
                        hold_sec = args
                            .get(i + 1)
                            .ok_or("missing --hold-sec value")?
                            .parse()
                            .map_err(|_| "invalid --hold-sec integer")?;
                        i += 2;
                    }
                    "--face" => {
                        let name = args.get(i + 1).ok_or("missing --face name")?;
                        face_override = Some(
                            FaceKind::parse(name)
                                .ok_or_else(|| format!("unknown face '{name}' (expected block|mark|columns)"))?,
                        );
                        i += 2;
                    }
                    "--numeral" => {
                        i += 1;
                    }
                    "--release" => {
                        release_after = true;
                        i += 1;
                    }
                    "--save" => {
                        save_path = Some(args.get(i + 1).ok_or("missing --save path")?.clone());
                        i += 2;
                    }
                    other => return Err(format!("unknown flag '{other}'")),
                }
            }

            let st = RigState::load();
            let face = face_override.unwrap_or(st.face);
            let pal = ThemePalette::load_current();
            let chord = pal.scene_chord(st.gain());
            let sense = SenseSnapshot::sample_live();

            let t_render = Instant::now();
            let rgb = render_face_rgb(face, pal.dial_ink(&chord), &sense);
            let jpeg = encode_480_rgb_to_jpeg_444(&rgb, 92).map_err(|e| e.to_string())?;
            let render_ms = t_render.elapsed().as_secs_f64() * 1000.0;

            if let Some(ref p) = save_path {
                fs::write(p, &jpeg).map_err(|e| e.to_string())?;
            }

            let mut lcd = NautilusHandle::open_default().map_err(|e| e.to_string())?;
            let t_usb = Instant::now();
            let reports = lcd.push_jpeg(&jpeg).map_err(|e| e.to_string())?;
            let usb_ms = t_usb.elapsed().as_secs_f64() * 1000.0;

            println!(
                "Pushed 480x480 4:4:4 '{}' face ({} B JPEG in {} reports): render+encode={:.2}ms, usb={:.2}ms",
                face.as_str(),
                jpeg.len(),
                reports,
                render_ms,
                usb_ms
            );

            if hold_sec > 0 {
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(hold_sec) {
                    thread::sleep(Duration::from_millis(900));
                    let _ = lcd.push_jpeg(&jpeg);
                }
            }

            if release_after {
                lcd.release_to_hardware().map_err(|e| e.to_string())?;
                println!("Released Nautilus LCD back to hardware mode.");
            }
            Ok(())
        }
        "lcd-burst" => {
            let mut frames: usize = 60;
            if args.get(1).map(String::as_str) == Some("--frames") {
                frames = args
                    .get(2)
                    .ok_or("missing --frames count")?
                    .parse()
                    .map_err(|_| "invalid --frames count")?;
            }
            let st = RigState::load();
            let pal = ThemePalette::load_current();
            let chord = pal.scene_chord(st.gain());
            let ink = pal.dial_ink(&chord);
            let mut sense = SenseSnapshot::sample_live();
            let mut preencoded = Vec::with_capacity(frames);
            for f in 0..frames {
                let phase = (f as f32) / (frames.max(2) as f32 - 1.0);
                let sweep = if phase < 0.5 {
                    phase * 2.0
                } else {
                    (1.0 - phase) * 2.0
                };
                sense.cpu_temp_c = Some(30.0 + sweep * 64.0);
                if let Some(ref mut g) = sense.gpu {
                    g.temp_c = 28.0 + sweep * 58.0;
                    g.power_w = 30.0 + sweep * 365.0;
                }
                let rgb = render_face_rgb(st.face, ink, &sense);
                preencoded.push(encode_480_rgb_to_jpeg_444(&rgb, 90).map_err(|e| e.to_string())?);
            }

            let mut lcd = NautilusHandle::open_default().map_err(|e| e.to_string())?;
            let t0 = Instant::now();
            for jpg in &preencoded {
                lcd.push_jpeg(jpg).map_err(|e| e.to_string())?;
            }
            let elapsed = t0.elapsed().as_secs_f64();
            let fps = (frames as f64) / elapsed.max(1e-6);
            println!(
                "Burst complete: {} frames pushed in {:.3}s ({:.1} FPS sustained over hidraw)",
                frames, elapsed, fps
            );
            Ok(())
        }
        other => Err(format!("unknown probe command '{other}'")),
    }
}
