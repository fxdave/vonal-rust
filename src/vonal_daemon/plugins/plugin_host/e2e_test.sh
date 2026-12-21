#!/usr/bin/env bash
# End-to-end test of the plugin host on a headless sway, so no real session is touched.
#
#   nix-shell --run 'cargo build --release'
#   nix-shell --run src/vonal_daemon/plugins/plugin_host/e2e_test.sh [path/to/bin/dir]
#
# It runs its own sway and vonal with a throwaway HOME and XDG_RUNTIME_DIR, with the example
# plugins and a slow, a crashing and a prefixless test plugin. It prints PASS/FAIL lines and
# leaves screenshots in the printed directory, to see that the rows are drawn.
# Needs nix for sway, wtype, wl-clipboard, grim, jq and python3.
# nix-shell sets a long TMPDIR, which is too long for the sockets; set a short one if needed:
#   nix-shell --run "TMPDIR=/tmp src/vonal_daemon/plugins/plugin_host/e2e_test.sh"
set -u

repo=$(cd "$(dirname "$0")/../../../.." && pwd)
bin=${1:-$repo/target/release}
out=$(mktemp -d)
failures=0

P() { nix build --no-link --print-out-paths "nixpkgs#$1" 2>/dev/null | head -1; }
SWAY=$(P sway)/bin WTYPE=$(P wtype)/bin/wtype GRIM=$(P grim)/bin/grim
export PATH=$(P wl-clipboard)/bin:$(P python3)/bin:$(P jq.bin)/bin:$PATH
export LD_LIBRARY_PATH=/run/opengl-driver/lib:${LD_LIBRARY_PATH:-}
export HOME=$out/home XDG_RUNTIME_DIR=$out/run
export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
unset DISPLAY WAYLAND_DISPLAY SWAYSOCK
plugins=$HOME/.config/vonal/plugins
mkdir -p "$HOME/.config/sway" "$plugins" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

check() { # name, command...
    local name=$1; shift
    if "$@"; then echo "PASS $name"; else echo "FAIL $name"; failures=$((failures + 1)); fi
}
shot() { sleep "${2:-1}"; "$GRIM" "$out/$1.png"; }
query() { "$bin/vonalc" set_query "$1"; }

# --- plugins
ln -s "$repo/examples/plugins/bookmarks.sh" "$repo/examples/plugins/todo.py" "$plugins/"
cat >"$plugins/slow.sh" <<'EOF'
#!/usr/bin/env bash
echo '{"type":"hello","protocol":1,"prefix":"slow "}'
while IFS= read -r line; do
  [ "$(jq -r .type <<<"$line")" = query ] || continue
  sleep 3
  jq -c '{type:"rows",id:.id,rows:[{label:("slow answer for " + .query)}]}' <<<"$line"
done
EOF
cat >"$plugins/crash.sh" <<'EOF'
#!/usr/bin/env bash
echo '{"type":"hello","protocol":1,"prefix":"crash "}'
read -r init; read -r query
echo "crash.sh: failing on purpose" >&2
echo '{"broken json'
exit 7
EOF
cat >"$plugins/hashtag.sh" <<'EOF'
#!/usr/bin/env bash
# no prefix: claims only the queries that start with #
echo '{"type":"hello","protocol":1}'
while IFS= read -r line; do
  [ "$(jq -r .type <<<"$line")" = query ] || continue
  echo "query: $(jq -r .full_query <<<"$line")" >&2
  case $(jq -r .query <<<"$line") in
    '#'*) jq -c '{type:"rows",id:.id,rows:[{label:("tag " + .query)}]}' <<<"$line" ;;
    *) jq -c '{type:"rows",id:.id,break:false}' <<<"$line" ;;
  esac
done
EOF
chmod +x "$plugins"/*.sh

# --- session
cat >"$HOME/.config/sway/config" <<EOF
output HEADLESS-1 resolution 1280x720
for_window [app_id="vonal"] floating enable
xwayland disable
EOF
"$SWAY/sway" -c "$HOME/.config/sway/config" >"$out/sway.log" 2>&1 &
sway_pid=$!
sleep 2
export SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock)
export WAYLAND_DISPLAY=$(ls "$XDG_RUNTIME_DIR" | grep '^wayland-[0-9]*$' | head -1)
# headless sway has no keyboard, a virtual one stays while this waits
"$WTYPE" -s 600000 &
keyboard_pid=$!
sleep 0.5
(cd "$out" && exec "$bin/vonal" >"$out/vonal.log" 2>&1) &
vonal_pid=$!
sleep 2
"$bin/vonalc" show
sleep 1.5
vonal_children=$(ps -o pid= --ppid "$vonal_pid" | tr '\n' ' ')
is_visible() { [ "$("$SWAY/swaymsg" -t get_tree | jq '[.. | objects | select(.app_id? == "vonal")] | length')" != 0 ]; }
is_hidden() { ! is_visible; }

# --- bash plugin: rows, copy with a "do" action, set_query from the script
query "bm rust"; shot 1-bookmarks
"$WTYPE" -k Right; sleep 0.3; "$WTYPE" -k Return; sleep 1
check "copy action copies" [ "$(timeout 2 wl-paste -n)" = "https://doc.rust-lang.org/std/" ]
check "copy action hides the window" is_hidden
"$bin/vonalc" show; sleep 1
query "bm vo"; sleep 1
"$WTYPE" -k Right; sleep 0.2; "$WTYPE" -k Right; sleep 0.2; "$WTYPE" -k Return
shot 2-set-query-bm-vonal 1.5

# --- python plugin, typed with the keyboard
query ""; sleep 0.5
"$WTYPE" "todo buy milk"; shot 3-todo-typed 1.5
"$WTYPE" -k Return; shot 4-todo-added 1.5
check "todo is added" grep -q '"buy milk"' "$HOME/.local/share/vonal/todo.json"

# --- crash, slow and prefixless plugins
query "crash now"; shot 5-crash 1.5
check "crash is reported" grep -q "crash.sh: failing on purpose" "$out/vonal.log"
query "slow one"; shot 6-slow-loading 0.6
started=$(date +%s%N); query "bm jq"; took=$((($(date +%s%N) - started) / 1000000))
check "vonal answers while a plugin is slow (${took} ms)" [ "$took" -lt 500 ]
shot 7-bookmarks-while-slow 0.5
query "slow two"; shot 8-slow-answered 6.5
query "#vonal"; shot 9-hashtag 1.2
query "zzz"; shot 10-hashtag-passes-to-launcher 1.2
check "prefixless plugin gets every query" grep -q "query: zzz" "$out/vonal.log"
query "crash again"; sleep 1.5
check "crashed plugin is restarted" grep -q "plugin crash: restarting" "$out/vonal.log"

# --- config: defaults are written, a changed prefix is used
config=$HOME/.config/vonal/config.toml
check "defaults are written to the config" grep -q '^max_items = 20' "$config"
# in place, the config watcher follows the file
edited=$(sed 's|^prefix = "bm "|prefix = "b "|' "$config"); printf '%s\n' "$edited" >"$config"
sleep 1
query "b rust"; shot 11-new-prefix 1.2

# --- quitting stops the plugins
check "plugins are running" [ -n "$vonal_children" ]
kill "$vonal_pid"; sleep 1.5
alive=""
for pid in $vonal_children; do kill -0 "$pid" 2>/dev/null && alive="$alive $pid"; done
check "plugins are stopped with vonal" [ -z "$alive" ]

kill "$keyboard_pid" "$sway_pid" 2>/dev/null
wait 2>/dev/null
echo "screenshots and logs: $out"
exit $((failures > 0))
