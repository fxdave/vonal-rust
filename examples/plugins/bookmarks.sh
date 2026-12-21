#!/usr/bin/env bash
# A vonal plugin in bash: search your bookmarks, open or copy them.
# Needs bash and jq. Try: "bm", "bm rust".
# The bookmarks are in vonal's config, under [plugin_host.settings.bookmarks.bookmarks].
set -u

# 1. Say hello: the protocol version, the default prefix and the config with defaults.
jq -cn '{
  type: "hello",
  protocol: 1,
  prefix: "bm ",
  config: {
    opener: "xdg-open",
    bookmarks: {
      "vonal": "https://github.com/fxdave/vonal-rust",
      "rust std": "https://doc.rust-lang.org/std/",
      "jq manual": "https://jqlang.github.io/jq/manual/"
    }
  }
}'

config='{}'

# Prints the rows of the bookmarks whose name or address contains the query
answer() {
  local id=$1 query=$2
  jq -cn --argjson id "$id" --arg query "$query" --argjson config "$config" '
    ($query | ascii_downcase | ltrimstr(" ")) as $q
    | [$config.bookmarks // {} | to_entries[]
       | select((.key + " " + .value) | ascii_downcase | contains($q))] as $found
    | {
        type: "rows",
        id: $id,
        rows: (
          [{label: "Bookmarks", style: "header"}]
          + if ($found | length) == 0 then [{label: "Nothing found", style: "dim"}] else [] end
          + [$found[] | {
              id: .key,
              label: .key,
              description: .value,
              actions: [
                # vonal runs these itself: no shell, the url is a single argument
                {label: "Open", do: [
                  {type: "run", command: [$config.opener, .value]},
                  {type: "hide"},
                  {type: "set_query", query: ""}
                ]},
                {label: "Copy", do: [{type: "copy", text: .value}, {type: "hide"}]},
                # the script gets this one as an "action" message
                {id: "only", label: "Only this"}
              ]
            }]
        )
      }'
}

# 2. Answer the messages of vonal, one JSON object per line.
# The loop ends when vonal closes stdin, e.g. when it quits.
while IFS= read -r line; do
  case $(jq -r .type <<<"$line") in
    init | config)
      config=$(jq -c .config <<<"$line")
      ;;
    query)
      answer "$(jq -r .id <<<"$line")" "$(jq -r .query <<<"$line")"
      ;;
    action)
      # "Only this": put the name of the bookmark into the search bar
      prefix=$(jq -r '.prefix // "bm "' <<<"$config")
      jq -cn --arg query "$prefix$(jq -r .row <<<"$line")" '{type: "set_query", query: $query}'
      ;;
  esac
done
