_vonalc() {
    local line=${COMP_LINE:0:COMP_POINT} words current candidate
    read -ra words <<< "$line"
    if [[ $line == *[[:space:]] ]]; then current=; else current=${words[-1]}; unset 'words[-1]'; fi
    # readline replaces the part after the last = or :
    local before=${current%"${current##*[=:]}"}
    COMPREPLY=()
    while IFS= read -r candidate; do
        candidate=${candidate%%$'\t'*}
        [[ $candidate == */ ]] && compopt -o nospace
        COMPREPLY+=("${candidate#"$before"}")
    done < <(vonalc __complete "${words[@]:1}" "$current" 2>/dev/null)
}
complete -F _vonalc vonalc
