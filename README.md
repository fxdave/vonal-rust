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

## menu_plugin

A menu for scripts, like `dmenu` or `zenity`: `vonalc menu` asks the user in the window and prints the answer.
  - trigger: `vonalc menu [OPTIONS] [ITEM ...]`, items are arguments, or lines of stdin when there are none or `-` is given, `label<TAB>value` shows the label and prints the value
  - shortcuts:
    - typing filters, Enter or click picks, Up, Down, Escape clears the query, then cancels
    - `--multi`: Enter toggles, Ctrl+Enter is done
    - `--json`: Alt+Left goes back
  - options: `--prompt TEXT`, `--multi`, `--text` (typed text is accepted too; it reads stdin only with `-`), `--password`, `--number`, `--confirm QUESTION` (only Yes or No), `--default VALUE` (repeatable with `--multi`), `--required`, `--index` (print the index, `-1` for typed text), `--timeout SECONDS`, `--json`, `--help`
  - exit status: `0` answered, `1` cancelled (Escape, hidden, timed out, replaced by another menu, or "no" to `--confirm`), `2` error
  - example commands:
    - `printf 'red\ngreen\n' | vonalc menu --prompt 'Color?'` prints the picked color
    - `vonalc menu --index -- yes no` prints `0` or `1`
    - `vonalc menu --confirm 'Shut down?' && systemctl poweroff`
    - `name=$(vonalc menu --text --prompt 'Your name?')`
    - `ls | vonalc menu --multi --default a.txt` prints the picked files, one per line
  - `--json` asks the questions of stdin one after another and prints the answers as a JSON object, e.g. `{"name": "Bob", "age": 42}`:
    - input: a list of questions, or `{"timeout": SECONDS, "questions": [...]}`
    - question fields: `id` (default: its index), `type` (`select` `multi` `text` `password` `confirm` `number`; default: `select` with `options`, otherwise `text`), `prompt`, `options` (strings, `label<TAB>value` strings or `{"label", "value"}`), `default` (a list for `multi`), `required`, `text` (`select` and `multi` accept typed text too)
    - answers: a string, a list of strings for `multi`, a number for `number`, `true`/`false` for `confirm`
  - while a menu is open, the other plugins don't run. It works even if `plugins` in the config doesn't list it.

Warning: On update you have to manually enable new plugins.

# CLI

Synopsis: `vonalc commandA arg1 arg2 commandB arg1 ...`

- `restart`: restarts the vonal daemon
- `show`: show the window
- `hide`: hide the window
- `toggle`: show/hide the window
- `set_query "something"`: writes the word "something" to the searchbar.
- `<plugin command> [ARG ...]`: a command of a plugin, e.g. `menu`, see [menu_plugin](#menu_plugin). It takes every argument after it, so it can only be the first command.

# Configuration

The configuration file is created on the fly to `~/.config/vonal/config.toml`.
You can see every existing config options, there.

# Contribution

Please let me know if you would like to use it. It would motivate me to work on the project.
Open any issues about new ideas. Tell me what plugins would you want to see.

Develop your own plugins, it's easy!
I put serious effort to make plugins both unlimited and simple.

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
