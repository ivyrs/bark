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
```
