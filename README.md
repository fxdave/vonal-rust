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

- Start the daemon: `./target/release/vonal`
- Show the window: `./target/release/vonalc toggle`

<small>(They have to be called from the same directory.)</small>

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

## plugin_host

Plugins from anyone, in any language which builds a WebAssembly component (Rust, JavaScript or
TypeScript, Python, Go, ...). The interface is typed, in [wit/vonal.wit](./wit/vonal.wit): plugins
build their UI with vonal's own rows, buttons and setting controls, a text field, images and a
canvas to draw on, and they run in a sandbox.

  - install: put `<name>.wasm` into `~/.config/vonal/plugins/` (or `$XDG_CONFIG_HOME/vonal/plugins/`,
    or a directory of `$XDG_CONFIG_DIRS`, like `/etc/xdg/vonal/plugins/`)
  - enable: add its name to `plugins` in the config, where it should be in the order, e.g.
    `plugins = ["plot", "math_plugin", "pass_plugin", "launcher_plugin"]`. Plugins which aren't
    listed don't run.
  - its settings are in the section of its name, e.g. `[plot]`
  - it can only reach its own data directory. What else it may do is up to you, in
    `[plugin_host.<name>]`: `spawn` (programs it may run), `network`, `read_dirs`, `write_dirs`
  - examples: [`plot`](./examples/plugins/plot-rust) (Rust): `plot sin(x) * x` draws the function,
    which can be moved and zoomed; [`color`](./examples/plugins/color-ts) (TypeScript): `color teal`
    is a color picker
  - write your own: [docs/plugins.md](./docs/plugins.md)

Warning: On update you have to manually enable new plugins.

# CLI

Synopsis: `vonalc commandA arg1 arg2 commandB arg1 ...`

- `restart`: restarts the vonal daemon
- `show`: show the window
- `hide`: hide the window
- `toggle`: show/hide the window
- `set_query "something"`: writes the word "something" to the searchbar.

# Configuration

The configuration file is created on the fly to `~/.config/vonal/config.toml`.
You can see every existing config options, there.

# Contribution

Please let me know if you would like to use it. It would motivate me to work on the project.
Open any issues about new ideas. Tell me what plugins would you want to see.

Develop your own plugins, it's easy!
I put serious effort to make plugins both unlimited and simple.
In any language with the [plugin_host](./docs/plugin-protocol.md), or in Rust as below.

The GUI is done with [egui](https://github.com/emilk/egui), which is tailored for quick progress.

An example plugin:

```rust

struct SayHiPlugin {}

impl Plugin for SayHiPlugin {
    fn search(
        &mut self,
        query: &mut String,
        ui: &mut Ui,
        _window: &GlutinWindowContext,
    ) -> PluginFlowControl {
      if query.starts_with("hello") {
        ui.label("Hi!");

        return PluginFlowControl::Break
      }


      PluginFlowControl::Continue
    }
}

```
