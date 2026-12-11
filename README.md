# bark

a (very wip) minimal desktop shell designed for niri.

currently implemented:

- [x] (very basic) bar

## requirements

- niri
- a wayland compositor with wlr-layer-shell (niri has it) and a vulkan driver
- rust and cargo (when building from source)

## install

### cargo

```sh
cargo install bark-shell
```

### build from source

```sh
cargo build --release --locked
./target/release/bark
```

## hacking

run `nix develop` for the toolchain (with clippy, rustfmt and rust-analyzer)
and the libraries GPUI needs. it also installs clippy and rustfmt as git
pre-commit hooks.

## usage

run `bark`. keybinds talk to the running bark with `bark msg`:

```sh
bark msg dismiss       # close the newest notification
bark msg dismiss-all
bark msg dnd           # toggle do-not-disturb
bark msg reload        # re-read the config
bark msg control-centre  # open or close the control centre
bark msg wallpaper-next  # change the wallpaper now
```

## config

`~/.config/bark/config.toml` (every key is optional):

```toml
[bar]
edge = "top"                 # or "bottom"

[keyboard.labels]
"English (US)" = "us"

[media]
ignore = ["firefox"]

[notifications]
timeout = 5                  # seconds

[calendar]
path = "~/.local/share/calendars"   # vdirsyncer storage (the default)
hide = ["routines"]                 # calendars to leave out

[wallpaper]
source = "flow"              # "flow", "blobs", "photos" (needs directory) or "none"
directory = "~/Pictures"     # where "photos" looks (unset by default)
interval = 1800              # seconds between new wallpapers; 0 means never
cell = 4                     # size of a dither cell, in logical pixels
palette = "duotone"          # "duotone" (canvas and accent) or "ramp"
brightness = -0.45           # added after contrast, -1.0 to 1.0
contrast = 0.5               # 1.0 leaves the picture as it is
scale = 3.0                  # about how many large features span the longer side
drift = 30.0                 # cells a minute the picture drifts; 0 keeps it still (0 to 600)
steps = 6                    # new frames a second while drifting (1 to 30)
morph = 0.3                  # how much the shapes change as they drift (0 to 2)
```
