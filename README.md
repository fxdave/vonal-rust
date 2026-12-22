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
    - an expression is shown with its formula, like `√2/3 + 2¹⁰` for `sqrt(2)/3 + 2**10`, which can be copied as Unicode, LaTeX or Python, and its result
    - `= y == 3**x` draws a graph. Equations with `x` or `y` are plotted: `y == f(x)`, `x == f(y)` and implicit ones like `x**2 + y**2 == 25`. Scroll, drag or ctrl+scroll to move and zoom, double click to reset.
    - `= [y == x**i for i in range(1, 5)]` or `= [y == sin(x), y == cos(x), x**2 + y**2 == 4]` draws several equations in one graph, with a legend. A list, tuple or comprehension of equations works.
    - an equation is shown as an analysis (Down, Left/Right and Enter, or click):
      - **Formula**: the equation written out (`y = 3ˣ`), and one row to copy it as Unicode, LaTeX (`y = 3^{x}`) or Python (as typed). The row shows what the focused or hovered button copies
      - **Graph**: the plot, with
        - **Copy image…**, a live preview of the PNG with its settings: shape (16:9, 4:3, 3:2, 1:1, or custom: drag the corner of the preview), scale (1× to 4×, like DPI: 16:9 at 2× is 1920×1080, and text and lines keep their size at every shape), text size, dark or light theme, solid or transparent background, line width, and the title, grid and legend. Drag or scroll the preview to move it, ctrl+scroll to zoom, double click to go back. Images have the same scale on both axes, whatever their shape. It uses `wl-copy` on Wayland or `xclip` on X11.
        - **Reset view**, once the graph was moved or zoomed

![Graph](./docs/math-plugin-graph.png)

  Graph settings in the `[math_plugin]` section of the config:
  ```toml
  graph_x_min = -10.0       # x range of the first view
  graph_x_max = 10.0
  graph_y_min = -10.0       # y range for `x == f(y)` and implicit equations
  graph_y_max = 10.0
  graph_samples = 500       # samples of `y == f(x)` and `x == f(y)`
  graph_grid_samples = 200  # grid size of implicit equations, along the longer side
  graph_height = 300.0      # height of the plot in pixels
  ```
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

A menu for scripts, like `dmenu`, `rofi -dmenu` or `zenity`: `vonalc menu` asks the user in the window and prints the answer. A plain menu looks like the results of any plugin; icons, descriptions, sections, colors, actions, buttons and forms are optional.

![Menu](./docs/menu-plugin.png)

  - trigger: `vonalc menu [OPTIONS] [ITEM ...]`, items are arguments, or lines of stdin when there are none or `-` is given, `label<TAB>value` shows the label and prints the value
  - shortcuts:
    - typing filters, Enter or click picks, Up, Down, Escape clears the query, then cancels
    - Left and Right go to the buttons of an item, like the launcher's
    - `--multi`: Enter toggles, Ctrl+Enter is done
    - `--json`: Alt+Left goes back
  - options: `--prompt TEXT`, `--multi`, `--text` (typed text is accepted too; it reads stdin only with `-`), `--password`, `--number`, `--confirm QUESTION` (only Yes or No), `--default VALUE` (repeatable with `--multi`), `--selected-row N`, `--required`, `--index` (print the index, `-1` for typed text), `--format FORMAT` (like rofi's: `s` value, `i` index, `d` index from 1, `q` quoted value, `f` typed text, `F` quoted typed text), `--timeout SECONDS`, `--json`, `--help`
  - looks, all optional:
    - `--message TEXT`: a line under the search bar
    - `--image PATH|ICON`: a picture above the items
    - `--active ROWS`, `--urgent ROWS`: items in blue or red. ROWS are like rofi's: `0,2`, `5:` (from 5), `-1` (the last), `2:4`, `7-9`
    - `--buttons`: the items are buttons side by side, e.g. `--confirm 'Shut down?' --buttons`
    - `--lines N`: how many items are shown at once (default: `list_length` in `[menu_plugin]`)
    - `--markup`: the items have Pango markup, which is removed; `--separator TEXT`: items on stdin are split by TEXT
  - row options follow an item like in rofi, after `\0`, separated by `\x1f`: `printf 'Music\0icon\x1ffolder-music\x1fdescription\x1f~/Music\n' | vonalc menu`
    - `icon`: a name of the icon theme (GTK's, then hicolor and Adwaita) or an SVG or PNG path, with comma separated fallbacks
    - `description`: dim text after the item, which is searched too; `meta`: hidden words which find the item; `display`: shown instead of the item, which is still printed
    - `active`, `urgent`: `true` makes it blue or red; `nonselectable`: shown, but it can't be picked; `header`: a section title over the items after it; `permanent`: shown whatever is typed
    - a line `\0prompt\x1fTEXT` sets the prompt, and so do `message`, `active` and `urgent` lines
  - actions, other ways to pick an item: `--action LABEL[=KEY]` adds a button to each item and a key like `Alt+d` or `Ctrl+Return`; `--action =KEY` only a key. The first action exits with `10`, the second with `11`, and so on.
  - rofi scripts can switch to `vonalc menu`: `-dmenu -p -mesg -a -u -l -i -sep -format -selected-row -select -multi-select -password -markup-rows -no-custom -only-match -kb-custom-1` … `-kb-custom-19` work. Theme and window options like `-theme-str` are refused with exit 2: vonal's looks are set in its config
  - exit status: `0` answered, `1` cancelled (Escape, hidden, timed out, replaced by another menu, or "no" to `--confirm`), `2` error, `10`-`28` picked by an action
  - example commands:
    - `printf 'red\ngreen\n' | vonalc menu --prompt 'Color?'` prints the picked color
    - `vonalc menu --index -- yes no` prints `0` or `1`
    - `vonalc menu --confirm 'Shut down?' && systemctl poweroff`
    - `name=$(vonalc menu --text --prompt 'Your name?')`
    - `ls | vonalc menu --multi --default a.txt` prints the picked files, one per line
    - `printf 'Files\0icon\x1fsystem-file-manager\nTerminal\0icon\x1futilities-terminal\n' | vonalc menu`
    - `ls | vonalc menu --action 'Delete=Alt+d'; [ $? = 10 ] && echo delete`
  - `--json` asks the questions of stdin one after another and prints the answers as a JSON object, e.g. `{"name": "Bob", "age": 42}`:
    - input: a list of questions, or `{"questions": [...], "timeout": SECONDS, "lines": N}`
    - question fields: `id` (default: its index), `type` (`select` `multi` `text` `password` `confirm` `number`; default: `select` with `options`, otherwise `text`), `prompt`, `message`, `image`, `options`, `default` (a list for `multi`), `selected_row`, `required`, `text` (`select` and `multi` accept typed text too), `buttons`, `actions` (`["Edit", {"label": "Delete", "key": "Alt+d"}]`; an action ends the menu with its exit code and the answers so far)
    - options: strings like items (`label<TAB>value`, row options too), `{"label", "value", "icon", "description", "meta", "active", "urgent", "nonselectable", "permanent"}`, or `{"header": "Title"}`
    - `"form": true` shows every question on one page, like settings, with `"prompt"`, `"message"` and `"submit"` (the button, default `Done`). Only `select`, `multi` and `confirm` questions: they are buttons, check boxes and Yes/No.
    - answers: a string, a list of strings for `multi`, a number for `number`, `true`/`false` for `confirm`
  - while a menu is open, the other plugins don't run. It works even if `plugins` in the config doesn't list it.

A form, with `--json`:

![Menu form](./docs/menu-plugin-form.png)

```sh
vonalc menu --json <<'EOF'
{"form": true, "prompt": "Screenshot", "message": "How should the screenshot be taken?", "submit": "Take it",
 "questions": [
  {"id": "area", "prompt": "Area", "options": ["Screen", "Window", "Region"], "default": "Window"},
  {"id": "delay", "prompt": "Delay", "options": ["None\t0", "3 s\t3", "10 s\t10"], "default": "0"},
  {"id": "show", "prompt": "Include", "type": "multi", "options": ["Pointer", "Shadow", "Border"], "default": ["Shadow"]},
  {"id": "copy", "prompt": "Copy it", "type": "confirm", "default": true}]}
EOF
```
Taken as it starts, it prints `{"area":"Window","delay":"0","show":["Shadow"],"copy":true}`

## plugin_host

Plugins from anyone, in any language which builds a WebAssembly component (Rust, JavaScript or
TypeScript, Python, Go, ...). The interface is typed, in [wit/vonal.wit](./wit/vonal.wit): plugins
build their UI with vonal's own rows, icons, section titles, buttons and setting controls, a
text field, images and a canvas to draw on, they can have a `vonalc` command, and they run in a
sandbox.

  - install: put `<name>.wasm` into `~/.config/vonal/plugins/` (or `$XDG_CONFIG_HOME/vonal/plugins/`,
    or a directory of `$XDG_CONFIG_DIRS`, like `/etc/xdg/vonal/plugins/`)
  - enable: add its name to `plugins` in the config, where it should be in the order, e.g.
    `plugins = ["plot", "math_plugin", "pass_plugin", "launcher_plugin"]`. Plugins which aren't
    listed don't run.
  - its settings are in the section of its name, e.g. `[plot]`
  - it can only reach its own data directory. What else it may do is up to you, in
    `[plugin_host.<name>]`: `spawn` (programs it may run), `network`, `read_dirs`, `write_dirs`
  - a command: `vonalc <name> [args…]`, which answers with output and an exit code, like
    `vonalc menu`. It can read stdin, and wait for the user in the window.
  - examples: [`plot`](./examples/plugins/plot-rust) (Rust): `plot sin(x) * x` draws the function,
    which can be moved and zoomed, and `vonalc plot 'x^2' 1 2 3` prints values;
    [`color`](./examples/plugins/color-ts) (TypeScript): `color teal`
    is a color picker, and `vonalc color --format rgb teal` converts colors
  - write your own: [docs/plugins.md](./docs/plugins.md)


# CLI

Synopsis: `vonalc commandA arg1 arg2 commandB arg1 ...`

- `restart`: restarts the vonal daemon
- `show`: show the window where the user is: on the focused monitor, also when it's open on another monitor or workspace
- `hide`: hide the window
- `toggle`: hide the window if it's open on the focused monitor, otherwise `show` it
- `set_query "something"`: writes the word "something" to the searchbar.
- `<plugin command> [ARG ...]`: a command of a plugin, e.g. `menu`, see [menu_plugin](#menu_plugin), or of a WebAssembly plugin, see [plugin_host](#plugin_host). It takes every argument after it, so it can only be the first command.

# Configuration

The configuration file is created on the fly to `~/.config/vonal/config.toml`.
You can see every existing config options, there. Changes are applied when the file is saved, no restart is needed.

`plugins` lists the plugins to run, in order: the first one that takes a query stops the ones after it.
The default is `["menu_plugin", "math_plugin", "pass_plugin", "launcher_plugin"]`. WebAssembly plugins are added by their name, see [plugin_host](#plugin_host).

Warning: On update you have to manually enable new plugins, by adding them to `plugins`.
Plugins with a `vonalc` command (like `menu`) get their commands even when they are not listed.

# Contribution

Please let me know if you would like to use it. It would motivate me to work on the project.
Open any issues about new ideas. Tell me what plugins would you want to see.

Develop your own plugins, it's easy!
I put serious effort to make plugins both unlimited and simple.
In any language with the [plugin_host](./docs/plugins.md), or in Rust as below.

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

Then register it in `compiled_plugins()` in `src/vonal_daemon/plugins/mod.rs`, behind a cargo feature like the others,
and add its name to `plugins` in the config. The `Plugin` trait there also has `configure` for config options,
`command_name` and `run_command` for a `vonalc` command, and `is_modal` to run alone, like the menu.
Rows that can be picked with the keyboard are made with `List` and `ListUi::row`, and the shared
controls, icons and section titles are in `theme/list`.
