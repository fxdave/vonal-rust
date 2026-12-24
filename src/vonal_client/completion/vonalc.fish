function __vonalc_complete
    set -l current (commandline -ct)
    vonalc __complete (commandline -opc)[2..] "$current" 2>/dev/null
end
complete -c vonalc -f -a '(__vonalc_complete)'
