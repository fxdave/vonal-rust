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

A menu for scripts, like `dmenu` or `zenity`: `vonalc menu` asks the user in the window. It prints what was picked, one per line; `--output` is a template for anything else; `--output-fields-json` prints the form's fields.

```sh
ls | vonalc menu                                # the picked line
ls | vonalc menu --multi                        # the picked lines
name=$(vonalc menu --text --prompt 'Your name?')
vonalc menu --confirm 'Shut down?' && systemctl poweroff
```

Items are the arguments, or the lines of stdin, shown as they come. See `vonalc menu --help` for every option.

A richer menu is a [Jinja template](https://docs.rs/minijinja/latest/minijinja/syntax/index.html) of vonal's components, rendered again as the data comes. `--template TEXT`, or `--template @file.jinja`:

![Menu](./docs/menu-plugin.png)

```sh
ls ~ | vonalc menu --prompt Open --template '
<Text>Places and apps</Text>
<Heading>Home</Heading>
{% if loading %}<Text>Loading…</Text>{% endif %}
{% for name in lines %}
  <Row value="{{ name }}" icon="folder">{{ name }} <Button value="term {{ name }}" key="Alt+t">Terminal</Button></Row>
{% endfor %}
<Heading>Apps</Heading>
<Row value="firefox" icon="firefox" description="Web browser">Firefox</Row>'
```

`--data COMMAND` reads the data from a command (run with `sh -c`, where `vonalc` runs, with its environment) instead of stdin. If it has `VONAL_QUERY` in it, it runs again as you type, with the query in `$VONAL_QUERY`, and it filters the rows instead of vonal. If it fails, its stderr is shown. `<Row file>` shows a file with its icon:

```sh
vonalc menu --data 'find ~ -maxdepth 4 -iname "*$VONAL_QUERY*"' --template '{% for f in lines %}<Row file="{{ f }}"/>{% endfor %}'
```

The data is text lines, or JSON with `--json`:

```sh
vonalc menu --prompt Package --json --data '[ -z "$VONAL_QUERY" ] || nix search nixpkgs "$VONAL_QUERY" --json' --template '
{% if loading %}<Text>Searching…</Text>{% endif %}
{% for name, p in data | items %}<Row value="{{ p.pname }}" description="{{ p.description }}">{{ p.pname }} {{ p.version }}</Row>{% endfor %}'
```

A form, and its answers for the shell:

![Menu dialog](./docs/menu-plugin-form.png)

```sh
eval "$(vonalc menu --prompt Screenshot --template '
<Text>What to capture, and how</Text>
<Select name="area" label="Area" options="Screen,Window,Region" value="Window"/>
<Checkbox name="pointer" label="Show the pointer"/>
<Input name="file" label="File name" placeholder="shot.png"/>
<Input name="delay" label="Delay" type="number"/>
<Button value="take">Take it</Button> <Button value="cancel">Cancel</Button>' \
  --output 'picked={{ picked|shell }} area={{ area|shell }} file={{ file|shell }}')"
```
With `--output-fields-json` instead, it prints `{"area":"Region","pointer":true,"file":"my shot.png","delay":2.5,"picked":["take"]}`.

| Component | |
|---|---|
| `<Heading>Places</Heading>` | a section title |
| `<Text>…</Text>` | a message |
| `<Image src="…"/>` | a picture: a path, or an icon name |
| `<Row value icon description selected disabled active urgent>Label</Row>` | a row to pick, it prints its `value` (default: the label). `icon` is an icon name or a path. It may have `Button`s |
| `<Row file="/path"/>` | a file: its path is the value and the label (with `~`), its type the icon |
| `<Button value key="Alt+t">Terminal</Button>` | in a row, or in a row of buttons. Picking it prints its value. `key` works on the focused row |
| `<Select name label options="a,b,c" value multiple/>` | one of the options (a list of them with `multiple`) |
| `<Checkbox name label checked/>` | true or false |
| `<Input name label placeholder type="text\|password\|number" value/>` | typed text, or a number |

  - `true`/`false` attributes can be bare: `selected`. `{{ … }}` is escaped, so any text is safe in it. A mistake exits with `2` and tells where: `--template template line 3, column 3: unknown component <Rwo>, did you mean <Row>?`
  - the template's variables: `lines` (the lines of the data), with `--json` `items` (each value of JSON Lines) and `data` (the JSON document, an object's fields are variables too), and `loading` (true until the data has all come). Stdin is only read when the template uses the data.
  - `--output`'s variables: `picked` (the list of picked values), `fields`, and each field by its name. `|shell` quotes a value for `eval`, a list as words.
  - keys: typing filters, Enter picks, Escape cancels. With `--multi` Enter checks, Ctrl+Enter is done. In a form, Enter in a text field goes to the next row.
  - exit status: `0` answered, `1` cancelled or "no" to `--confirm`, `2` error
  - while a menu is open, the other plugins don't run. It works even if `plugins` in the config doesn't list it.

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

## Completion

`vonalc completions fish|bash|zsh` prints a completion script, which completes vonal's commands, and the commands and options of the plugins from the running daemon:

- fish: `vonalc completions fish > ~/.config/fish/completions/vonalc.fish`
- bash: `vonalc completions bash > ~/.local/share/bash-completion/completions/vonalc`
- zsh: `source <(vonalc completions zsh)` in `~/.zshrc`, after `compinit`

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
