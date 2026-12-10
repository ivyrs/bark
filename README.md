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

this project uses devenv, so install that then run `devenv shell`
