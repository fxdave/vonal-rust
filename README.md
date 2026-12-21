# Vonal global search

Vonal is a modern alternative to `dmenu`, `rofi`, `albert` etc...
Ideal for tiling window managers.

Both X11 and Wayland are supported.

## Installation & Usage

### 1. Installation

Build from source (Rust is required):
 - `cargo build --release`

*Alternatively:* Install from binary **on Archlinux**:

- `yay vonal-bin`

*Alternatively:* install from binary **for other distros**:

- Check releases: https://github.com/fxdave/vonal-rust/releases

### 2. Usage

- Start the daemon: `vonal`, e.g. from the autostart of your window manager
- Show the window: `vonalc toggle`, e.g. bound to a key

They talk over `$XDG_RUNTIME_DIR/vonal.sock` (`/tmp/vonal-$USER.sock` without `XDG_RUNTIME_DIR`), so they can be started from anywhere.

*Optionally*: If you use **bspwm**, an example rule to keep Vonal floating:
- `bspc rule -a vonal state=floating border=off`

*Optionally*: On **Wayland** the compositor decides where the window goes, so you may want a floating rule there as well. The app id is `vonal`.
- Hyprland: `windowrulev2 = float, class:^(vonal)$`
- Sway: `for_window [app_id="vonal"] floating enable`

To force X11 (XWayland) on a Wayland session, start the daemon with `WINIT_UNIX_BACKEND=x11`.

# Plugins

## launcher_plugin
![Preview](./docs/app-launcher-plugin.png)

A fuzzy search for .desktop files and executables in $PATH, supporting sub-actions
  - trigger: anything
  - shortcuts:
    - Up, Down, Left, Right, Enter
  - example commands:
    - `chr` finds chromium
    - `chr github.com` finds chromium and on enter, it opens it with `github.com`
    - `,` is for settings like reload application cache
## math_plugin
![Preview](./docs/math-plugin.png)

A python proxy
  - requires `python` in `$PATH`, and `wl-copy` (Wayland), `xsel` or `xclip` to copy
  - trigger: `=`
  - example commands:
    - `= sin(radians(90))` prints `1.0`
    - `= [i for i in range(1000) if i %99 == 0]` shows the numbers between 0 and 999 that are dividable by 99
## pass_plugin
![Preview](./docs/password-manager-plugin.png)

A configurable password manager plugin. It works with every password managers, however, the default config is only for GNU pass. This is not meant to be used from the search menu although you can reach it that way as well.
  - suggested binding: `super+p` `vonalc set_query "pass " show`
  - trigger: `pass`
  - example commands:
    - `pass fa` list every account name containing "fa", ignoring case
    - `pass add email` generates a password named "email" and copies it
    - `pass add email 123456` adds new password named "email" with password "123456" and copies it
    - `pass delete em` search for every password name containing `em` with offering a delete option for each 
    - `pass otp gi` search for every password name containing `gi` with offering to type or copy its OTP code (requires [pass-otp](https://github.com/tadfisher/pass-otp))
  - typing uses `xdotool` on X11 and `wtype` on Wayland, copying uses what `pass` uses (`wl-copy` on Wayland)
  - the password name is given to the commands as `$PASSWORD_NAME`. The secret to type is the first line printed by `command_show_password` / `command_show_otp`, copying runs `command_copy_password` / `command_copy_otp`.
  - `command_type_password` was removed, typing is built in. An old config is migrated when vonal starts: a customized `command_type_password` is kept as `deprecated_command_type_password` so it isn't lost, and `{name}` in the commands becomes `"$PASSWORD_NAME"`


# CLI

Synopsis: `vonalc commandA arg1 arg2 commandB arg1 ...`

- `restart`: restarts the vonal daemon
- `show`: show the window where the user is: on the focused monitor, also when it's open on another monitor or workspace
- `hide`: hide the window
- `toggle`: hide the window if it's open on the focused monitor, otherwise `show` it
- `set_query "something"`: writes the word "something" to the searchbar.

# Configuration

The configuration file is created on the fly to `~/.config/vonal/config.toml`.
You can see every existing config options, there. Changes are applied when the file is saved, no restart is needed.

`plugins` lists the plugins to run, in order: the first one that takes a query stops the ones after it.
The default is `["math_plugin", "pass_plugin", "launcher_plugin"]`.

Warning: On update you have to manually enable new plugins, by adding them to `plugins`.

# Contribution

Please let me know if you would like to use it. It would motivate me to work on the project.
Open any issues about new ideas. Tell me what plugins would you want to see.

Develop your own plugins, it's easy!
I put serious effort to make plugins both unlimited and simple.

The GUI is done with [egui](https://github.com/emilk/egui), which is tailored for quick progress.

An example plugin, in `src/vonal_daemon/plugins/say_hi.rs`:

```rust
use egui::Ui;

use super::{Plugin, PluginContext};

pub struct SayHi;

impl Plugin for SayHi {
    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) {
        if ctx.query.starts_with("hello") {
            ui.label("Hi!");
            // the plugins after this one don't run
            ctx.break_flow();
        }
    }
}
```

Then add it to the `match` in `PluginManager::configure` in `src/vonal_daemon/plugins/mod.rs`, behind a cargo feature like the others,
and add its name to `plugins` in the config. The `Plugin` trait there also has `configure` for config options.
Rows that can be picked with the keyboard are made with `List` and `ListUi::row` in `theme/list`.
