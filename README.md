# Omarig

Omarig carries your Omarchy 4 theme and wallpaper into your desktop case
lighting and circular AIO cooler screen, and turns them off when your
display sleeps.

- **In the bar:** Click the gauge icon to see processor, graphics, memory,
  and drive headroom alongside lighting controls. Right-click the icon to
  turn every case light and the cooler screen off for stealth, or scroll
  over it to step brightness up and down.
- **Theme and wallpaper colors:** Switching your Omarchy theme or
  background samples the upper, middle, and lower colors of the wallpaper
  together with `colors.toml`, converts them to linear LED brightness, and
  spreads a four-color chord across the top, middle, and floor fans, the
  graphics card lightbar, and the monitor stand.
- **Hardware motion or still light:** In `Drift`, the motherboard and
  graphics card controllers run slow multi-color transitions on their own
  chips without waking the CPU. Switch to `Still` for steady light.
- **Three cooler faces:** The 480×480 circular cooler screen renders in your
  active Omarchy monospace font and offers three faces: `Block` (default, a
  stepped pixel ring with processor across the top, graphics across the
  bottom, and wattage and VRAM across the middle), `Mark` (Omarchy's
  double-walled emblem as outer CPU and inner GPU meters), and `Columns`
  (twin 14-segment level stacks showing all six readings at once). Only a
  part that reaches its thermal limit turns red.
- **Volatile writes and clean handback:** Omarig backs up your motherboard
  lighting report before its first write, keeps every lighting write in
  volatile controller memory so onboard flash never wears, and returns the
  cooler screen to its built-in hardware display when `omarigd` stops.

## Supported hardware

Omarig is currently built around the controllers in one desktop rig and
skips any device that isn't present:

- **Motherboard ARGB headers:** MSI Mystic Light USB HID (`0db0:0076`,
  290-byte `0x50` feature report across `JARGB_V2_1..3` and `JAF_1`)
- **Graphics card lightbar:** EVGA GeForce RTX 30-series FTW3 (`0x2D` on
  `NVIDIA i2c adapter 1`)
- **AIO cooler LCD:** Corsair Nautilus RS LCD (`1b1c:0c57`, 480×480
  circular USB HID display)
- **Monitor lighting:** ASUS ROG Aura USB HID (`0b05:1d38`)
- **Sensors:** Linux `hwmon` (`k10temp` / `zenpower` / `coretemp`, `nvme`,
  `spd5118`) and NVIDIA NVML (`libnvidia-ml.so.1`, loaded at runtime if
  installed)

## Install

Omarig needs Rust (1.85+ or `mise install`), ImageMagick (`magick`,
installed with Omarchy) for wallpaper sampling, and `uaccess` device rules
so `omarigd` runs as your normal user without root. For EVGA I2C lighting,
ensure `i2c-dev` is loaded and your user can open `/dev/i2c-*` (for
example via the `i2c` group).

```sh
sudo ./udev/install-udev
./bin/install
```

`bin/install` builds `omarig` and `omarigd` in release mode, installs them
to `~/.local/bin/`, enables the `omarigd.service` user unit, registers an
Omarchy `theme-set` hook, and enables the `gmchande.omarig` widget on the
right side of the bar.

## Shortcuts

Everything in the bar panel works with the mouse alone. Common keys while
the panel is open:

| Key | Does |
| --- | --- |
| `↑` `↓` or `k` `j` | Move between Case lights, Face, Motion, and Brightness |
| `←` `→` or `h` `l` | Switch lights off or on, pick a Face or Motion mode, or step brightness by 10% |
| `Enter` or `Space` | Toggle or cycle the highlighted row |
| `s` | Toggle Case lights (stealth blackout) |
| `f` | Cycle Face between Block, Mark, and Columns |
| `m` | Switch Motion between Drift and Still |
| `r` | Refresh sensor readings |
| `Esc` | Close the panel |

## Command line

Every panel control also works from `omarig`:

```sh
omarig status --json
omarig face <block|mark|columns|next>
omarig lights <theme|off|toggle>
omarig motion <drift|still|toggle>
omarig brightness <10..150>
omarig reload-theme
omarig dial release
omarig probe msi-restore
```

Your preferences (`stealth`, `face`, `motion`, and `brightness_pct`) and
the one-time factory motherboard backup (`msi-0x50-factory.bin`) live in
`$XDG_STATE_HOME/omarig/` (default `~/.local/state/omarig/`).

MIT License.
