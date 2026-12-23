use super::*;

fn lifted(folder: &Path, command: &str) -> Option<String> {
    lift(command, &Reach { folder, temp: None })
}

fn folder_with(files: &[&str]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for file in files {
        std::fs::write(folder.path().join(file), "x").unwrap();
    }
    folder
}

fn heredoc(program: &str, code: &str) -> String {
    format!("{program} <<'EOF'\n{code}\nEOF")
}

#[test]
fn quiet_redirects_go_and_everything_else_stays() {
    for (command, left) in [
        ("ls 2>/dev/null", "ls  "),
        ("ls 2>&1 | head", "ls   | head"),
        ("ls > /dev/null 2>&1", "ls    "),
        ("ls 1>/dev/null; pwd", "ls  ; pwd"),
        ("true &>/dev/null chmod x", "true &>/dev/null chmod x"),
        ("ls > out.txt", "ls > out.txt"),
        ("ls 2>/dev/null.txt", "ls 2>/dev/null.txt"),
        ("ls 2>/dev/null&& x", "ls 2>/dev/null&& x"),
        ("echo ' 2>&1 '", "echo ' 2>&1 '"),
        ("echo \\' 2>&1 '", "echo \\'   '"),
        ("cat < secret", "cat < secret"),
    ] {
        assert_eq!(without_quiet_redirects(command), left, "{command}");
    }
}

#[test]
fn the_rest_of_the_line_is_kept_for_the_other_checks() {
    let folder = folder_with(&[]);
    for (command, rest) in [
        ("python3 -c 'print(1)'", "cat"),
        ("python3 -c 'print(1)' a.txt | head", "cat a.txt | head"),
        (
            "ls; python3 -u -c \"print(\\\"x\\\")\" && pwd",
            "ls; cat && pwd",
        ),
        (
            "/usr/bin/python3.12 -c 'x = 1'; node -e 'let a = 1'",
            "cat; cat",
        ),
        (
            "python3 - <<'EOF'\nx = 'it'\nEOF\nrm notes",
            "cat \nrm notes",
        ),
        (
            "python3 <<\"EOF\" | tail -3\nprint(\"a\")\nEOF",
            "cat  | tail -3\n",
        ),
    ] {
        assert_eq!(
            lifted(folder.path(), command).as_deref(),
            Some(rest),
            "{command}"
        );
    }
}

#[test]
fn only_plain_python_and_node_are_lifted() {
    let folder = folder_with(&["python3"]);
    for command in [
        "ls",
        "bash -c 'ls'",
        "sh <<'EOF'\nls\nEOF",
        "osascript -e 'beep'",
        "perl -e 'print 1'",
        "ruby -e 'puts 1'",
        "eval \"python3 -c 'print(1)'\"",
        "xargs python3 -c 'print(1)'",
        "env python3 -c 'print(1)'",
        "./python3 -c 'print(1)'",
        "\"python3\" -c 'print(1)'",
        "PYTHONSTARTUP=x python3 -c 'print(1)'",
        "export PYTHONPATH=x; python3 -c 'print(1)'",
        "alias python3=sh; python3 -c 'print(1)'",
        "python3 -i -c 'print(1)'",
        "python3 -c print",
        "python3 -c 'print('1')'",
        "python3 -c \"print('$HOME')\"",
        "python3 -c \"print('`ls`')\"",
        "python3 -c \"print(\\`ls\\`)\"",
        "python3 -c $'print(1)'",
        "python3 -c 'print(1)' $(ls)",
        "python3 -c 'print(1)' > out.txt",
        "python3 <<EOF\nprint(1)\nEOF",
        "python3 <<-'EOF'\nprint(1)\nEOF",
        "python3 <<<'print(1)'",
        "python3 <<'EOF'\nprint(1)",
        "python3 <<'EOF'\nprint(1)\n EOF",
        "python3 <<'A' <<'B'\nprint(1)\nA\nprint(2)\nB",
        "python3 <<'A'\nprint(1)\nA\npython3 <<'B'\nprint(2)\nB",
        "python3 run.py <<'EOF'\nprint(1)\nEOF",
        "cat <<'EOF'\nprint(1)\nEOF",
        "cat <<'EOF' | python3\nprint(1)\nEOF",
        "(python3 -c 'print(1)')",
        "if true; then python3 -c 'print(1)'; fi > x",
        "python3 -c 'print(1)' notchling-inline-input",
        "cd ../.. && python3 -c 'print(1)'",
        "cd ~ && python3 -c 'print(1)'",
        "cd /etc && python3 -c 'print(1)'",
        "cd && python3 -c 'print(1)'",
        "node -e '1' -r ./x.js",
        "node -e '1' --require=./x.js",
        "python3 -c 'print(1)' .claude/settings.json",
        "python3 -c 'print(1)' .git/hooks/pre-commit",
        "python3 -c 'print(1)' --out=/etc/hosts",
        "python3 -c 'print(1)' /etc/hosts",
        "python3 -c 'print(1)' ../../a.txt",
        "python3 -c 'print(1)' *.txt",
        "python3 -c 'print(1)' .env",
        "printf -v PATH .; python3 -c 'print(1)'",
        "read PATH; python3 -c 'print(1)'",
        "if true; then export PYTHONPATH=x; fi; python3 -c 'print(1)'",
        "true; then printf -v PATH .; python3 -c 'print(1)'",
        "time cd sub; python3 -c 'print(1)'",
        "\\cd sub; python3 -c 'print(1)'",
        "ex\\port PATH; python3 -c 'print(1)'",
        "\"export\" PATH; python3 -c 'print(1)'",
        "cp -R tools w && cd w && python3 -c 'print(1)'",
        "cp tools/helper.py . && python3 -c 'import helper'",
        "arch -arm64 cp tools/helper.py . && python3 -c 'import helper'",
        "env cp tools/helper.py . && python3 -c 'import helper'",
        "gzip -dk helper.py.gz && python3 -c 'import helper'",
        "nocorrect cd sub; python3 -c 'print(1)'",
        "- cd sub; python3 -c 'print(1)'",
        "/bin/mv tools/json.py .; python3 -c 'import json'",
        "git checkout old -- helper.py; python3 -c 'import helper'",
    ] {
        assert_eq!(lifted(folder.path(), command), None, "{command}");
    }
}

#[test]
fn python_that_reaches_out_or_deletes_is_not_lifted() {
    let folder = folder_with(&["id_work"]);
    for code in [
        "import subprocess\nsubprocess.run(['ls'])",
        "import os; os.system('ls')",
        "import os as o",
        "from os import system as s",
        "from os import *",
        "x = os\nx.system('ls')",
        "f(os)",
        "(lambda m: m)(os)",
        "for m in [json, os]: pass",
        "os.popen('ls')",
        "os.execv('ls', [])",
        "os.spawnl(0, 'ls')",
        "import pty",
        "import ctypes",
        "import socket",
        "import urllib.request",
        "from http.client import HTTPConnection",
        "import requests",
        "import importlib",
        "import sys, importlib",
        "sys.modules['os']",
        "sys.path.insert(0, 'x')",
        "eval('1')",
        "exec('1')",
        "compile('1', 'a', 'exec')",
        "__import__('os')",
        "os.__dict__['x']",
        "getattr(os, 'sys' + 'tem')('ls')",
        "globals()['os']",
        "import pickle",
        "import multiprocessing",
        "import timeit",
        "import asyncio",
        "shutil.rmtree('build')",
        "os.remove('a.txt')",
        "os.unlink('a.txt')",
        "os.rmdir('a')",
        "Path('a').unlink()",
        "Path('a').rmdir()",
        "os.symlink('a', 'b')",
        "os.environ['HOME']",
        "os.getenv('HOME')",
        "Path.home()",
        "open(os.path.expanduser('x'))",
        "open('/etc/passwd')",
        "open('../../other/a.txt')",
        "open('~/a.txt')",
        "open('.env')",
        "open('id_rsa')",
        "open('.git/hooks/pre-commit', 'w')",
        "open('.claude/settings.json', 'w')",
        "x = '''\n/etc/passwd\n'''",
        "open('\\x2fetc')",
        "open('\\57etc')",
        "open('\\u002fetc')",
        "\u{ff4f}\u{ff53}.\u{ff53}ystem('ls')",
        "o\u{17f}.x",
        "connect('notchlingd.sock')",
        "from . import x",
        "import os; os.chdir('tools')",
        "print(list(Path.cwd().parent.rglob('*.md')))",
        "os.listdir(os.path.dirname(os.getcwd()))",
        "Path('.').resolve().parents[1]",
        "open(os.pardir)",
        "import http.client",
        "requests.get('x')",
        "import unittest",
        "import pytest",
        "import git",
        "open('/')",
        "open('/' + name)",
        "x = f'/{name}'",
        "open(os.path.join('/', 'etc', 'passwd'))",
        "open(os.path.join('/') + 'etc/passwd')",
        "open('/'.join(['', 'etc', 'passwd']))",
        "open('a/b'.partition('/')[1] + 'etc/passwd')",
        "os.listdir(os.path.split(os.getcwd())[0])",
        "open('id_RSA')",
        "open('ID_ed25519')",
        "open('id_work')",
        "open(os.path.join('keys', 'id_other'))",
        "open(row['id_rsa'])",
        "open('/'.join([''] + ['etc', 'passwd']))",
        "open(os.sep + 'etc/passwd')",
        "open(os.sep.join(['', 'etc', 'passwd']))",
        "open(os.path.join(os.sep, 'etc', 'passwd'))",
        "open('keys/' + 'id_other')",
        "open(Path('keys') / 'id_other')",
        "print(Path('keys', 'id_other').read_text())",
        "n = 'id_other'; open('keys/' + n)",
        "Path(*['keys', 'id_other'])",
        "open(os.path.join('keys', ['id_other'][0]))",
        "open('/'.join(['keys', 'id_other']))",
        "Path(*{'keys': 0, 'id_other': 0})",
        "Path('keys', row['id_other'])",
        "open('keys/' + ['id_other'][0])",
        "from os.path import \\\n    sep\nopen(sep + 'etc/passwd')",
        "from os . path import sep",
        "s = os.sep\nopen(s + 'etc/passwd')",
        "s = (os.sep); open(s + 'etc/passwd')",
        "open('/\\\netc/passwd')",
        "open('//etc/passwd')",
        "open('///etc/passwd')",
        "os.listdir('//')",
        "glob.glob('/*')",
        "glob.glob('/**')",
        "open('/* /../etc/passwd')",
        "open('notchlingd.lock')",
        "open(\"\"\"\\\n/etc/passwd\"\"\")",
        "open('.e\\\nnv')",
        "os.sys\\\ntem('ls')",
        "import \\\n    subprocess",
        "from os.path import sep; open(sep + 'etc/passwd')",
        "import os.path as p; open(p.sep + 'etc/passwd')",
        "from os.path import *; os.listdir(split(abspath('.'))[0])",
        "from os.path import (\n    split)\nprint(1)",
        "from os.path import split; print(split(os.getcwd())[0])",
        "os.listdir(os.getcwd().rsplit('/', 1)[0])",
        "open('.ENV')",
        "import \u{2e2}ubprocess",
        "x\u{fe33}\u{fe33}y",
        "from os.path import join; print(1)\rimport os",
    ] {
        let command = heredoc("python3", code);
        assert_eq!(lifted(folder.path(), &command), None, "{code}");
    }
}

#[test]
fn node_that_reaches_out_or_deletes_is_not_lifted() {
    let folder = folder_with(&["id_work"]);
    for code in [
        "require('child_process').execSync('ls')",
        "require(\"node:net\")",
        "require('https').get('x')",
        "import http from 'node:http'",
        "require('./helper')",
        "import x from '../x.js'",
        "require('/tmp/x')",
        "require(name)",
        "const r = require; r('child' + '_process')",
        "import(name)",
        "fetch('x')",
        "new Function('return 1')()",
        "[].constructor.constructor('x')()",
        "eval('1')",
        "process.env.HOME",
        "process['env']",
        "const { env } = process",
        "process.binding('spawn_sync')",
        "fs.rmSync('a')",
        "fs.promises.rm('a')",
        "fs.unlinkSync('a')",
        "fs['unlink' + 'Sync']('a')",
        "fs.readFileSync('/etc/passwd')",
        "fs.readFileSync(`/etc/passwd`)",
        "require('os').homedir()",
        "globalThis.x",
        "f(process)",
        "require('fs-extra').removeSync('src')",
        "require('rimraf')",
        "fs.readFileSync(1 ? \"id_work\" : 'x')",
        "require('fs-extra').remove('src')",
        "fs.readFileSync('/\\\netc/passwd')",
        "process?.env",
        "process?.['env']",
        "const {constructor: F} = () => 0",
        "const {constructor} = () => 0",
        "const {'constructor': F} = () => 0",
        "fs.readFileSync(path.join('/', 'etc', 'passwd'))",
        "fs.link('a', 'b')",
        "fs.readdirSync(path.dirname(process.cwd()))",
    ] {
        let command = heredoc("node", code);
        assert_eq!(lifted(folder.path(), &command), None, "{code}");
    }
}

#[test]
fn ordinary_code_is_lifted() {
    let folder = folder_with(&["notes.txt"]);
    let inside = folder.path().join("notes.txt").display().to_string();
    let codes = [
        "import os, sys, json\nprint(len(sys.argv), os.path.exists('notes.txt'))".to_string(),
        "import re\nprint(re.sub(r'(a)(b)', r'\\2\\1', 'ab'), re.compile('x'))".to_string(),
        format!("text = open('{inside}').read()\nitems = [1]\nitems.remove(1)\nprint(text)"),
        "import shutil\nshutil.copy('notes.txt', '/tmp/notes.txt')".to_string(),
        "# half the width\nw = 10 / 2\nprint(f\"{w}x{w // 2}\", '\\u202f', '\\x1b[0m')".to_string(),
        "if __name__ == '__main__':\n    print('Áo len')".to_string(),
        "parts = 'a/b'.split('/')\nprint('/'.join(parts), '/' in 'a/b')".to_string(),
        "svg = '<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"10\"/></svg>'".to_string(),
        "class Row:\n    def __init__(self):\n        self.key = row[\"id_product\"], row.get('id_shop'), {'id_x': 1}\n        self.name = 'a/b'.replace('/', '')".to_string(),
        "import os\ntotal = 1 + \\\n    2\nprint('a/b'.split(os.sep), {'id_x': total}['id_x'])".to_string(),
        "svg = '<g>\\n'\nsvg += '<text x=\"' + str(1) + '\" y=\"' + row['id_product'] + '</text>\\n'\nprint('\\n'.join([svg]) + '\\n')".to_string(),
        "s = open('notes.txt').read()\ns = s.replace('// old', '/// new')\nprint(s, '/* note */', '/** doc */', 'crates/notchlingd/src')".to_string(),
        "h = (3 / 4) * 30\nprint(h, {'id_x': 2 * (1 + 1)}['id_x'])".to_string(),
        "print('（完了）', '№ 3', 'Notchling™')".to_string(),
        "from pathlib import Path\nprint(Path('a/notes.txt').parent)".to_string(),
    ];
    for code in codes {
        let command = heredoc("python3", &code);
        assert!(lifted(folder.path(), &command).is_some(), "{code}");
    }
    let node = "const fs = require('fs');\nconst path = require('node:path');\n// sizes\nconsole.log(path.basename('notes.txt'), fs.statSync('notes.txt').size, process.argv.length)";
    assert!(lifted(folder.path(), &heredoc("node", node)).is_some());
    let node = "const links = [];\n// process each row\nclass Row { constructor() { this.links = links; } }";
    assert!(lifted(folder.path(), &heredoc("node", node)).is_some());
    let named = "python3 -c 'import sys; print(sys.argv)' notes.txt --size=10";
    assert!(lifted(folder.path(), named).is_some());
    for command in [
        "git diff --stat | python3 -c 'import sys, json; print(len(sys.stdin.read()))'",
        "cp notes.txt b.txt && python3 -c 'print(1)'",
        "timeout 9 git log; python3 -c 'import json'",
        "python3 -c \"print(df[['id_product','qty']], df.groupby('id_x'))\"",
        "python3 -c \"from os.path import abspath; print(abspath('notes.txt'))\"",
        "python3 -c \"sep='='*40; print(sep+'x')\"",
        "grep -c x notes.txt; python3 -c 'import json'",
    ] {
        assert!(lifted(folder.path(), command).is_some(), "{command}");
    }
}

#[test]
fn a_module_file_in_the_folder_is_not_imported_unseen() {
    let folder = folder_with(&["json.py"]);
    std::fs::create_dir(folder.path().join("tools")).unwrap();
    std::fs::create_dir(folder.path().join("sub")).unwrap();
    for code in [
        "# x \\\nimport json",
        "import json",
        "import os, json",
        "from json import loads",
        "x = 1; import json",
        "import tools.helper",
    ] {
        assert_eq!(
            lifted(folder.path(), &heredoc("python3", code)),
            None,
            "{code}"
        );
    }
    assert!(lifted(folder.path(), "python3 -c 'import math'").is_some());
    assert!(lifted(folder.path(), "cd sub && python3 -c 'import math'").is_some());
    std::fs::write(folder.path().join("sub/helper.py"), "x").unwrap();
    for command in [
        "cd sub && python3 -c 'import helper'",
        "false && cd sub; python3 -c 'import json'",
        "cd sub | python3 -c 'import json'",
        "cd sub; cd ../tools; python3 -c 'import helper'",
    ] {
        assert_eq!(lifted(folder.path(), command), None, "{command}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_not_followed() {
    let folder = folder_with(&[]);
    std::os::unix::fs::symlink("/etc", folder.path().join("linked")).unwrap();
    let full = folder.path().join("linked/hosts").display().to_string();
    let code = format!("open('{full}')");
    assert_eq!(lifted(folder.path(), &heredoc("python3", &code)), None);
    let code = "open('linked/hosts')";
    assert_eq!(lifted(folder.path(), &heredoc("python3", code)), None);
    assert_eq!(
        lifted(folder.path(), "cd linked && python3 -c 'print(1)'"),
        None
    );
}
