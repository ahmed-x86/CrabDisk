# CrabDisk

A small Linux desktop app in Rust + Slint that shows disk health using `smartctl`. Think CrystalDiskInfo, but minimal.

## Requirements

- `smartmontools` (provides `smartctl`)
- `polkit` (provides `pkexec`, used only when reading SMART data needs root)

On Arch Linux: `sudo pacman -S smartmontools polkit`

The app runs as your normal user. Never start the GUI as root.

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

## Checks

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
```

## Workspace

- `crates/model` — plain data types, no I/O
- `crates/smartctl` — runs `smartctl --json --scan` and `smartctl --json -a <device>`, parses JSON into model types
- `crates/health` — pure functions from disk model to status + reason
- `crates/ui` — Slint UI only, depends on none of the other crates
- `crates/app` — the `crabdisk` binary: runs smartctl on background threads, formats values for the UI, and applies/saves themes

Health comes only from `smart_status`, NVMe `critical_warning`, ATA prefailure thresholds, `when_failed`, raw values of ATA IDs 5, 196, 197 and 198, NVMe `media_errors` and `percentage_used`. Other vendor-specific raw values are not judged. Fixtures live in `crates/smartctl/tests/fixtures/`.
