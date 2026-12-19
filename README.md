# CrabDisk

A small Linux desktop app in Rust + Slint that shows disk health using `smartctl`. Think CrystalDiskInfo, but minimal.

## Requirements

- `smartmontools` (provides `smartctl`)
- `polkit` (provides `pkexec`, used to ask for administrator rights)

On Arch Linux: `sudo pacman -S smartmontools polkit`

Start CrabDisk from the application menu. The desktop entry runs
`crabdisk-launcher`, which starts the app as root through polkit (`pkexec`).
Polkit asks for administrator authorization once and the whole app runs with
administrator rights.

`pkexec` removes the display environment variables (`DISPLAY`,
`WAYLAND_DISPLAY`, `XAUTHORITY`, `XDG_RUNTIME_DIR`). Without them the window
fails with "neither WAYLAND_DISPLAY nor WAYLAND_SOCKET nor DISPLAY is set".
The launcher passes these variables to the root process, so the window opens.

To start the app as root from a terminal, run:

```sh
crabdisk-launcher
```

When you start the binary directly (`crabdisk` or `cargo run -p app`), it runs
as your normal user and asks polkit only when it needs to read a disk.

## Desktop integration

The packages install a desktop entry, an icon and AppStream metadata:

- `/usr/share/applications/io.github.ahmed_x86.CrabDisk.desktop`
- `/usr/share/icons/hicolor/*/apps/io.github.ahmed_x86.CrabDisk.*`
- `/usr/share/metainfo/io.github.ahmed_x86.CrabDisk.metainfo.xml`

CrabDisk then appears in the application menu with its own icon.

## Run

```sh
cargo run -p app
```

## Themes

Click the gear button at the top of the disk list to open Settings. There you can
pick one of the built-in themes (the default one is called `Default`) or enter
your own hex colors for background, surface, text and accent.

The choice is saved in `$XDG_CONFIG_HOME/crabdisk/theme.txt`
(usually `~/.config/crabdisk/theme.txt`) and restored on the next start.

## Languages

UI text lives in `crates/i18n/locales/<code>.txt`, one `key = value` line per
text. English (`en.txt`) is the default and the fallback for missing keys.
Arabic and German are included.

To add a language, copy `en.txt` to `<code>.txt`, translate the values, and
rebuild. The app picks the language from `LC_ALL`, `LC_MESSAGES` or `LANG`.

Text direction (RTL/LTR) is not part of a language file. It is kept as a
separate setting for later.

## Checks

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
```

## Workspace

- `crates/model` — plain data types, no I/O
- `crates/i18n` — translation base and `.txt` language files
- `crates/smartctl` — runs `smartctl --json --scan` and `smartctl --json -a <device>`, parses JSON into model types
- `crates/health` — pure functions from disk model to status + reason
- `crates/ui` — Slint UI only, depends on none of the other crates
- `crates/app` — the `crabdisk` binary: runs smartctl on background threads, formats values for the UI, and applies/saves themes

Health comes only from `smart_status`, NVMe `critical_warning`, ATA prefailure thresholds, `when_failed`, raw values of ATA IDs 5, 196, 197 and 198, NVMe `media_errors` and `percentage_used`. Other vendor-specific raw values are not judged. Fixtures live in `crates/smartctl/tests/fixtures/`.
