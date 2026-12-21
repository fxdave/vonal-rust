#!/usr/bin/env python3
"""A vonal plugin in python (stdlib only): a todo list.

Try: "todo", "todo buy milk" then Enter to add it, then "todo" again.
The list is saved to the file in the config, see [plugin_host.settings.todo].
"""
import json
import os
import sys


def send(message):
    """Messages are single lines of JSON. Flushing matters, or vonal waits for nothing."""
    print(json.dumps(message), flush=True)


def log(text):
    """stderr goes to vonal's log, and its last lines are shown when the plugin crashes."""
    print(text, file=sys.stderr, flush=True)


config = {}
query = ""


def todo_file():
    return os.path.expanduser(config.get("file", "~/.local/share/vonal/todo.json"))


def load():
    try:
        with open(todo_file()) as file:
            return json.load(file)
    except FileNotFoundError:
        return []


def save(todos):
    os.makedirs(os.path.dirname(todo_file()), exist_ok=True)
    with open(todo_file(), "w") as file:
        json.dump(todos, file)


def rows(query_id=None):
    """The rows for the current query. Without an id they replace the rows on screen."""
    todos = load()
    text = query.strip()
    result = []
    if text:
        result.append({
            "id": "new",
            "label": f'Add "{text}"',
            "actions": [{"id": "add", "label": "Add"}],
        })
    matching = [(i, t) for i, t in enumerate(todos) if text.lower() in t["text"].lower()]
    result.append({"label": f"Todo ({len(matching)} of {len(todos)})", "style": "header"})
    for index, todo in matching[: config.get("max_items", 20)]:
        done = todo["done"]
        result.append({
            "id": str(index),
            "label": ("[x] " if done else "[ ] ") + todo["text"],
            "actions": [
                # the first action runs on Enter or when the label is clicked
                {"id": "toggle", "label": "Toggle"},
                {"label": "Copy", "do": [{"type": "copy", "text": todo["text"]}]},
                {"id": "delete", "label": "Delete"},
            ],
        })
    message = {"type": "rows", "rows": result}
    if query_id is not None:
        message["id"] = query_id
    send(message)


def on_action(message):
    global query
    todos = load()
    action, row = message["action"], message["row"]
    if action == "add":
        todos.append({"text": message["query"].strip(), "done": False})
        save(todos)
        send({"type": "message", "text": "Added."})
        # empty the search bar but keep the prefix, a new query comes with the new rows
        send({"type": "set_query", "query": config.get("prefix", "")})
        return
    index = int(row)
    if action == "toggle":
        todos[index]["done"] = not todos[index]["done"]
    elif action == "delete":
        removed = todos.pop(index)
        send({"type": "message", "text": f'Deleted "{removed["text"]}".'})
    save(todos)
    rows()


send({
    "type": "hello",
    "protocol": 1,
    "prefix": "todo ",
    # written to the config file by vonal, the user's values come back in "init"
    "config": {"file": "~/.local/share/vonal/todo.json", "max_items": 20},
})

# The loop ends when vonal closes stdin, e.g. when it quits
for line in sys.stdin:
    message = json.loads(line)
    kind = message["type"]
    if kind in ("init", "config"):
        config = message["config"]
        log(f"config: {config}")
    elif kind == "query":
        query = message["query"]
        rows(message["id"])
    elif kind == "action":
        on_action(message)
