//! Shell completion: `vonalc completions SHELL` prints a script, which runs
//! `vonalc __complete <words…>` for the candidates of the last word. vonal's
//! own commands are known here, the plugins' come from the daemon.

use std::{io::Write, net::Shutdown, os::unix::net::UnixStream, process::ExitCode, time::Duration};

use crate::common::{socket_path, Command, Commands, PluginReply, BUILT_IN_COMMANDS};

/// How long the daemon may take, a shell waits for it
const TIMEOUT: Duration = Duration::from_millis(300);

const COMMANDS: [(&str, &str); 6] = [
    ("show", "Show the window"),
    ("hide", "Hide the window"),
    ("toggle", "Show or hide the window"),
    ("set_query", "Set the search text"),
    ("restart", "Restart the daemon"),
    ("completions", "Print a shell completion script"),
];

const FISH: &str = r#"function __vonalc_complete
    set -l current (commandline -ct)
    vonalc __complete (commandline -opc)[2..] "$current" 2>/dev/null
end
complete -c vonalc -f -a '(__vonalc_complete)'
"#;

const BASH: &str = r#"_vonalc() {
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
"#;

const ZSH: &str = r#"_vonalc() {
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
"#;

pub fn print_script(shell: Option<&str>) -> ExitCode {
    let script = match shell {
        Some("fish") => FISH,
        Some("bash") => BASH,
        Some("zsh") => ZSH,
        _ => {
            eprintln!("Usage: vonalc completions fish|bash|zsh");
            return ExitCode::from(2);
        }
    };
    print!("{script}");
    ExitCode::SUCCESS
}

/// Prints the candidates of the last word, one per line, with a tab and
/// its description when it has one
pub fn run(words: &[String]) -> ExitCode {
    let current = words.last().map_or("", String::as_str);
    let mut printed = Vec::new();
    for (candidate, description) in candidates(words) {
        if !candidate.starts_with(current) || printed.contains(&candidate) {
            continue;
        }
        match description.is_empty() {
            true => println!("{candidate}"),
            false => println!("{candidate}\t{description}"),
        }
        printed.push(candidate);
    }
    ExitCode::SUCCESS
}

fn candidates(words: &[String]) -> Vec<(String, String)> {
    let own = || COMMANDS.iter().map(|(name, about)| (name.to_string(), about.to_string()));
    match words {
        [] | [_] => own().chain(ask(words)).collect(),
        [command, _] if command == "completions" => ["fish", "bash", "zsh"].map(|shell| (shell.into(), String::new())).into(),
        [command, ..] if BUILT_IN_COMMANDS.contains(&command.as_str()) => Vec::new(),
        [command, args @ ..] => crate::plugins::client_part(command).complete(args).unwrap_or_else(|| ask(words)),
    }
}

/// The daemon's candidates, none when it isn't running or doesn't answer in time
fn ask(words: &[String]) -> Vec<(String, String)> {
    let ask = || -> Option<Vec<(String, String)>> {
        let mut stream = UnixStream::connect(socket_path()).ok()?;
        stream.set_read_timeout(Some(TIMEOUT)).ok()?;
        stream.set_write_timeout(Some(TIMEOUT)).ok()?;
        let command = Commands(vec![Command::Complete { words: words.to_vec() }]);
        stream.write_all(&bincode::serialize(&command).ok()?).ok()?;
        stream.shutdown(Shutdown::Write).ok()?;
        match bincode::deserialize_from(&mut stream).ok()? {
            PluginReply::Completions(candidates) => Some(candidates),
            _ => None,
        }
    };
    ask().unwrap_or_default()
}

/// The files and directories which start with `path`, directories with a `/`
pub fn files(path: &str) -> Vec<String> {
    let (dir, name) = path.rsplit_once('/').map_or(("", path), |(dir, name)| (dir, name));
    let shown_dir = match dir {
        "" if path.starts_with('/') => "/".to_string(),
        "" => String::new(),
        dir => format!("{dir}/"),
    };
    let read_dir = match (shown_dir.as_str(), shown_dir.strip_prefix("~/"), std::env::var("HOME")) {
        ("", ..) => ".".to_string(),
        (_, Some(rest), Ok(home)) => format!("{home}/{rest}"),
        (dir, ..) => dir.to_string(),
    };
    let Ok(entries) = std::fs::read_dir(read_dir) else {
        return Vec::new();
    };
    let mut files: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let hidden = file.starts_with('.') && !name.starts_with('.');
            let slash = if entry.path().is_dir() { "/" } else { "" };
            (file.starts_with(name) && !hidden).then(|| format!("{shown_dir}{file}{slash}"))
        })
        .collect();
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn own_commands_without_the_daemon() {
        std::env::set_var("XDG_RUNTIME_DIR", "/nonexistent-vonal-test");
        let names: Vec<String> = candidates(&words(&["s"])).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["show", "hide", "toggle", "set_query", "restart", "completions"]);
        assert_eq!(candidates(&words(&["completions", ""])).len(), 3);
        assert!(candidates(&words(&["show", ""])).is_empty());
        // the menu's template files are completed here
        let dir = std::env::temp_dir().join(format!("vonalc-complete-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.jinja"), "").unwrap();
        std::fs::write(dir.join(".hidden"), "").unwrap();
        let path = dir.to_string_lossy();
        let files: Vec<String> = candidates(&words(&["menu", "--template", &format!("@{path}/")]))
            .into_iter()
            .map(|(file, _)| file)
            .collect();
        assert_eq!(files, [format!("@{path}/a.jinja"), format!("@{path}/sub/")]);
        let inline = candidates(&words(&["menu", &format!("--template=@{path}/a")]));
        assert_eq!(inline, [(format!("--template=@{path}/a.jinja"), String::new())]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
