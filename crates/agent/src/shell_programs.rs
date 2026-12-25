use crate::auto_shell::{name_of, SCRIPTS, SHELLS};
use crate::shell_paths::option_values;
use crate::shell_split::{part_of_name, Command};
use crate::shell_wraps::behind_waits;
use std::path::Path;

pub(crate) const PRELOAD_VARS: &[&str] = &[
    "BASH_ENV",
    "ENV",
    "NODE_OPTIONS",
    "RUBYOPT",
    "PERL5OPT",
    "PYTHONSTARTUP",
];

const RUNNERS: &[&str] = &["source", ".", "exec", "command", "env", "nohup"];
const PRELOADS: &[&str] = &[
    "--require",
    "--import",
    "--loader",
    "--experimental-loader",
    "--preload",
];
const CODE: &[&str] = &["eval", "print"];
const NO_CODE: &[&str] = &["test", "run", "help", "version"];
const FISH_CODE: &[&str] = &["command", "init-command"];

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Program {
    File(usize),
    Module(String),
    Text,
    Input,
    Nothing,
}

#[derive(Default)]
struct Takes {
    code: &'static str,
    values: &'static str,
    attached: &'static str,
    nothing: &'static str,
    longs: &'static [&'static str],
}

fn takes(name: &str) -> Takes {
    let none = Takes::default();
    match name {
        _ if name.starts_with("python") => Takes {
            code: "c",
            values: "WX",
            nothing: "hV",
            longs: &["check-hash-based-pycs"],
            ..none
        },
        "node" | "tsx" | "ts-node" | "bun" => Takes {
            code: "ep",
            values: if name == "ts-node" { "rPOICD" } else { "rC" },
            nothing: "hv",
            longs: &[
                "require",
                "import",
                "loader",
                "experimental-loader",
                "preload",
                "conditions",
                "input-type",
                "env-file",
                "tsconfig",
                "project",
                "cwd",
            ],
            ..none
        },
        "deno" => Takes {
            values: "cL",
            nothing: "hV",
            longs: &["config", "import-map", "lock", "cert", "location", "seed"],
            ..none
        },
        "ruby" => Takes {
            code: "e",
            values: "IrCXE",
            attached: "iFKx",
            nothing: "hv",
            ..none
        },
        "perl" => Takes {
            code: "eE",
            values: "I",
            attached: "iFMmxDV",
            nothing: "hv",
            ..none
        },
        "php" => Takes {
            code: "rBRE",
            values: "cdztS",
            nothing: "Simvh",
            ..none
        },
        "lua" => Takes {
            code: "e",
            values: "l",
            nothing: "v",
            ..none
        },
        "rscript" => Takes { code: "e", ..none },
        "env" => Takes {
            values: "uC",
            longs: &["unset", "chdir"],
            ..none
        },
        "fish" => Takes {
            code: "cC",
            values: "dofp",
            longs: &[
                "debug",
                "debug-output",
                "features",
                "profile",
                "profile-startup",
            ],
            ..none
        },
        _ if SHELLS.contains(&name) => Takes {
            code: "c",
            values: "oO",
            longs: &["rcfile", "init-file"],
            ..none
        },
        _ => none,
    }
}

fn power_shell(args: &[String]) -> Program {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let arg = arg.to_ascii_lowercase();
        at += 1;
        let starts = |all: &[&str]| all.iter().any(|flag| arg.starts_with(flag));
        if arg == "-" || !arg.starts_with('-') {
            return if arg == "-" {
                Program::Input
            } else {
                Program::File(at - 1)
            };
        }
        if starts(&["-f"]) {
            return Program::File(at);
        }
        if starts(&["-ex", "-ep", "-conf", "-w", "-ou", "-in", "-cu", "-se"]) {
            at += 1;
        } else if starts(&["-c", "-e"]) {
            return Program::Text;
        }
    }
    Program::Input
}

pub(crate) fn program(name: &str, args: &[String]) -> Program {
    match name {
        "osascript" => return Program::Text,
        "pwsh" => return power_shell(args),
        _ => {}
    }
    let takes = takes(name);
    let shell = SHELLS.contains(&name);
    let mut nothing = false;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        if arg == "--" || arg == "-" && shell {
            let more = args.len() > at;
            return if more {
                Program::File(at)
            } else {
                Program::Input
            };
        }
        if arg == "-" {
            return Program::Input;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let bare = !long.contains('=');
            let long = long.split('=').next().unwrap_or("");
            if CODE.contains(&long) || name == "fish" && FISH_CODE.contains(&long) {
                return Program::Text;
            }
            nothing |= NO_CODE.contains(&long);
            at += usize::from(bare && (long == "run" || takes.longs.contains(&long)));
            continue;
        }
        let letters = match arg.strip_prefix('-') {
            Some(letters) => letters,
            None if shell && arg.starts_with('+') => &arg[1..],
            None => match (name, arg.as_str()) {
                ("bun" | "deno", "run") | ("tsx", "watch") => continue,
                ("deno", "eval") => return Program::Text,
                ("env", _) if arg.contains('=') => continue,
                _ => return Program::File(at - 1),
            },
        };
        for (i, letter) in letters.char_indices() {
            let rest = &letters[i + letter.len_utf8()..];
            if letter == 'm' && name.starts_with("python") {
                let given = args.get(at).cloned().unwrap_or_default();
                return Program::Module(if rest.is_empty() { given } else { rest.into() });
            }
            if letter == 'f' && name == "php" && rest.is_empty() {
                return Program::File(at);
            }
            if takes.code.contains(letter) {
                return Program::Text;
            }
            nothing |= takes.nothing.contains(letter);
            if takes.values.contains(letter) {
                at += usize::from(rest.is_empty());
                break;
            }
            if takes.attached.contains(letter) {
                break;
            }
        }
    }
    if nothing {
        Program::Nothing
    } else {
        Program::Input
    }
}

fn module_files(module: &str) -> Vec<String> {
    let base = module.replace('.', "/");
    vec![
        format!("{base}.py"),
        format!("{base}/__main__.py"),
        format!("{base}/__init__.py"),
    ]
}

fn build_files(name: &str, args: &[String]) -> Vec<String> {
    let first = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str);
    match name {
        "make" | "gmake" | "bmake" => {
            let given = option_values(args, &['f'], &["--file", "--makefile"]);
            let names = if given.is_empty() {
                vec!["GNUmakefile".into(), "makefile".into(), "Makefile".into()]
            } else {
                given
            };
            match option_values(args, &['C'], &["--directory"]).pop() {
                Some(base) => names.into_iter().map(|n| format!("{base}/{n}")).collect(),
                None => names,
            }
        }
        "npm" | "npx" | "yarn" | "pnpm" | "bun" => vec!["package.json".into()],
        "cargo"
            if matches!(
                first,
                Some(
                    "build"
                        | "b"
                        | "test"
                        | "t"
                        | "run"
                        | "r"
                        | "check"
                        | "c"
                        | "clippy"
                        | "bench"
                        | "doc"
                        | "install"
                )
            ) =>
        {
            vec!["build.rs".into()]
        }
        "just" => {
            let given = option_values(args, &['f'], &["--justfile"]);
            if given.is_empty() {
                vec!["justfile".into(), "Justfile".into(), ".justfile".into()]
            } else {
                given
            }
        }
        "pytest" | "py.test" => vec!["conftest.py".into()],
        "rake" => vec!["Rakefile".into()],
        _ => Vec::new(),
    }
}

fn named_files(name: &str, args: &[String]) -> Vec<String> {
    let first = args.first().map(String::as_str);
    let ending = match name {
        "awk" | "gawk" | "mawk" | "sed" => return option_values(args, &['f'], &["--file"]),
        "cmake" => return option_values(args, &['P'], &[]),
        "go" if matches!(first, Some("run" | "test")) => ".go",
        "pytest" | "py.test" => ".py",
        "swift" => ".swift",
        "dart" => ".dart",
        "java" => ".java",
        _ => return Vec::new(),
    };
    args.iter()
        .filter_map(|arg| arg.split("::").next())
        .filter(|arg| !arg.starts_with('-') && arg.ends_with(ending))
        .map(str::to_string)
        .collect()
}

fn words_of(value: &str) -> Vec<String> {
    let words = value.split([' ', '\t', '\n']);
    words
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn perl_modules(options: &[String]) -> Vec<String> {
    let after = |flag: &'static str| {
        options
            .iter()
            .filter_map(move |word| word.strip_prefix(flag))
    };
    let roots: Vec<&str> = after("-I").filter(|root| !root.is_empty()).collect();
    let mut out = Vec::new();
    for module in after("-M").chain(after("-m")) {
        let module = module.trim_start_matches('-').split('=').next();
        let file = format!("{}.pm", module.unwrap_or("").replace("::", "/"));
        out.extend(roots.iter().map(|root| format!("{root}/{file}")));
        out.push(file);
    }
    out
}

pub(crate) fn may_load(name: &str, value: &str) -> bool {
    let value = value.replace(['"', '\\'], "");
    let own = format!("${name}");
    let unknown = value.match_indices('$').any(|(at, _)| {
        let rest = value[at..].strip_prefix(&own);
        rest.is_none_or(|rest| rest.starts_with(part_of_name))
    });
    let loader = |word: &String| {
        let flag = word.split('=').next().unwrap_or(word).replace('_', "-");
        flag.starts_with("-r") || PRELOADS.contains(&flag.as_str())
    };
    match name {
        "NODE_OPTIONS" => unknown || value.contains('/') || words_of(&value).iter().any(loader),
        "ENV" => unknown || value.contains(['/', '.', '~']),
        _ => true,
    }
}

fn preloaded(env: &[String]) -> Vec<(String, bool)> {
    let pathlike = |file: String| {
        let sure = file.contains(['/', '.']);
        (file, sure)
    };
    let mut out = Vec::new();
    for (name, value) in env.iter().filter_map(|set| set.split_once('=')) {
        if value.is_empty() || !PRELOAD_VARS.contains(&name) {
            continue;
        }
        let options = words_of(value);
        match name {
            "NODE_OPTIONS" => {
                let files = option_values(&options, &['r'], PRELOADS);
                out.extend(files.into_iter().map(pathlike));
            }
            "RUBYOPT" => {
                for file in option_values(&options, &['r'], &[]) {
                    out.push((format!("{file}.rb"), false));
                    out.push(pathlike(file));
                }
            }
            "PERL5OPT" => {
                out.extend(perl_modules(&options).into_iter().map(|file| (file, false)));
            }
            "ENV" => out.push((value.to_string(), false)),
            _ => out.push((value.to_string(), true)),
        }
    }
    out
}

fn tested(module: &str, args: &[String]) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    if !matches!(module, "pytest" | "unittest") {
        return out;
    }
    let named = args.iter().skip_while(|arg| !arg.ends_with(module)).skip(1);
    for arg in named.filter(|arg| !arg.starts_with('-')) {
        let file = arg.split("::").next().unwrap_or(arg);
        if file.ends_with(".py") {
            out.push((file.to_string(), true));
        } else if module == "unittest" {
            let parts: Vec<&str> = file.split('.').collect();
            let each = (1..=parts.len()).map(|most| format!("{}.py", parts[..most].join("/")));
            out.extend(each.map(|file| (file, false)));
        }
    }
    if module == "pytest" {
        out.push(("conftest.py".to_string(), false));
    }
    out
}

pub(crate) fn package_words(cmd: &Command, dir: Option<&Path>) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let (Some((head, args)), Some(dir)) = (cmd.words.split_first(), dir) else {
        return out;
    };
    let Some((first, rest)) = args.split_first() else {
        return out;
    };
    if name_of(head) != "go" || first != "run" {
        return out;
    }
    for package in rest.iter().filter(|arg| !arg.starts_with('-')) {
        let Ok(entries) = std::fs::read_dir(dir.join(package)) else {
            continue;
        };
        let mut files: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|file| file.ends_with(".go") && !file.ends_with("_test.go"))
            .collect();
        files.sort();
        out.extend(
            files
                .into_iter()
                .map(|file| (format!("{package}/{file}"), true)),
        );
    }
    out
}

pub(crate) fn run_words(cmd: &Command) -> Vec<(String, bool)> {
    let cmd = &behind_waits(cmd);
    let mut out = preloaded(&cmd.env);
    let Some((head, args)) = cmd.words.split_first() else {
        return out;
    };
    let name = name_of(head);
    let name = name.as_str();
    if matches!(name, "export" | "declare" | "typeset" | "readonly") {
        out.extend(preloaded(args));
    }
    let shell = SHELLS.contains(&name);
    if head.contains('/') {
        out.push((head.clone(), true));
    }
    if shell || SCRIPTS.contains(&name) || RUNNERS.contains(&name) {
        match program(name, args) {
            Program::File(at) => out.extend(args.get(at).map(|file| {
                let sure = shell || file.contains('/') || file.contains('.');
                (file.clone(), sure)
            })),
            Program::Module(module) => {
                out.extend(module_files(&module).into_iter().map(|f| (f, false)));
                out.extend(tested(&module, args));
            }
            _ => {}
        }
    }
    let mut named = named_files(name, args);
    if matches!(name, "node" | "tsx" | "ts-node" | "bun") {
        named.extend(option_values(args, &['r'], PRELOADS));
    }
    if shell {
        named.extend(option_values(args, &[], &["--rcfile", "--init-file"]));
    }
    out.extend(named.into_iter().map(|file| (file, true)));
    out.extend(build_files(name, args).into_iter().map(|f| (f, false)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(command: &str) -> String {
        let words: Vec<String> = command.split(' ').map(str::to_string).collect();
        let name = name_of(&words[0]);
        match program(&name, &words[1..]) {
            Program::File(at) => words[at + 1].clone(),
            Program::Module(module) => format!("-m {module}"),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn only_what_comes_before_the_script_is_the_interpreters_own() {
        for (command, program) in [
            ("python3 run.py -c cfg.yml", "run.py"),
            ("python3 -u run.py -m x", "run.py"),
            ("python3 -W ignore -X dev run.py", "run.py"),
            ("python3 -c print(1) run.py", "Text"),
            ("python3 -Ic print(1)", "Text"),
            ("python3 -m http.server 80", "-m http.server"),
            ("python3 -um pytest -c x", "-m pytest"),
            ("python3 -mpip install x", "-m pip"),
            ("python3", "Input"),
            ("python3 - a", "Input"),
            ("python3 -i", "Input"),
            ("python3.12 -V", "Nothing"),
            ("node build.js -p", "build.js"),
            ("node -p 1+1", "Text"),
            ("node -pe 1+1", "Text"),
            ("node --eval=1", "Text"),
            ("node -r ./hook.js app.js -e prod", "app.js"),
            ("node --require ./hook.js app.js", "app.js"),
            ("node --test", "Nothing"),
            ("node --run build", "Nothing"),
            ("node --test a.test.js", "a.test.js"),
            ("deno run --allow-read x.ts eval", "x.ts"),
            ("deno eval 1", "Text"),
            ("bun run x.ts", "x.ts"),
            ("tsx watch x.ts", "x.ts"),
            ("ruby x.rb -e prod", "x.rb"),
            ("ruby -rjson -e puts(1)", "Text"),
            ("ruby -ne print a.txt", "Text"),
            ("perl x.pl -e 1", "x.pl"),
            ("perl -lane print a.txt", "Text"),
            ("perl -pi.bak -e s/a/b/ a.txt", "Text"),
            ("perl -MList::Util=sum x.pl", "x.pl"),
            ("php x.php -r 1", "x.php"),
            ("php -d a=b -r 1", "Text"),
            ("php -S localhost:80", "Nothing"),
            ("php -f x.php", "x.php"),
            ("lua -l m x.lua -e 1", "x.lua"),
            ("Rscript x.R -e", "x.R"),
            ("pwsh -NoProfile -File x.ps1 -c 1", "x.ps1"),
            ("pwsh -ExecutionPolicy Bypass x.ps1", "x.ps1"),
            ("pwsh -NoProfile -Command ls", "Text"),
            ("osascript x.scpt", "Text"),
            ("bash -eo pipefail x.sh -c y", "x.sh"),
            ("bash --rcfile a x.sh", "x.sh"),
            ("bash +x x.sh", "x.sh"),
            ("bash - x.sh", "x.sh"),
            ("bash -c ls", "Text"),
            ("bash -s a", "a"),
            ("bash", "Input"),
            ("env -u A B=1 ./x", "./x"),
        ] {
            assert_eq!(super::tests::found(command), program, "{command}");
        }
    }

    #[test]
    fn every_file_a_command_runs_is_named() {
        for (command, files) in [
            ("awk -f x.awk a.txt", "x.awk!"),
            ("sed -n -f x.sed a.txt", "x.sed!"),
            ("go run main.go util.go", "main.go! util.go!"),
            ("go build main.go", ""),
            ("pytest tests/a.py::one -k b", "tests/a.py! conftest.py"),
            ("swift x.swift", "x.swift!"),
            ("dart run bin/x.dart", "bin/x.dart!"),
            ("cmake -P x.cmake", "x.cmake!"),
            ("bash x.sh a.sh", "x.sh!"),
            ("node -r ./h.js app.js", "app.js! ./h.js!"),
            (
                "python3 -m tool.run",
                "tool/run.py tool/run/__main__.py tool/run/__init__.py",
            ),
            ("./x --version", "./x!"),
            ("cat x.sh", ""),
        ] {
            let words = command.split(' ').map(str::to_string).collect();
            let cmd = Command {
                words,
                ..Command::default()
            };
            let shown = |(file, sure): (String, bool)| file + if sure { "!" } else { "" };
            let found: Vec<String> = run_words(&cmd).into_iter().map(shown).collect();
            assert_eq!(found.join(" "), files, "{command}");
        }
    }
}
