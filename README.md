# Euphony Shell

A Wayland window manager and desktop shell written in Rust. It aims for full control over how the desktop looks, with as little memory use as possible.

> [!WARNING]
> Early experiment. It is not ready for daily use, and it is developed and tested on a single laptop with Intel and NVIDIA graphics.

## What is here

| Program | Folder | What it does |
|---|---|---|
| `euphony-shell` | `wm/` | The window manager, built on [Smithay](https://github.com/Smithay/smithay) |
| `euphony-ui` | `src/` | Prototypes of the notch (clock and calendar) and Orbit (launcher) |

The window manager can currently:

- drive several screens, each on its own graphics card and frame schedule
- run native Wayland applications, with keyboard, mouse and touchpad
- survive switching terminals, unplugging a monitor, and suspend
- return windows to their monitor when it is plugged back in

Moving and resizing windows, workspaces, animations and X11 applications are not there yet.

## Building

You need a recent stable Rust toolchain. On Ubuntu 24.04 or Pop!_OS 24.04:

```bash
sudo apt install pkg-config libinput-dev libseat-dev libsystemd-dev libudev-dev libgbm-dev libxkbcommon-dev
cargo build --release
```

## Trying the window manager

It runs from a text terminal, as a normal user. The default terminal application is [foot](https://codeberg.org/dnkl/foot).

`wm/run.sh` is a development script for systems that use `cosmic-greeter`. It stops the login screen, starts the window manager from `tty3`, and brings the login screen back after five minutes or when you leave.

| Keys | Action |
|---|---|
| `Super+Enter` | Open a terminal |
| `Super+Q` | Close the active window |
| `Ctrl+Alt+F1` to `F12` | Switch to another terminal |
| `Ctrl+Alt+Backspace` | Leave the window manager |

Screens are arranged from left to right in the order given by `SCREENS_LEFT_TO_RIGHT` in `wm/src/config.rs`.

## Testing without a screen

The window manager can draw into memory while another desktop is running:

```bash
cargo test
cargo run -p euphony-shell --example offscreen /dev/dri/renderD128 picture.ppm
```

## Mirrors

- [GitHub](https://github.com/melodimistis/euphony-shell)
- [Codeberg](https://codeberg.org/melodimistis/euphony-shell)
