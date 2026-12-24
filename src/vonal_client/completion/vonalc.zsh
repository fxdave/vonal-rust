_vonalc() {
    local -a candidates
    local line name about
    for line in "${(@f)$(vonalc __complete "${(@)words[2,CURRENT-1]}" "$words[CURRENT]" 2>/dev/null)}"; do
        [[ -z $line ]] && continue
        name=${line%%$'\t'*} about=${line#*$'\t'}
        [[ $about == $line ]] && about=
        candidates+=("${name//:/\\:}${about:+:$about}")
    done
    _describe vonalc candidates
}
compdef _vonalc vonalc
