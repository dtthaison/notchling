#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum First {
    Path,
    Pattern,
    Program,
}

pub(crate) struct Tool {
    names: &'static str,
    flags: &'static str,
    values: &'static str,
    texts: &'static str,
    longs: &'static str,
    pub first: First,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Options<'a> {
    pub paths: Vec<usize>,
    pub text: Option<usize>,
    pub ended: Option<usize>,
    pub checked: Vec<&'a str>,
    pub given: Vec<(&'a str, &'a str)>,
    pub letters: String,
    pub longs: Vec<&'a str>,
}

impl Options<'_> {
    pub fn has(&self, letters: &str, longs: &[&str]) -> bool {
        self.letters.contains(|c| letters.contains(c))
            || self.longs.iter().any(|long| longs.contains(long))
    }
}

struct Words<'a> {
    args: &'a [String],
    globs: &'a [bool],
    at: usize,
}

impl<'a> Words<'a> {
    fn glob(&self, at: usize) -> bool {
        self.globs.get(at).copied().unwrap_or(true)
    }

    fn value(&mut self) -> Option<&'a str> {
        let at = self.at;
        self.at += 1;
        let word = self.args.get(at)?;
        (!self.glob(at)).then_some(word)
    }
}

impl Tool {
    pub const fn new(
        names: &'static str,
        flags: &'static str,
        values: &'static str,
        texts: &'static str,
        longs: &'static str,
    ) -> Tool {
        Tool {
            names,
            flags,
            values,
            texts,
            longs,
            first: First::Path,
        }
    }

    const fn after(self, first: First) -> Tool {
        Tool { first, ..self }
    }

    pub fn is(&self, name: &str) -> bool {
        self.names.split(' ').any(|own| own == name)
    }

    fn long<'a>(&self, body: &'a str, words: &mut Words<'a>, out: &mut Options<'a>) -> Option<()> {
        let (name, given) = match body.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (body, None),
        };
        let kind = self.longs.split(' ').find_map(|long| {
            let kind = long.strip_prefix(name)?;
            matches!(kind, "" | "=" | "~" | "?" | "+").then_some(kind)
        })?;
        let value = match (kind, given) {
            ("", None) | ("?", _) => None,
            ("~", Some(value)) => Some(value),
            ("=", given) => {
                let value = match given {
                    Some(value) => value,
                    None => words.value()?,
                };
                out.checked.push(value);
                Some(value)
            }
            ("~", None) => Some(words.value()?),
            ("+", None) => {
                words.value()?;
                words.value()?;
                None
            }
            _ => return None,
        };
        out.given.extend(value.map(|value| (name, value)));
        out.longs.push(name);
        Some(())
    }

    fn short<'a>(&self, body: &'a str, words: &mut Words<'a>, out: &mut Options<'a>) -> Option<()> {
        for (at, letter) in body.char_indices() {
            let digit = letter.is_ascii_digit() && self.flags.contains('#');
            if letter == '#' {
                return None;
            }
            let (checked, text) = (self.values.contains(letter), self.texts.contains(letter));
            if !(digit || checked || text || self.flags.contains(letter)) {
                return None;
            }
            out.letters.push(letter);
            if checked || text {
                let value = match &body[at + letter.len_utf8()..] {
                    "" => words.value()?,
                    attached => attached,
                };
                out.checked.extend(checked.then_some(value));
                out.given.push((&body[at..at + letter.len_utf8()], value));
                return Some(());
            }
        }
        Some(())
    }

    pub fn read<'a>(&self, args: &'a [String], globs: &'a [bool]) -> Option<Options<'a>> {
        let mut out = Options::default();
        let mut words = Words { args, globs, at: 0 };
        while let Some(arg) = args.get(words.at) {
            let at = words.at;
            words.at += 1;
            if out.ended.is_some() || arg.len() < 2 || !arg.starts_with('-') {
                out.paths.push(at);
                continue;
            }
            if words.glob(at) {
                return None;
            }
            match arg.strip_prefix("--") {
                Some("") => out.ended = Some(at),
                Some(body) => self.long(body, &mut words, &mut out)?,
                None => self.short(&arg[1..], &mut words, &mut out)?,
            }
            if !out.paths.is_empty() {
                let end = words.at.min(args.len());
                out.checked.extend(args[at..end].iter().map(String::as_str));
            }
        }
        let named = match self.first {
            First::Path => true,
            First::Program => false,
            First::Pattern => out.has("e", &["regexp", "files", "type-list"]),
        };
        if !named && !out.paths.is_empty() {
            let at = out.paths.remove(0);
            if words.glob(at) {
                return None;
            }
            out.text = Some(at);
        }
        Some(out)
    }
}

pub(crate) const TOOLS: &[Tool] = &[
    Tool::new(
        "ls",
        "1@AaBbCcdeFfGghIiklmnOoPpqRrSsTtUuvwx",
        "",
        "",
        "all almost-all author human-readable recursive reverse size inode directory full-time group-directories-first no-group numeric-uid-gid classify? color? sort= time= time-style= format= width= ignore= hide=",
    ),
    Tool::new(
        "cat",
        "benstuvAET",
        "",
        "",
        "number number-nonblank squeeze-blank show-all show-ends show-tabs show-nonprinting",
    ),
    Tool::new("head", "qv#", "nc", "", "lines= bytes= quiet silent verbose"),
    Tool::new("tail", "qvr#", "ncb", "", "lines= bytes= quiet silent verbose"),
    Tool::new("wc", "clmwL", "", "", "lines bytes chars words max-line-length"),
    Tool::new(
        "cut",
        "nswz",
        "bcf",
        "d",
        "delimiter~ fields= characters= bytes= only-delimited complement output-delimiter~",
    ),
    Tool::new("stat", "FLlnqrsx", "ftc", "", "format= printf= terse"),
    Tool::new(
        "du",
        "achkmsxPgbn0",
        "dItB",
        "",
        "max-depth= summarize human-readable exclude= apparent-size all total bytes",
    ),
    Tool::new("realpath", "qez", "", "", ""),
    Tool::new("readlink", "fnemqsvz", "", "", ""),
    Tool::new(
        "diff",
        "aBbcdEefHiNnpPqrsTtuwyZ#",
        "CUIWxLF",
        "",
        "brief recursive unified? context? ignore-all-space ignore-space-change ignore-blank-lines ignore-case ignore-trailing-space new-file side-by-side width= exclude= label= color? text minimal strip-trailing-cr report-identical-files show-c-function no-dereference",
    ),
    Tool::new("cmp", "blshxz", "in", "", "silent quiet verbose print-bytes"),
    Tool::new("comm", "123iz", "", "", ""),
    Tool::new(
        "nl",
        "p",
        "bdfhilnsvw",
        "",
        "body-numbering= number-width= number-separator= number-format=",
    ),
    Tool::new("column", "tx", "c", "s", "table separator~"),
    Tool::new("md5", "qrn", "", "s", ""),
    Tool::new("shasum", "bt", "a", "", "algorithm="),
    Tool::new("md5sum sha1sum sha256sum sha512sum", "bt", "", "", ""),
    Tool::new("cksum", "", "", "", ""),
    Tool::new(
        "od",
        "bcdDeFfHhiIlLOosvxX",
        "AjNt",
        "",
        "format= address-radix= read-bytes= skip-bytes=",
    ),
    Tool::new("hexdump", "bcCdovxX", "ns", "e", ""),
    Tool::new(
        "file",
        "bhiILNr0",
        "",
        "",
        "brief mime mime-type mime-encoding no-dereference",
    ),
    Tool::new(
        "sort",
        "bdfgiMhnRrVcCmsuz",
        "k",
        "t",
        "reverse unique numeric-sort human-numeric-sort version-sort general-numeric-sort ignore-case ignore-leading-blanks month-sort stable merge zero-terminated check? key= field-separator~",
    ),
    Tool::new(
        "uniq",
        "cdiuD",
        "fsw",
        "",
        "count repeated unique ignore-case skip-fields= skip-chars= check-chars=",
    ),
    Tool::new("pwd", "LP", "", "", ""),
    Tool::new(
        "grep egrep fgrep",
        "abcEFGHhIiLlnoPqRrsTUvwxyZz#",
        "ABCmDd",
        "e",
        "recursive dereference-recursive ignore-case no-ignore-case invert-match word-regexp line-regexp count files-with-matches files-without-match only-matching quiet silent no-messages byte-offset with-filename no-filename line-number initial-tab null text extended-regexp fixed-strings basic-regexp perl-regexp line-buffered null-data color? colour? max-count= after-context= before-context= context? binary-files= devices= directories= include= exclude= exclude-dir= regexp~",
    )
    .after(First::Pattern),
    Tool::new(
        "rg",
        "0.abcFHhIilNnoPpqSsUuvwx",
        "ABCdEjMm",
        "egrTt",
        "files files-with-matches files-without-match type-list hidden no-hidden no-ignore no-ignore-vcs no-ignore-parent no-ignore-dot no-ignore-global no-ignore-exclude no-ignore-files no-messages no-config unrestricted case-sensitive ignore-case smart-case fixed-strings word-regexp line-regexp invert-match count count-matches only-matching line-number no-line-number with-filename no-filename heading no-heading column no-column byte-offset vimgrep json stats passthru trim null multiline multiline-dotall pcre2 text quiet pretty crlf max-columns-preview no-follow no-pre no-mmap line-buffered block-buffered one-file-system regexp~ glob~ iglob~ type~ type-not~ replace~ max-count= max-depth= max-columns= max-filesize= after-context= before-context= context= threads= sort= sortr= color= colors~ encoding= engine= context-separator~ field-match-separator~ field-context-separator~ path-separator~",
    )
    .after(First::Pattern),
    Tool::new(
        "jq",
        "rcCMneSjsaR",
        "",
        "",
        "raw-output compact-output color-output monochrome-output null-input exit-status sort-keys join-output slurp ascii-output raw-input tab raw-output0 stream seq unbuffered indent= arg+ argjson+",
    )
    .after(First::Program),
    Tool::new("awk", "", "", "Fv", "").after(First::Program),
    Tool::new("sed", "n", "", "", "").after(First::Program),
];

pub(crate) fn tool(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.is(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(command: &str) -> Option<String> {
        let words: Vec<String> = command.split(' ').map(str::to_string).collect();
        let globs: Vec<bool> = words.iter().map(|word| word.contains('*')).collect();
        let found = tool(&words[0])?.read(&words[1..], &globs[1..])?;
        let shown = |at: &usize| words[at + 1].clone();
        let paths: Vec<String> = found.paths.iter().map(shown).collect();
        let text = found.text.as_ref().map(shown).unwrap_or_default();
        let checked = found.checked.join(" ");
        Some(format!("{text}|{}|{checked}", paths.join(" ")))
    }

    #[test]
    fn options_values_and_paths_are_told_apart() {
        for (command, found) in [
            ("ls -la src", "|src|"),
            ("ls -w 5 src", "|5 src|"),
            ("ls --width=5 src", "|src|5"),
            ("ls --width 5 src", "|src|5"),
            ("ls --color=always --color src", "|src|"),
            ("ls -- -la", "|-la|"),
            ("cat - a", "|- a|"),
            ("head -20 a", "|a|"),
            ("head -n20 a", "|a|20"),
            ("head a -n 20", "|a|20 -n 20"),
            ("cut -d / -f 2 a", "|a|2"),
            ("cut -d/ -f2 a", "|a|2"),
            ("grep -rn x src", "x|src|"),
            ("grep -rn5 x src", "x|src|"),
            ("grep -e x src b", "|src b|"),
            ("grep a -e x src", "|a src|-e x"),
            ("grep --regexp=x src", "|src|"),
            ("grep --include=a -A 3 x src", "x|src|a 3"),
            ("grep -- -x src", "-x|src|"),
            ("rg --files src", "|src|"),
            ("rg -g /a x src", "x|src|"),
            ("rg -trust x", "x||"),
            ("jq --arg a b . f", ".|f|"),
            ("awk -F/ p a", "p|a|"),
            ("awk -v x=1 p a", "p|a|"),
            ("sort -t / -k 2,2n a", "|a|2,2n"),
            ("cat *", "|*|"),
        ] {
            assert_eq!(read(command).as_deref(), Some(found), "{command}");
        }
    }

    #[test]
    fn an_option_that_is_not_known_is_never_read() {
        for command in [
            "cat -l a",
            "cat --nothing a",
            "cat --number=1 a",
            "head -n",
            "head -n * a",
            "head -f a",
            "tail -f a",
            "tail -F a",
            "sort -o b a",
            "sort -ro b a",
            "sort a -o b",
            "sort --output=b a",
            "sort --out=b a",
            "sort --compress-program=x a",
            "sort -T /tmp a",
            "sort --files0-from=a",
            "file -f a",
            "file -C a",
            "file --files-from a",
            "grep -f a b",
            "grep -rf a b",
            "grep --file=a b",
            "grep --exclude-from=a x b",
            "grep -S x b",
            "grep x* b",
            "grep -*",
            "rg --pre x a",
            "rg --pre=x a",
            "rg -.v# x",
            "rg -z x a",
            "rg -L x a",
            "rg -f a b",
            "rg --ignore-file a x",
            "rg --hostname-bin a x",
            "jq --slurpfile a b .",
            "jq --rawfile a b .",
            "jq -f a",
            "jq -L a .",
            "jq --args . a",
            "jq --arg a",
            "awk -f a b",
            "awk --file=a b",
            "sed -i x a",
            "sed -ni x a",
            "sed -e x a",
            "diff -l a b",
            "diff -X a b c",
            "od -w a",
            "shasum -c a",
            "nothing a",
        ] {
            assert_eq!(read(command), None, "{command}");
        }
    }
}
