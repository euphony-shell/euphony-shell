<p align="center">
  <img src="assets/wordmark.svg" alt="Euphony" width="360">
</p>

# Euphony Shell

> **Freedom and stability, in one chord.**

People say you have to choose: a desktop you can bend, or a desktop you can trust. Euphony is built on the belief that the two belong together, the way different notes become a chord. Everything here is yours to change, and every change has a way back.

This is a Wayland window manager and desktop shell written in Rust. It aims for full control over how the desktop looks, with as little memory use as possible.

> [!WARNING]
> Early experiment. It is not ready for daily use, and it is developed and tested on a single laptop with Intel and NVIDIA graphics.

## What is here

| Program | Folder | What it does |
|---|---|---|
| `euphony-shell` | `wm/` | The window manager, built on [Smithay](https://github.com/Smithay/smithay) |
| `euphony-ui` | `src/` | Horizon (the notch that becomes a bar), Orbit (the launcher), Symmetry (the settings), Canvas (the themes), Index (the files) and Poetics (pictures and text) |
| `euphony-core` | `core/` | Core, the terminal |
| `euphony-share` | `share/` | Sends a shared screen to PipeWire, and runs only while one is shared |

The window manager can currently:

- drive several screens, each on its own graphics card and frame schedule
- run native Wayland applications, with keyboard, mouse and touchpad
- survive switching terminals, unplugging a monitor, and suspend
- give every window the same title bar and buttons, merged into Horizon when maximized
- take every color, the transparency and the corner size from `~/.config/euphony/theme`, applied as soon as it is saved
- choose a theme, mix your own colors and keep them in Canvas, while the whole desktop follows
- turn Horizon, windows, and the lock and login screens into blurred or liquid glass, each one on its own, in Canvas. Without glass, none of it is drawn
- look through folders in Index with `euphony-ui index`, with thumbnails, search as you type, a quick look at every file and a panel with its details. It makes, renames, copies, moves and deletes them too, one or many at once: never over another file without asking, deleted files go to Trash, and `Ctrl+Z` takes every step back. Files can be dragged between folders, windows and other applications
- write names and titles in any script, loading the fonts for them only when needed
- round window corners, and fade windows in and out
- change sound, brightness, Wi-Fi and Bluetooth from the clock in Horizon, and lock, suspend, restart or shut down there
- run X11 applications, starting Xwayland only while one is open
- let games lock the pointer or keep it inside their window
- show notifications in Horizon
- answer the volume, microphone, brightness and media keys, with the level shown in Horizon
- take screenshots of an area or a whole screen, ready to paste
- record an area or a whole screen with its sound through `ffmpeg`, on the graphics card when it can
- keep the recording sign on the screen and out of the film, also above a fullscreen window
- share a screen or one window with OBS, Discord and browsers, after asking which one, through its own desktop portal
- lock the screen with its own lock screen, with a tall clock, a calendar, the music that is playing and a count of missed notifications. PAM checks the password. It stays locked if it crashes, and `swaylock` takes over if it keeps crashing
- fade to black and turn the screens off when idle, but not during a video, and lock before every suspend
- save power or never save any, with separate choices for the charger and the battery, through the power service of the system. Put the computer to sleep when nobody uses it, but not while something is playing
- change the order of the screens, the power mode, the idle times, the mouse, the touchpad and the keyboard in Symmetry, or in `~/.config/euphony/settings`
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
sudo apt install pkg-config libinput-dev libseat-dev libsystemd-dev libudev-dev libgbm-dev libxkbcommon-dev libpipewire-0.3-dev libclang-dev
cargo build --release
```

## Trying the window manager

It runs from a text terminal, as a normal user. Euphony leaves some work to programs that most desktops already have. Without one of them, only its own part is missing:

| Package | Needed for |
|---|---|
| `bubblewrap`, `ffmpeg` | Photos, wallpapers and most thumbnails. `ffmpeg` also records the screen |
| `swaylock` | The lock screen that takes over if the own one keeps crashing |
| `foot` | The terminal that takes over if Core cannot start |
| `xwayland` | X11 applications |
| `wireplumber`, `pipewire-bin` | Volume, and the sound of the timer |
| `network-manager`, `bluez` | Wi-Fi and Bluetooth |
| `playerctl` | The media keys |
| `polkitd` | Administrator passwords |
| `dconf-cli` | Telling GTK applications which window buttons to draw |

`wm/run.sh` is a development script for systems that use `cosmic-greeter`. It stops the login screen, starts the window manager from `tty3`, and brings the login screen back when you leave. Give it a number to stop after that many minutes.

To choose Euphony from the login screen, build it with `cargo build --release -p euphony-shell --features measure --target-dir target/measure` as well as `cargo build --release`, then run this from the repository:

```bash
wm/euphony save
sudo wm/euphony install
```

`sudo euphony remove` takes it away again and leaves your settings.

## Versions and recovery

`wm/euphony save` packs the current build in `~/.local/share/euphony/ready`. `sudo wm/euphony install` puts it in `/usr/local/lib/euphony`, where only root can change it, and adds Euphony to the login screen, the `euphony` command, and Symmetry, Canvas, Index, Poetics and Core to the launcher. Nothing restarts by itself. Changing to another installed version needs no `sudo`. Index then opens folders, and Poetics pictures and text, in Euphony, through `~/.config/euphony-mimeapps.list`, and other desktops keep their own applications. A version that still responds after five minutes marks itself as healthy. After three crashes within a minute, the last healthy version comes back by itself. A crash behind the lock screen always ends in the login screen.

| Command | Action |
|---|---|
| `euphony status` | Show what is running, the installed versions and the last events |
| `euphony restart` | Start the window manager again, which closes every application |
| `euphony updates` | Estimate how risky the waiting system updates are. It installs nothing |
| `euphony unlock` | Open the lock screen from another terminal or over SSH. Windows stay open |
| `euphony back` | Change to the last healthy version before this one |
| `euphony use VERSION` | Change to any installed version |
| `euphony login` | End the session and return to the login screen |
| `euphony call DESKTOP` | Show the applications of another desktop that Euphony replaces, such as `euphony call cosmic`, until the next start |
| `euphony dismiss` | Hide them again. Open windows stay open |

The window manager keeps its own memory out of swap. On Pop!_OS, give it the same processor priority as other desktops, and delete the file to undo it:

```bash
sudo install -D -m 644 wm/scheduler.kdl /etc/system76-scheduler/process-scheduler/euphony.kdl
sudo systemctl reload com.system76.Scheduler
```

To hear in the notch when a long command in Core has ended, add this to the end of `~/.zshrc`:

```bash
if [[ $TERM_PROGRAM == euphony-core && -r /usr/local/lib/euphony/core.zsh ]]; then source /usr/local/lib/euphony/core.zsh; fi
```

`wm/rescue-test.sh` checks all of this in a temporary folder.

`phone.sh` limits an SSH key to `status`, `restart`, `back` and `login`. Put this in front of the key in `~/.ssh/authorized_keys`:

```
command="/usr/local/lib/euphony/phone.sh",restrict
```

Write `phone.sh status` there instead for a key that may only look.

`Super+/` shows every shortcut in Symmetry. Type to find one, click it and press the new keys. You can also add your own, to open an application or run a command. These are the ones Euphony starts with:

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
| `Super+Ctrl+S` | Take a screenshot |
| `Super+Ctrl+R` | Record the screen, press again to stop |
| `Super+/` | Show and change the shortcuts |
| `Super+Esc` | Lock the screen |
| `Ctrl+Alt+F1` to `F12` | Switch to another terminal |
| `Ctrl+Alt+Backspace` | Leave the window manager |

The last two always stay the same, so there is a way out whatever you change. Changes are kept in `~/.config/euphony/shortcuts`; delete that file to start over.

Drag the screens in Symmetry to match your desk. Until then they stand from left to right in the order given by `SCREENS_LEFT_TO_RIGHT` in `wm/src/config.rs`.

## Testing without a screen

The window manager can draw into memory while another desktop is running:

```bash
cargo test
cargo build --workspace --bins --examples
cargo run -p euphony-shell --example offscreen /dev/dri/renderD128
```

Add a path such as `/tmp/picture.ppm` to keep a picture of every step. That writes about 400 MB.

## Security

What Euphony does to protect you:

- It runs as a normal user, never as root, but its programs belong to root, so other programs of yours cannot replace them. PAM checks your password on the lock and login screens, and polkit checks it when a program asks for more rights.
- The screen stays locked when the lock screen crashes.
- Only its own programs may draw panels, lock the screen, take screenshots, record, or list your windows. Everything else has to ask through the desktop portal, and you choose what it sees every time.
- A recording or a shared screen always has a red sign in Horizon.
- Photos, videos, documents and wallpapers are read by other programs inside a box made with `bubblewrap`. The box has no network and sees one file, not your folders. Without `bubblewrap` they are not read at all. Euphony reads PNG thumbnails and icons itself, with limits on their size.
- Names of files and text in the terminal cannot pretend to be something else with hidden characters.

What it cannot protect you from:

- A program you run yourself has your rights. It can read your files, and with some effort act as one of the programs of Euphony. Run programs you do not trust in a sandbox, such as Flatpak.
- X11 applications can watch and control each other. Wayland applications cannot.
- Someone who holds the computer while it is on, or whose disk is not encrypted. Encrypt the disk.
- No one from outside has reviewed this code yet.

Found a hole? Please do not open a public issue with the details. Open one that only says you found something, and we will agree on a private way to talk.

## Mirrors

- [GitHub](https://github.com/euphony-shell/euphony-shell)
- [Codeberg](https://codeberg.org/euphony-shell/euphony-shell)

## License

Copyright (C) 2026 melodimistis

Euphony Shell is free software. You can redistribute it and modify it under the terms of the [GNU General Public License](LICENSE), either version 3 or, at your option, any later version.
