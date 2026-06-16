use crate::builtins::Builtins;
use crate::shell::ShellState;
use rustyline::completion::{Completer, Pair};
use rustyline::highlight::{Highlighter, MatchingBracketHighlighter};
use rustyline::hint::{Hinter, HistoryHinter};
use rustyline::{Context, Result};
use std::borrow::Cow;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub struct ShellCompleter<'a> {
    pub shell: &'a ShellState,
    highlighter: MatchingBracketHighlighter,
    hinter: HistoryHinter,
}

impl<'a> ShellCompleter<'a> {
    pub fn new(shell: &'a ShellState) -> Self {
        ShellCompleter {
            shell,
            highlighter: MatchingBracketHighlighter::new(),
            hinter: HistoryHinter {},
        }
    }

    fn complete_command(&self, prefix: &str) -> Vec<Pair> {
        let mut completions = Vec::new();

        for (name, _) in self.shell.aliases.iter() {
            if name.starts_with(prefix) {
                completions.push(Pair {
                    display: format!("{} (alias)", name),
                    replacement: name.clone(),
                });
            }
        }

        let builtins = vec![
            "cd", "echo", "export", "alias", "source", "type", "jobs", "history",
            "read", "test", "umask", "times", "exit", "pwd", "true", "false",
            "break", "continue", "return", "set", "shift", "wait", "fg", "bg",
            "kill", "unalias", "unset", "[", "]",
        ];
        for name in builtins {
            if name.starts_with(prefix) {
                completions.push(Pair {
                    display: format!("{} (builtin)", name),
                    replacement: name.to_string(),
                });
            }
        }

        if let Ok(path) = env::var("PATH") {
            for dir in path.split(':') {
                if let Ok(entries) = fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.starts_with(prefix) {
                            if !completions.iter().any(|p| p.replacement == name) {
                                completions.push(Pair {
                                    display: name.clone(),
                                    replacement: name.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }

        completions.sort_by(|a, b| a.replacement.cmp(&b.replacement));
        completions
    }

    fn complete_filename(&self, prefix: &str) -> Vec<Pair> {
        let mut completions = Vec::new();

        let (dir, file_prefix) = if let Some(pos) = prefix.rfind('/') {
            let dir = &prefix[..=pos];
            let file = &prefix[pos + 1..];
            (PathBuf::from(dir), file.to_string())
        } else {
            (PathBuf::from("."), prefix.to_string())
        };

        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with(&file_prefix) {
                    let path = entry.path();
                    let display = if path.is_dir() {
                        format!("{}/", name)
                    } else {
                        name.clone()
                    };
                    let replacement = if prefix.contains('/') {
                        format!("{}{}", &prefix[..=prefix.rfind('/').unwrap()], display)
                    } else {
                        display.clone()
                    };
                    completions.push(Pair {
                        display,
                        replacement,
                    });
                }
            }
        }

        completions.sort_by(|a, b| a.display.cmp(&b.display));
        completions
    }

    fn complete_variable(&self, prefix: &str) -> Vec<Pair> {
        let mut completions = Vec::new();
        let var_prefix = if prefix.starts_with("$") {
            &prefix[1..]
        } else {
            prefix
        };

        for (name, _) in self.shell.variables.iter() {
            if name.starts_with(var_prefix) {
                completions.push(Pair {
                    display: format!("${}", name),
                    replacement: format!("${}", name),
                });
            }
        }

        for (name, _) in env::vars() {
            if name.starts_with(var_prefix) {
                if !completions.iter().any(|p| p.replacement == format!("${}", name)) {
                    completions.push(Pair {
                        display: format!("${}", name),
                        replacement: format!("${}", name),
                    });
                }
            }
        }

        completions.sort_by(|a, b| a.replacement.cmp(&b.replacement));
        completions
    }
}

impl<'a> Completer for ShellCompleter<'a> {
    type Candidate = Pair;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _ctx: &Context<'_>,
    ) -> Result<(usize, Vec<Pair>)> {
        let before_cursor = &line[..pos];
        let words: Vec<&str> = before_cursor.split_whitespace().collect();

        let is_first_word = words.is_empty() || (words.len() == 1 && !before_cursor.ends_with(' '));

        if let Some(last_word) = before_cursor.split_whitespace().last() {
            if last_word.starts_with("$") {
                let start = pos - last_word.len();
                return Ok((start, self.complete_variable(last_word)));
            }

            if !is_first_word && (last_word.contains('/') || !last_word.is_empty()) {
                let start = pos - last_word.len();
                return Ok((start, self.complete_filename(last_word)));
            }
        }

        if is_first_word {
            let prefix = words.last().unwrap_or(&"");
            let start = pos - prefix.len();
            return Ok((start, self.complete_command(prefix)));
        }

        let prefix = if let Some(last) = before_cursor.split_whitespace().last() {
            last
        } else {
            ""
        };
        let start = pos - prefix.len();
        Ok((start, self.complete_filename(prefix)))
    }
}

impl<'a> Highlighter for ShellCompleter<'a> {
    fn highlight_hint<'h>(&self, hint: &'h str) -> Cow<'h, str> {
        Cow::Owned(format!("\x1b[90m{}\x1b[0m", hint))
    }

    fn highlight<'l>(&self, line: &'l str, pos: usize) -> Cow<'l, str> {
        self.highlighter.highlight(line, pos)
    }

    fn highlight_char(&self, line: &str, pos: usize) -> bool {
        self.highlighter.highlight_char(line, pos)
    }
}

impl<'a> Hinter for ShellCompleter<'a> {
    type Hint = String;

    fn hint(&self, line: &str, pos: usize, ctx: &Context<'_>) -> Option<String> {
        self.hinter.hint(line, pos, ctx)
    }
}

impl<'a> rustyline::validate::Validator for ShellCompleter<'a> {}

impl<'a> rustyline::Helper for ShellCompleter<'a> {}
