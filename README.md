# Omarig

Omarig carries your Omarchy 4 theme and wallpaper into your desktop case
lighting and circular AIO cooler screen, lowers them after 10 PM, and dims
them to a low glow when your display sleeps.

<img src="preview.png" alt="The Omarchy bar opens the Omarig panel showing processor, graphics, memory, and drive temperatures alongside Face, Motion, and Brightness controls, beside the Block, Mark, and Columns cooler faces.">

```sh
sudo ./udev/install-udev
./bin/install
```

- **In the bar:** Click the gauge icon to check temperatures, power, and
  VRAM or change settings. Right-click to turn every case light and the
  cooler screen off, or scroll over the icon to step brightness up and
  down.
- **Case and monitor light:** Switching your Omarchy theme or background
  samples the top, middle, and bottom of the wallpaper with `colors.toml`
  and spreads a four-color chord across your fans, graphics card lightbar,
  and monitor stand. `Drift` runs slow transitions on the hardware
  controllers themselves, and `Still` holds steady light.
- **Three cooler faces:** Pick `Block`, `Mark`, or `Columns` for the
  480×480 circular cooler screen, rendered in your active Omarchy
  monospace font. Only a part at its thermal limit turns red.
- **Safe writes:** Omarig backs up your motherboard lighting report before
  its first write, keeps lighting changes in volatile controller memory so
  onboard flash never wears, and hands the cooler screen back to its
  built-in display when `omarigd` stops.

<img src="faces.gif" alt="Block, Mark, and Columns cooler faces inside a white pump housing cycling through Tokyo Night, Kanagawa, Catppuccin Latte, and Retro 82 themes.">

## Shortcuts and CLI

Everything in the panel works with the mouse alone. Common keys:

| Key | Does |
| --- | --- |
| `↑` `↓` or `k` `j` | Move between Case lights, Face, Motion, and Brightness |
| `←` `→` or `h` `l` | Switch lights off or on, pick a Face or Motion mode, or step brightness |
| `Enter` or `Space` | Toggle or cycle the highlighted row |
| `s` `f` `m` `r` | Toggle stealth, cycle Face, switch Motion, refresh readings |

```sh
omarig status --json
omarig face <block|mark|columns|next>
omarig lights <theme|off|toggle>
omarig motion <drift|still|toggle>
omarig brightness <10..150>
omarig dial release
omarig probe msi-restore
```

## Supported hardware

Omarig is built around the controllers in one desktop rig and skips any
device that isn't present: MSI Mystic Light USB HID (`0db0:0076`), EVGA
GeForce RTX 30-series FTW3 (`0x2D` on `NVIDIA i2c adapter 1`, needing
`i2c-dev` and user access to `/dev/i2c-*`), Corsair Nautilus RS LCD
(`1b1c:0c57`), ASUS ROG Aura USB HID (`0b05:1d38`), Linux `hwmon`
(`k10temp`, `zenpower`, `coretemp`, `nvme`, `spd5118`), and NVIDIA NVML
(`libnvidia-ml.so.1`, loaded at runtime if installed).

Building needs Rust 1.85+ (or `mise install`) and ImageMagick (`magick`,
included with Omarchy). Your settings and the one-time motherboard backup
live in `$XDG_STATE_HOME/omarig/` (default `~/.local/state/omarig/`).

MIT License.
