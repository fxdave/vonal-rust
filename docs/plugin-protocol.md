# Writing a vonal plugin in any language

The `plugin_host` plugin runs your program and talks with it over stdin and stdout.
Every message is one JSON object on one line (JSON Lines). Anything that can read and
write lines works: bash with `jq`, python, node, a compiled program...

Working examples: [`examples/plugins/bookmarks.sh`](../examples/plugins/bookmarks.sh) (bash + jq)
and [`examples/plugins/todo.py`](../examples/plugins/todo.py) (python, stdlib only).

## Installing a plugin

Put an executable file into `~/.config/vonal/plugins/` (`chmod +x`, with a `#!` line).
Its name is the file name without the extension, `todo.py` is `todo`.
vonal starts it the first time the window is drawn.

Or list it in the config, with the program and its arguments. It's not run by a shell.

```toml
[plugin_host]
directory = "~/.config/vonal/plugins"    # executables here are plugins
list_length = 10                         # rows on screen at once, the rest scrolls
disabled = ["todo"]                      # names to skip
plugins = [
    { name = "notes", command = ["python3", "/home/me/notes.py", "--verbose"] },
]
```

Configured plugins come first, then the ones in the directory by name. When two plugins
claim a query, the first one wins. `plugin_host` itself is one plugin in the main
`plugins = [...]` list, so it has to be there too (it's in the default list, before the
launcher; add `"plugin_host"` to an older config).

After you change a script, restart vonal (`vonalc restart`). A script is restarted
automatically when its command in the config changes.

## The conversation

```
script -> {"type":"hello","protocol":1,"prefix":"todo ","config":{"file":"~/todo.json"}}
vonal  -> {"type":"init","protocol":1,"name":"todo","config":{"file":"~/todo.json","prefix":"todo "}}
vonal  -> {"type":"query","id":1,"query":"milk","full_query":"todo milk"}
script -> {"type":"rows","id":1,"rows":[{"id":"new","label":"Add milk","actions":[{"id":"add","label":"Add"}]}]}
vonal  -> {"type":"action","action":"add","row":"new","query_id":1,"query":"milk","full_query":"todo milk"}
script -> {"type":"set_query","query":"todo "}
```

1. The script says `hello` first, without waiting for anything.
2. vonal answers with `init`, which has the config.
3. Then vonal sends a `query` every time the query changes, and an `action` when the user
   activates something. The script answers with `rows` and can send commands at any time.

Rules:

- One JSON object per line. Flush stdout after every line (`print(..., flush=True)` in python,
  `echo` in bash flushes already).
- stderr is for logging. It goes to vonal's log, and its last lines are shown when the
  script crashes.
- Exit when stdin is closed. That's how vonal stops a plugin when it quits.
- Unknown message types from vonal must be ignored, and unknown fields too, so a newer vonal
  can add things. vonal ignores unknown fields in your messages as well.
- The script never blocks vonal. Answer late if you have to; answers to old queries are dropped.

## vonal -> script

### `init`

```json
{"type": "init", "protocol": 1, "name": "todo", "config": {"prefix": "todo ", "file": "~/todo.json"}}
```

The answer to `hello`. `config` is the plugin's section of the config file, see [Config](#config).

### `config`

```json
{"type": "config", "config": {"prefix": "t ", "file": "~/todo.json"}}
```

The user has changed the plugin's config.

### `query`

```json
{"type": "query", "id": 4, "query": "milk", "full_query": "todo milk"}
```

The query has changed. `query` is without the prefix. `id` grows with every query, put it into
the `rows` you answer with. A plugin gets a query only when it starts with its prefix, and when
no plugin before it has claimed it. An empty search bar isn't sent.

### `action`

```json
{"type": "action", "action": "done", "row": "r1", "query_id": 4, "query": "milk", "full_query": "todo milk"}
```

The user has activated an action that has an `id`. `row` is the `id` of its row (or `null`).
The query fields are the current query.

## script -> vonal

### `hello`

```json
{"type": "hello", "protocol": 1, "prefix": "todo ", "config": {"file": "~/todo.json", "max_items": 20}}
```

- `protocol` (required): the version you wrote the plugin for, `1`. vonal refuses a newer one.
- `prefix`: the queries that start with this are yours. Default: `""`, every query.
- `config`: your settings with their defaults. vonal adds the missing ones to the config file.

### `rows`

```json
{"type": "rows", "id": 4, "rows": [
  {"label": "Todo", "style": "header"},
  {"id": "r1", "label": "Buy milk", "description": "since Monday", "actions": [
    {"id": "done", "label": "Done"},
    {"label": "Copy", "do": [{"type": "copy", "text": "Buy milk"}, {"type": "hide"}]}
  ]}
]}
```

The results of the query `id`. They replace the rows on the screen.

- `id`: the query they answer. Rows for an older query are dropped. Without `id` they are for
  the current query, so you can update the rows any time, e.g. after an action or when a
  background job finishes.
- `break` (default `true`): whether the plugin claims the query. `false` means "not mine",
  vonal goes on with the next plugins and shows nothing of yours. Use it in plugins
  without a prefix: `{"type": "rows", "id": 4, "break": false}`.

A row:

- `label`: the text.
- `description`: dim text after the label.
- `id`: sent back in `action`.
- `actions`: a row with actions can be selected with the arrow keys.
  The first action runs when the label is clicked or Enter is pressed on it.
  The others are buttons after the label (Right arrow, then Enter). Its own `label` is unused.
  A row without actions is plain text.
- `style`: for rows without actions: `normal`, `header`, `dim` or `error`.

An action:

- `label`: the text of the button.
- `id`: when it's set, vonal sends an `action` message.
- `do`: a list of [commands](#commands) that vonal runs itself, right away. You don't even need
  to handle `action` for things like copying.

How a plugin claims the query: one with a prefix claims every query that starts with it, until
it answers with `"break": false`. One without a prefix claims a query when it answers it with
rows; until the answer arrives, its last answer decides. While a plugin is slow (250 ms), vonal
shows "Loading..." over its last rows.

### `message`

```json
{"type": "message", "text": "Saved.", "error": false}
```

A line above the rows. It's removed when the user changes the query. `error: true` makes it red.

### Commands

These can be sent at any time, or put into the `do` of an action.

| Message | What it does |
| --- | --- |
| `{"type": "set_query", "query": "todo "}` | Replaces the text in the search bar. A new `query` follows. A `message` is kept for the new query. |
| `{"type": "show"}` | Shows the window. |
| `{"type": "hide"}` | Hides the window. |
| `{"type": "toggle"}` | Like `vonalc toggle`. |
| `{"type": "copy", "text": "..."}` | Copies to the clipboard (`wl-copy`, `xsel` or `xclip`). |
| `{"type": "run", "command": ["xdg-open", "https://..."]}` | Starts a program in the background. The first item is the program, the others are its arguments, no shell is involved. It keeps running when vonal or the plugin stops. |
| `{"type": "notify", "summary": "Done", "body": "optional"}` | A desktop notification with `notify-send`. |
| `{"type": "message", ...}` | See above. |

A command that fails, e.g. `run` with a missing program, shows its error as a `message`.

Programs that the script starts itself (not with `run`) are stopped with the script.

## Config

The plugin's settings are in the config file, under its name:

```toml
[plugin_host.settings.todo]
prefix = "todo "
file = "~/todo.json"
max_items = 20
```

When the script says `hello`, vonal adds its missing defaults there, with `prefix`. The user
can edit them; the values come in `init`, and in a `config` message when they change. `prefix`
is used by vonal too, so the user can change the prefix of any plugin.

JSON `null` can't be in a TOML file, so such defaults aren't saved.

## Errors and crashes

- Invalid JSON, or a message vonal doesn't know, is shown as an error `message`, and the plugin
  keeps running.
- When the script exits, its prefix shows why, with the last lines of its stderr. It's started
  again when the query changes, waiting 1, 2, 4... up to 30 seconds after crashes in a row.
  A plugin without a prefix doesn't show its error, so it doesn't hide the other plugins;
  look at vonal's log.

## Environment

The script gets `VONAL_PLUGIN_NAME` and `VONAL_PROTOCOL` in its environment.
Its working directory is vonal's.

## A minimal plugin

```bash
#!/usr/bin/env bash
# "hi bob" shows a row, Enter copies "Hello bob!"
echo '{"type":"hello","protocol":1,"prefix":"hi "}'
while IFS= read -r line; do
  [ "$(jq -r .type <<<"$line")" = query ] || continue
  jq -c '{type: "rows", id: .id, rows: [{
    label: "Hello \(.query)!",
    actions: [{do: [{type: "copy", text: "Hello \(.query)!"}, {type: "hide"}]}]
  }]}' <<<"$line"
done
```
