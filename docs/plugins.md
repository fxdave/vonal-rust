# Plugins

vonal runs plugins that are [WebAssembly components](https://component-model.bytecodealliance.org/).
A plugin can be written in any language that builds a component: Rust, JavaScript or TypeScript, Python, Go, C and others.
Its interface to vonal is typed and lives in one file, [`wit/vonal.wit`](../wit/vonal.wit).
Your language's tools generate the bindings from that file.

A plugin builds its part of the window the same way vonal's own plugins do. It can use:

- rows that the keyboard moves between, with buttons
- vonal's setting controls
- text, text fields and images
- a canvas to draw on, which reports the mouse
- a `vonalc` command, which scripts can run, like `vonalc menu`

A plugin runs in a sandbox. It can't reach anything you didn't give it.

vonal is built with plugin support by default. The Cargo feature is `plugin_host`.

## Install and enable

1. Put the plugin's file, `<name>.wasm`, into a `vonal/plugins` directory inside a config directory. vonal looks in these places, and the first file it finds wins:
   - `$XDG_CONFIG_HOME/vonal/plugins/`, or `~/.config/vonal/plugins/` when `$XDG_CONFIG_HOME` isn't set
   - each directory of `$XDG_CONFIG_DIRS`, followed by `/vonal/plugins/`. When `$XDG_CONFIG_DIRS` isn't set, that's `/etc/xdg/vonal/plugins/`, which suits plugins installed for every user.
2. Add the name to `plugins` in `~/.config/vonal/config.toml`. The order of that list is the order in which the plugins are asked. The first plugin that recognizes the query can stop the ones after it.

   ```toml
   plugins = ["plot", "color", "math_plugin", "pass_plugin", "launcher_plugin"]
   ```

vonal doesn't run a plugin until its name is in `plugins`. A file that is only sitting in a plugin directory does nothing.

If a name in `plugins` matches no compiled-in plugin and no `.wasm` file, vonal shows a config error. The error lists the plugins it found. The plugins that run keep running, with their state, until the list is fixed; when vonal starts with such a list, the plugins it knows start, so e.g. `vonalc menu` still works.

Every save of the config is picked up:
- a plugin that stays in the list keeps running, with its state
- a plugin whose `.wasm` file changed is loaded again
- a plugin that stopped is started again

A name may contain letters, digits, `_` and `-`. It can't be the name of one of vonal's own config entries, such as `window` or `plugins`.

### A plugin's settings

A plugin's settings live in the config section named after it. For example, `plot.wasm` uses `[plot]`.

When vonal starts, the plugin writes its settings into that section with their default values, so you can see what you can change:

```toml
[plot]
prefix = "plot "
height = 320.0
```

## What a plugin may do

By default, a plugin can do these things:

- build its UI, and read and change the query
- copy text to the clipboard
- open `http`, `https` and `mailto` links in your browser
- hide and show the window
- read and write files in its own data directory. Inside the sandbox that directory is `/data`; on your disk it is `$XDG_DATA_HOME/vonal/plugins/<name>/`, or `~/.local/share/vonal/plugins/<name>/` when `$XDG_DATA_HOME` isn't set.

Anything else needs your permission, in `[plugin_host.<name>]`. vonal writes this section the first time a plugin runs, with nothing allowed:

```toml
[plugin_host.notes]
# programs it may start, "*" for any
spawn = ["xdg-open", "git"]
# TCP and UDP sockets and name lookups
network = false
# directories it may read; it sees them at the same path
read_dirs = ["~/Documents/notes"]
# directories it may read and write
write_dirs = []
```

If a plugin tries something you didn't allow, it gets an error. The error explains what you can add to allow it. Changing these settings reloads the plugin.

### When a plugin breaks

A plugin can't take vonal down. If it crashes, panics, or runs too long, vonal stops that plugin and shows the reason where its results would be. Any lines it printed to stderr are shown too. The other plugins keep working, and saving the config starts the stopped plugin again.

These are the limits:

| | limit |
|---|---|
| loading, including its start-up code | 10 s |
| `configure` | 5 s |
| a frame (`search`) | 250 ms |
| a command (`run`, `window-hidden`) | 1 s, 250 ms |
| memory | 512 MiB |
| pixels in its images | 64 Mi |

What a plugin prints is shown on vonal's own stdout and stderr, prefixed with the plugin's name, e.g. `[plot] …`.

## The API

[`wit/vonal.wit`](../wit/vonal.wit) is the full interface, with a comment on every function. Its package is `vonal:plugin@0.1.0`. A plugin is a component of the world `vonal-plugin`, or of `vonal-command-plugin` when it has a [`vonalc` command](#a-vonalc-command).

The plugin exports `plugin`, which has two functions:

- `configure() -> result<_, string>`: reads the settings. vonal calls it when it starts and on every save of the config. An error it returns is shown as a config error.
- `search()`: builds the plugin's part of the window. It's called in every frame while the search bar isn't empty, unless a plugin before it stopped the flow. While the plugin is modal, it's called in every frame even when the search bar is empty.

`search` works in *immediate mode*, like egui, which vonal is built on. Each frame, the plugin describes its whole UI again. Each button returns whether it was clicked, or whether Enter was pressed on it, in this frame.

The plugin imports these interfaces:

- `query`
  - get and set the typed text
  - `break-flow`: stop the plugins after this one, for a query that is this plugin's
  - `set-placeholder`
  - `mask`: hide the typed text, e.g. for a password
  - `move-cursor-to-end`
  - `set-error`: show an error in the plugin's place
- `ui`
  - layout:
    - `row`: a row the keyboard can focus. Each button in it is a column.
    - `passive-row`: a row the keyboard skips
    - `end-row`
    - `space`, `separator`, `section-title`, `label`, `styled-label`
  - the look of vonal's own results, the same as the launcher's and the menu's:
    - `icon(names)`: an icon of the icon theme at the start of a row, like `folder` or `firefox`, with fallbacks: `folder-music,folder`. Paths aren't shown, since a plugin can't read your files.
    - `hint`: dim text after an item
    - `emphasis`: `normal`, `active` (blue) or `urgent` (red)
  - buttons:
    - `item(title, description, emphasis)`: a result
    - `check-item(title, checked, emphasis)`: a result with a check box
    - `primary-action`, `secondary-action`, `accent-action`, `choice`, `filled-action`
  - setting controls:
    - `setting-label`
    - `select`: one option of a few
    - `segmented`: any number of options
    - `toggles`
  - `text-input`: a text field, which takes the keyboard while it's focused
  - `image`: a resource, made from PNG bytes or RGBA pixels, and shown with `show-image`
  - `canvas(width, height)`: an area that reports the pointer: hover, click, double click, right click, drag and its delta, scroll and zoom. `draw` then draws shapes on it: lines, paths, rectangles, circles and text.
- `host`
  - `copy`
  - `open-url`
  - `hide-window`, `show-window`
  - `set-modal`: while it's on, only this plugin runs, even with an empty search bar
  - `repaint-after`: for animations and clocks
  - `spawn`: start a program and don't wait for it
  - `run`: start a program, give it input, and collect its output in the background. The window is drawn again when the program finishes.
- `config`
  - `get-or-create(key, default)`: get a typed setting from the plugin's section. If it's missing, its default is written there.
  - `get`

A plugin can also use the standard WASI interfaces (`wasi:cli`, `wasi:filesystem`, `wasi:clocks`, `wasi:random`, `wasi:sockets`) within its sandbox. `wasi:http` isn't provided. A plugin that needs HTTP can be given `network` and use sockets.

### A `vonalc` command

A plugin can have a command, like vonal's own menu has `vonalc menu`. Scripts run it as `vonalc <name> [args…]`, and `vonalc` prints what the plugin answers and exits with its exit code. The plugin is a component of the world `vonal-command-plugin`, which adds an export and an import to `vonal-plugin`.

It exports `command`:

- `name() -> string`: the command, usually the plugin's name. vonal asks for it when it loads the plugin.
- `run(args, stdin)`: runs `vonalc <name> args…`. The plugin can answer right away, or later, e.g. when the user clicked something in the window. It can read and set the query, and `host.show-window` brings the window to the user.
- `window-hidden()`: the window was hidden, e.g. by Escape. A plugin that waits for the user answers here that it was cancelled.

It imports `client`, the `vonalc` that waits:

- `reply(output)`: `stdout`, `stderr` and `exit-code`. Only the first reply counts.
- `ask-for-stdin()`: `stdin` is none at first, because the input of a script may never end. With this answer, `vonalc` reads its stdin and runs the command again with it.
- `waiting()`: whether `vonalc` still waits. It doesn't when it was stopped, e.g. with Ctrl+C.

A command that isn't answered is cancelled, with exit code `1`, when the plugin gets a new command, stops, or is loaded again. A plugin that stopped answers with its error and exit code `2`.

The command works while the plugin is in `plugins`. Its name can't be one of vonal's own commands (`show`, `hide`, `toggle`, `set_query`, `restart`, `completions`), have spaces or start with `-`, and the commands of vonal's own plugins, like `menu`, stay theirs.

Its arguments can be completed in the shell (`vonalc completions`): a component of the world `vonal-completing-plugin` also exports `completion`, with `complete(args) -> list<tuple<string, string>>`, the candidates for the last argument, each with a description, which can be empty. It's optional: a plugin without it works as before.

The examples have commands:

```sh
vonalc plot 'x^2' 1 2 3                  # prints 1, 4 and 9, a line each
printf '0.5\n4\n' | vonalc plot 'x^2' -  # the x values from stdin
vonalc plot 'sin(x)'                     # shows the plot, prints the point the user clicks: x<TAB>y
vonalc color --format rgb teal           # prints rgb(0, 128, 128)
vonalc color                             # shows the picker, prints the color the user copies
```

## Building a plugin

The examples are complete plugins. Both of them build and run in vonal.

| example | language | what it is |
|---|---|---|
| [`plot-rust`](../examples/plugins/plot-rust) | Rust | `plot sin(x) * x` plots functions. You can drag to move, scroll to zoom, double-click to reset, and click to pin a point and copy it. `vonalc plot` prints values, or the point the user clicks. |
| [`color-ts`](../examples/plugins/color-ts) | TypeScript | `color #3a8fd1` is a color picker. You pick on the canvas, choose a format, and copy the color. Named colors are listed as results with icons under a section title. `vonalc color` converts colors, or prints the one the user copies. |

### Rust

You need a Rust toolchain with the `wasm32-wasip2` target, and the `wit-bindgen` crate:

```sh
rustup target add wasm32-wasip2
```

`Cargo.toml`:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "0.64"
```

`src/lib.rs`:

```rust
wit_bindgen::generate!({ path: "path/to/vonal/wit", world: "vonal-plugin" });

use vonal::plugin::{host, query, ui};

struct Hello;

impl exports::vonal::plugin::plugin::Guest for Hello {
    fn configure() -> Result<(), String> {
        Ok(())
    }

    fn search() {
        let Some(name) = query::get().strip_prefix("hello ").map(str::to_string) else {
            return;
        };
        query::break_flow();
        ui::row();
        if ui::primary_action(&format!("Copy \"Hello, {name}!\"")) {
            host::copy(&format!("Hello, {name}!"));
            host::hide_window();
        }
    }
}

export!(Hello);
```

To build and install it:

```sh
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/hello.wasm ~/.config/vonal/plugins/
```

Then add `"hello"` to `plugins`.

The plot example builds to about 180 KB with `opt-level = "s"`, `lto = true` and `strip = true`. To build it in vonal's repository with nix:

```sh
cd examples/plugins/plot-rust
nix shell nixpkgs#rustup nixpkgs#gcc -c sh -c \
  'rustup toolchain install stable --target wasm32-wasip2 && cargo build --release --target wasm32-wasip2'
```

### JavaScript and TypeScript

[jco](https://github.com/bytecodealliance/jco) and componentize-js turn a JavaScript or TypeScript module into a component. They come from npm, so all you need is Node.js.

In [`examples/plugins/color-ts`](../examples/plugins/color-ts), the build is:

```sh
cd examples/plugins/color-ts
npm install
npm run build        # gives color.wasm
cp color.wasm ~/.config/vonal/plugins/
```

With nix, run it as `nix shell nixpkgs#nodejs -c sh -c 'npm install && npm run build'`.

`npm run build` runs three steps:

1. `jco guest-types ../../../wit --world-name vonal-command-plugin -o types` writes TypeScript declarations for every WIT interface.
2. `tsc --noEmit` type-checks the plugin against those declarations.
3. `jco componentize src/color.ts --wit ../../../wit --world-name vonal-command-plugin --disable http fetch-event -o color.wasm` bundles the module and builds the component.

The imports are ES modules named after the WIT interfaces. The export `plugin` must match the `plugin` interface:

```ts
import * as query from "vonal:plugin/query@0.1.0";
import * as ui from "vonal:plugin/ui@0.1.0";
import type * as Plugin from "vonal:plugin/plugin@0.1.0";

export const plugin: typeof Plugin = {
  configure() {},
  search() {
    if (!query.get().startsWith("hello ")) return;
    ui.row();
    ui.label("Hello from TypeScript");
  },
};
```

WIT names are converted to camelCase: `break-flow` becomes `query.breakFlow()`, `canvas-input.drag-delta` becomes `input.dragDelta`.

- An `option<T>` is `T | undefined`.
- A `variant` is `{ tag, val }`.
- An `enum` is a string.
- An imported function that returns a `result` throws its error (see [jco's type mapping](https://bytecodealliance.github.io/jco/wit-type-representations.html)). In `config.getOrCreate`, that error is already a message for the user.

By default, componentize-js embeds the StarlingMonkey JavaScript engine, and the component is about 11.6 MB. vonal compiles a plugin when it loads it, which for a file this size takes a moment when vonal starts. `--backend qjs` embeds QuickJS instead, which gives a 1.5 MB component.

### Python and other languages

- Python: [componentize-py](https://github.com/bytecodealliance/componentize-py) builds a component from a Python module and a WIT world, with `componentize-py -d wit -w vonal-plugin componentize app -o app.wasm`. It isn't packaged in nixpkgs, but it installs with `pip install componentize-py`. It hasn't been tried with vonal yet.
- Go, C, C# and others: see the [component model guide](https://component-model.bytecodealliance.org/language-support.html). The WIT world is the same for every language.

To check what a built plugin imports and exports, run `wasm-tools component wit plugin.wasm`.
