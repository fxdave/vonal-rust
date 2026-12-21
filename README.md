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

A general menu for scripts, like `dmenu`, `rofi -dmenu` or `zenity`: `vonalc menu` asks the user in vonal's window and prints the answer.
  - while a menu is open, it owns the window: the query filters its items, other plugins don't run
  - Enter or a click picks, Up/Down move, Escape clears the query, then cancels
  - it always works, even if your `plugins` list in the config was saved before this plugin existed
  - exit status: `0` answered, `1` cancelled (Escape, the window was hidden, `--timeout`, another menu took its place, or "No" to `--confirm`), `2` error (e.g. the daemon isn't running)

Pick one item, from stdin or from the arguments:

```sh
printf 'red\ngreen\nblue\n' | vonalc menu --prompt 'Color?'
vonalc menu -- yes no
```

Show a label but print a value, separated by a TAB, or print the index of the item:

```sh
printf 'Firefox\tfirefox\nTerminal\talacritty\n' | vonalc menu --prompt 'Open' | sh
ls | vonalc menu --index
```

Questions:

```sh
vonalc menu --confirm 'Shut down?' && systemctl poweroff
name=$(vonalc menu --text --prompt 'Your name?')
pass=$(vonalc menu --password --prompt 'Passphrase')
age=$(vonalc menu --number --default 30 --prompt 'Age?')
# pick several, one per line (Enter toggles, Ctrl+Enter is done)
printf 'a\nb\nc\n' | vonalc menu --multi --default a
# an item or anything typed
git branch --format='%(refname:short)' | vonalc menu --text --prompt 'Branch'
```

Every option is in `vonalc menu --help`: `--prompt`, `--multi`, `--text`, `--password`, `--number`, `--confirm`, `--default` (more times with `--multi`), `--required`, `--index`, `--timeout SECONDS`, `--json`.

### Questionnaires

`vonalc menu --json` reads a list of questions from stdin, asks them one after another, and prints the answers as a JSON object. Alt+Left (or the Back button) goes back to the previous question.

```sh
vonalc menu --json <<'JSON' | jq .
[
  {"id": "color", "prompt": "Favorite color?", "options": ["red", {"label": "Green (nature)", "value": "green"}], "default": "green"},
  {"id": "toppings", "type": "multi", "prompt": "Toppings?", "options": ["cheese", "ham", "olives"], "required": true},
  {"id": "name", "type": "text", "prompt": "Your name?", "default": "Anon"},
  {"id": "age", "type": "number", "prompt": "Age?"},
  {"id": "agree", "type": "confirm", "prompt": "Agree?"}
]
JSON
# {"color": "green", "toppings": ["cheese"], "name": "Anon", "age": 42, "agree": true}
```

The input is a list of questions, or `{"timeout": SECONDS, "questions": [...]}`. A question:

| field      | type                              | meaning |
|------------|-----------------------------------|---------|
| `id`       | string                            | key of the answer, the index of the question by default |
| `type`     | `select` `multi` `text` `password` `confirm` `number` | `select` when it has `options`, otherwise `text` |
| `prompt`   | string                            | the question |
| `options`  | list of strings or `{"label", "value"}` | the items, a string can be `label<TAB>value` |
| `default`  | string, number, bool, or a list for `multi` | preselected option or prefilled text |
| `required` | bool                              | an empty answer isn't accepted, default `false` |
| `text`     | bool                              | `select` and `multi` accept typed text too |

The answers: `select`, `text` and `password` give a string, `multi` a list of strings, `number` a number, `confirm` `true` or `false`. If one question is cancelled, nothing is printed and the exit status is `1`.


Warning: On update you have to manually enable new plugins.

# CLI

Synopsis: `vonalc commandA arg1 arg2 commandB arg1 ...`

- `restart`: restarts the vonal daemon
- `show`: show the window
- `hide`: hide the window
- `toggle`: show/hide the window
- `set_query "something"`: writes the word "something" to the searchbar.
- `menu [OPTIONS] [ITEM ...]`: asks the user and prints the answer, see [menu_plugin](#menu_plugin). It takes every argument after it, so it can only be the first command.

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
