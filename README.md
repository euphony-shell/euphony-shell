# Euphony Shell

A Wayland window manager and desktop shell written in Rust. It aims for full control over how the desktop looks, with as little memory use as possible.

> [!WARNING]
> Early experiment. It is not ready for daily use, and it is developed and tested on a single laptop with Intel and NVIDIA graphics.

## What is here

| Program | Folder | What it does |
|---|---|---|
| `euphony-shell` | `wm/` | The window manager, built on [Smithay](https://github.com/Smithay/smithay) |
| `euphony-ui` | `src/` | Horizon (the notch that becomes a bar) and Orbit (the launcher) |

The window manager can currently:

- drive several screens, each on its own graphics card and frame schedule
- run native Wayland applications, with keyboard, mouse and touchpad
- survive switching terminals, unplugging a monitor, and suspend
- give every window the same title bar and buttons, merged into Horizon when maximized
- take every color, the transparency and the corner size from `~/.config/euphony/theme`, applied as soon as it is saved
- round window corners, and fade windows in and out
- change sound, brightness, Wi-Fi and Bluetooth from the clock in Horizon, and lock, suspend, restart or shut down there
- run X11 applications, starting Xwayland only while one is open
- let games lock the pointer or keep it inside their window
- show notifications in Horizon
- answer the volume, microphone, brightness and media keys, with the level shown in Horizon
- take screenshots of an area or a whole screen, ready to paste
- lock the screen with `swaylock`, and stay locked if it crashes
- lock by itself after ten idle minutes and before every suspend, but not during a video
- ask for administrator passwords in Horizon, checked by polkit
- bring Horizon back when it crashes, and end applications that stopped answering
- switch windows in Parallax, where live windows circle the screen
- minimize a window into a star that flies into the notch
- return windows to their monitor when it is plugged back in
- move, resize, maximize and fullscreen windows, with motion that can turn around midway
- show layer-shell panels such as Orbit, with previews of open windows
- snap windows to halves and quarters, and keep separate workspaces on every screen

## Building

You need a recent stable Rust toolchain. On Ubuntu 24.04 or Pop!_OS 24.04:

```bash
sudo apt install pkg-config libinput-dev libseat-dev libsystemd-dev libudev-dev libgbm-dev libxkbcommon-dev
cargo build --release
```

## Trying the window manager

It runs from a text terminal, as a normal user. The default terminal application is [foot](https://codeberg.org/dnkl/foot).

`wm/run.sh` is a development script for systems that use `cosmic-greeter`. It stops the login screen, starts the window manager from `tty3`, and brings the login screen back when you leave. Give it a number to stop after that many minutes.

To choose Euphony from the login screen, build it with `cargo build --release -p euphony-shell --features measure --target-dir target/measure` as well as `cargo build --release`, then run this from the repository:

```bash
sed "s|@SESSION@|$PWD/wm/session.sh|" wm/euphony.desktop | sudo tee /usr/share/wayland-sessions/euphony.desktop
```

Delete that file to remove it again.

## Versions and recovery

`wm/euphony save` keeps the current build in `~/.local/share/euphony`, and the login screen uses that copy from then on. A version that still responds after five minutes marks itself as healthy. After three crashes within a minute, the last healthy version comes back by itself. A crash behind the lock screen always ends in the login screen.

| Command | Action |
|---|---|
| `euphony status` | Show what is running, the saved versions and the last events |
| `euphony restart` | Start the window manager again, which closes every application |
| `euphony updates` | Estimate how risky the waiting system updates are. It installs nothing |
| `euphony back` | Change to the last healthy version before this one |
| `euphony use VERSION` | Change to any saved version |
| `euphony login` | End the session and return to the login screen |

Link `~/.local/share/euphony/euphony` into a folder on your `PATH` to use it by name. `wm/rescue-test.sh` checks all of this in a temporary folder.

`phone.sh` limits an SSH key to `status`, `restart`, `back` and `login`. Put this in front of the key in `~/.ssh/authorized_keys`:

```
command="~/.local/share/euphony/phone.sh",restrict
```

Write `phone.sh status` there instead for a key that may only look.

| Keys | Action |
|---|---|
| `Super` | Open or close Orbit, the launcher |
| `Super+T`, `Super+B` | Open a terminal or the browser |
| `Super+Q`, `Alt+F4` | Close the active window |
| `Super+M`, `Super+F11` | Maximize or fullscreen |
| `Super` + left drag | Move a window |
| `Super` + right drag | Resize a window |
| `Super+Arrow` | Focus the next window, then the next screen or workspace |
| `Super+Shift+Arrow` | Snap a window to halves and quarters, then send it further |
| `Super+Tab`, `Alt+Tab` | Switch windows in Parallax, add `Shift` to go backwards |
| `Super+1` to `9`, `Super+0` | Go to a workspace, or to the last one |
| `Super+Ctrl+Up/Down` | Go to the previous or next workspace |
| the same with `Shift` | Take the window along |
| `Super+Alt+Left/Right` | Go to the next screen |
| `Super+Shift+Alt+Left/Right` | Send the window to the next screen |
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

- [GitHub](https://github.com/euphony-shell/euphony-shell)
- [Codeberg](https://codeberg.org/euphony-shell/euphony-shell)

## License

Copyright (C) 2026 melodimistis

Euphony Shell is free software. You can redistribute it and modify it under the terms of the [GNU General Public License](LICENSE), either version 3 or, at your option, any later version.
