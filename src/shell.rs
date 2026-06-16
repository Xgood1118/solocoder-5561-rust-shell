use crate::ast::{JobStatus, Token};
use crate::executor::Executor;
use crate::jobs::JobManager;
use crate::lexer::Lexer;
use crate::parser::Parser;
use chrono::Local;
use nix::sys::signal::{kill, Signal};
use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};
use nix::unistd::Pid;
use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::io::FromRawFd;
use std::path::Path;
use std::fmt;

pub struct ShellState {
    pub variables: HashMap<String, String>,
    pub aliases: HashMap<String, String>,
    pub jobs: JobManager,
    pub history: Vec<String>,
    pub positional_args: Vec<String>,
    pub exit_code: i32,
    pub should_exit: bool,
    pub break_flag: bool,
    pub continue_flag: bool,
    pub return_flag: bool,
    pub return_code: i32,
    pub nounset: bool,
    pub xtrace: bool,
    pub interactive: bool,
}

impl ShellState {
    pub fn new(interactive: bool) -> Self {
        let mut variables = HashMap::new();
        variables.insert("PS1".to_string(), "\\u@\\h:\\w\\$ ".to_string());
        variables.insert("IFS".to_string(), " \t\n".to_string());
        variables.insert("PATH".to_string(), env::var("PATH").unwrap_or_default());
        variables.insert("HOME".to_string(), env::var("HOME").unwrap_or_default());
        variables.insert("USER".to_string(), env::var("USER").unwrap_or_default());
        variables.insert(
            "PWD".to_string(),
            env::current_dir().unwrap().to_string_lossy().to_string(),
        );

        ShellState {
            variables,
            aliases: HashMap::new(),
            jobs: JobManager::new(),
            history: Vec::new(),
            positional_args: Vec::new(),
            exit_code: 0,
            should_exit: false,
            break_flag: false,
            continue_flag: false,
            return_flag: false,
            return_code: 0,
            nounset: false,
            xtrace: false,
            interactive,
        }
    }

    pub fn init(&mut self) -> Result<(), String> {
        self.load_history()?;
        self.load_aliases()?;
        self.load_shellrc()?;
        Ok(())
    }

    fn load_shellrc(&mut self) -> Result<(), String> {
        let home = env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let rc_path = Path::new(&home).join(".shellrc");

        if rc_path.exists() {
            let content = fs::read_to_string(&rc_path)
                .map_err(|e| format!("Failed to read .shellrc: {}", e))?;

            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Err(e) = self.execute_line(line) {
                    eprintln!("{}", e);
                }
            }
        }
        Ok(())
    }

    pub fn load_history(&mut self) -> Result<(), String> {
        let home = env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let hist_path = Path::new(&home).join(".shell_history");

        if hist_path.exists() {
            let file = File::open(&hist_path)
                .map_err(|e| format!("Failed to open history file: {}", e))?;
            let reader = BufReader::new(file);

            for line in reader.lines() {
                match line {
                    Ok(line) => self.history.push(line),
                    Err(e) => eprintln!("Failed to read history: {}", e),
                }
            }
        }
        Ok(())
    }

    pub fn save_history(&self) -> Result<(), String> {
        let home = env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let hist_path = Path::new(&home).join(".shell_history");

        let mut file = File::create(&hist_path)
            .map_err(|e| format!("Failed to create history file: {}", e))?;

        for line in &self.history {
            writeln!(file, "{}", line).map_err(|e| format!("Failed to write history: {}", e))?;
        }
        Ok(())
    }

    pub fn load_aliases(&mut self) -> Result<(), String> {
        let home = env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let rc_path = Path::new(&home).join(".shellrc");

        if rc_path.exists() {
            let content = fs::read_to_string(&rc_path)
                .map_err(|e| format!("Failed to read .shellrc: {}", e))?;

            for line in content.lines() {
                let line = line.trim();
                if line.starts_with("alias ") {
                    let rest = &line[6..];
                    if let Some(pos) = rest.find('=') {
                        let name = rest[..pos].trim();
                        let cmd = rest[pos + 1..].trim().trim_matches('\'').trim_matches('"');
                        self.aliases.insert(name.to_string(), cmd.to_string());
                    }
                }
            }
        }
        Ok(())
    }

    pub fn save_aliases(&self) -> Result<(), String> {
        let home = env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let rc_path = Path::new(&home).join(".shellrc");

        let mut content = if rc_path.exists() {
            fs::read_to_string(&rc_path).unwrap_or_default()
        } else {
            String::new()
        };

        let mut new_content = String::new();
        for line in content.lines() {
            if !line.starts_with("alias ") {
                new_content.push_str(line);
                new_content.push('\n');
            }
        }

        use fmt::Write;
        for (name, cmd) in &self.aliases {
            writeln!(new_content, "alias {}='{}'", name, cmd).unwrap();
        }

        fs::write(&rc_path, new_content)
            .map_err(|e| format!("Failed to write .shellrc: {}", e))?;
        Ok(())
    }

    pub fn add_to_history(&mut self, line: &str) {
        let line = line.trim();
        if !line.is_empty() {
            self.history.push(line.to_string());
            if self.history.len() > 1000 {
                self.history.remove(0);
            }
        }
    }

    pub fn expand_history(&mut self, line: &str) -> Result<String, String> {
        let mut result = String::new();
        let mut chars = line.chars().peekable();

        while let Some(c) = chars.next() {
            if c == '!' {
                if let Some(&next) = chars.peek() {
                    match next {
                        '!' => {
                            chars.next();
                            if self.history.is_empty() {
                                return Err("No history".to_string());
                            }
                            let last = self.history.last().unwrap().clone();
                            result.push_str(&last);
                            eprintln!("{}", last);
                        }
                        '0'..='9' => {
                            let mut n = String::new();
                            n.push(next);
                            chars.next();
                            while let Some(&d) = chars.peek() {
                                if d.is_ascii_digit() {
                                    n.push(d);
                                    chars.next();
                                } else {
                                    break;
                                }
                            }
                            let idx: usize = n.parse().map_err(|e| format!("Invalid history number: {}", e))?;
                            if idx == 0 || idx > self.history.len() {
                                return Err(format!("No such history entry: {}", idx));
                            }
                            let entry = &self.history[idx - 1];
                            result.push_str(entry);
                            eprintln!("{}", entry);
                        }
                        _ if next.is_alphanumeric() => {
                            let mut prefix = String::new();
                            while let Some(&d) = chars.peek() {
                                if d.is_alphanumeric() || d == '_' || d == '-' {
                                    prefix.push(d);
                                    chars.next();
                                } else {
                                    break;
                                }
                            }
                            let mut found = None;
                            for entry in self.history.iter().rev() {
                                if entry.starts_with(&prefix) {
                                    found = Some(entry.clone());
                                    break;
                                }
                            }
                            match found {
                                Some(entry) => {
                                    result.push_str(&entry);
                                    eprintln!("{}", entry);
                                }
                                None => {
                                    return Err(format!("No history entry starting with: {}", prefix));
                                }
                            }
                        }
                        _ => {
                            result.push(c);
                        }
                    }
                } else {
                    result.push(c);
                }
            } else {
                result.push(c);
            }
        }

        Ok(result)
    }

    pub fn execute_line(&mut self, line: &str) -> Result<i32, String> {
        let line = self.expand_aliases(line)?;
        let line = self.expand_history(&line)?;

        if self.xtrace {
            eprintln!("+ {}", line);
        }

        let mut lexer = Lexer::new(&line);
        let tokens = lexer.tokenize();

        if tokens.len() <= 1 || (tokens.len() == 2 && tokens[0] == Token::Semicolon) {
            return Ok(0);
        }

        let mut parser = Parser::new(tokens);
        let expr = parser.parse()?;

        self.break_flag = false;
        self.continue_flag = false;
        self.return_flag = false;

        let status = Executor::execute(self, &expr)?;
        self.exit_code = status;
        Ok(status)
    }

    fn expand_aliases(&self, line: &str) -> Result<String, String> {
        let mut result = String::new();
        let mut words: Vec<&str> = line.split_whitespace().collect();

        if !words.is_empty() {
            if let Some(alias) = self.aliases.get(words[0]) {
                words[0] = alias;
            }
        }

        result.push_str(&words.join(" "));
        Ok(result)
    }

    pub fn generate_prompt(&self) -> String {
        let ps1 = self.variables.get("PS1").cloned().unwrap_or_else(|| "\\$ ".to_string());
        let mut result = String::new();
        let mut chars = ps1.chars().peekable();

        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(&next) = chars.peek() {
                    chars.next();
                    match next {
                        'u' => {
                            let user = self.variables.get("USER").cloned().unwrap_or_default();
                            result.push_str(&format!("\x1b[32m{}\x1b[0m", user));
                        }
                        'h' => {
                            let hostname = hostname::get()
                                .map(|h| h.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let hostname = hostname.split('.').next().unwrap_or(&hostname);
                            result.push_str(&format!("\x1b[32m{}\x1b[0m", hostname));
                        }
                        'w' => {
                            let pwd = self.variables.get("PWD").cloned().unwrap_or_default();
                            let home = self.variables.get("HOME").cloned().unwrap_or_default();
                            let display = if pwd.starts_with(&home) {
                                format!("~{}", &pwd[home.len()..])
                            } else {
                                pwd
                            };
                            result.push_str(&format!("\x1b[34m{}\x1b[0m", display));
                        }
                        'W' => {
                            let pwd = self.variables.get("PWD").cloned().unwrap_or_default();
                            let display = Path::new(&pwd)
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            result.push_str(&format!("\x1b[34m{}\x1b[0m", display));
                        }
                        'd' => {
                            let now = Local::now();
                            result.push_str(&now.format("%a %b %d").to_string());
                        }
                        't' => {
                            let now = Local::now();
                            result.push_str(&now.format("%H:%M:%S").to_string());
                        }
                        'T' => {
                            let now = Local::now();
                            result.push_str(&now.format("%I:%M:%S %p").to_string());
                        }
                        '@' => {
                            let now = Local::now();
                            result.push_str(&now.format("%I:%M %p").to_string());
                        }
                        'v' => {
                            result.push_str("1.0.0");
                        }
                        '\\' => {
                            result.push('\\');
                        }
                        '$' => {
                            if nix::unistd::getuid().is_root() {
                                result.push('#');
                            } else {
                                result.push('$');
                            }
                        }
                        '?' => {
                            result.push_str(&self.exit_code.to_string());
                        }
                        '[' | ']' => {}
                        _ => {
                            result.push(next);
                        }
                    }
                } else {
                    result.push(c);
                }
            } else {
                result.push(c);
            }
        }

        result.push(' ');
        result
    }

    pub fn execute_subshell(&mut self, cmd: &str) -> Result<String, String> {
        let (read_fd, write_fd) = nix::unistd::pipe()
            .map_err(|e| format!("pipe: {}", e))?;

        match unsafe { nix::unistd::fork() } {
            Ok(nix::unistd::ForkResult::Parent { child }) => {
                unsafe { nix::libc::close(write_fd) };
                
                let mut output = String::new();
                let mut file = unsafe { std::fs::File::from_raw_fd(read_fd) };
                file.read_to_string(&mut output)
                    .map_err(|e| format!("read: {}", e))?;
                
                let mut status = 0;
                loop {
                    match waitpid(child, Some(WaitPidFlag::WNOHANG)) {
                        Ok(WaitStatus::Exited(_, s)) => {
                            status = s;
                            break;
                        }
                        Ok(WaitStatus::StillAlive) => {
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        Ok(_) => break,
                        Err(_) => break,
                    }
                }
                
                Ok(output)
            }
            Ok(nix::unistd::ForkResult::Child) => {
                unsafe { nix::libc::close(read_fd) };
                nix::unistd::dup2(write_fd, 1).map_err(|e| format!("dup2: {}", e))?;
                unsafe { nix::libc::close(write_fd) };
                
                let result = self.execute_line(cmd);
                let status = match result {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("{}", e);
                        1
                    }
                };
                std::process::exit(status);
            }
            Err(e) => Err(format!("fork: {}", e)),
        }
    }

    pub fn wait_for_foreground_job(&mut self) -> Result<i32, String> {
        use nix::sys::wait::WaitPidFlag;

        let mut last_status = 0;

        loop {
            let fg_job = self.jobs.get_foreground_job().cloned();
            match fg_job {
                Some(job) => {
                    match waitpid(Pid::from_raw(job.pid), Some(WaitPidFlag::WUNTRACED)) {
                        Ok(WaitStatus::Exited(pid, status)) => {
                            self.jobs.update_job_status(pid.as_raw(), JobStatus::Done);
                            if job.foreground {
                                self.jobs.remove_job(job.id);
                                last_status = status;
                                break;
                            }
                        }
                        Ok(WaitStatus::Signaled(pid, signal, _)) => {
                            self.jobs.update_job_status(pid.as_raw(), JobStatus::Killed);
                            if job.foreground {
                                self.jobs.remove_job(job.id);
                                last_status = 128 + signal as i32;
                                break;
                            }
                            eprintln!("\nTerminated by signal {}", signal as i32);
                        }
                        Ok(WaitStatus::Stopped(pid, _)) => {
                            self.jobs.update_job_status(pid.as_raw(), JobStatus::Stopped);
                            if let Some(j) = self.jobs.get_job_by_pid(pid.as_raw()) {
                                eprintln!("\n[{}] Stopped  {}", j.id, j.cmd);
                            }
                            break;
                        }
                        Ok(_) => {}
                        Err(e) => {
                            if let nix::Error::Sys(code) = e {
                                if code as i32 == 10 {
                                    break;
                                }
                            }
                            return Err(format!("waitpid: {}", e));
                        }
                    }
                }
                None => break,
            }
        }

        self.reap_zombies();
        Ok(last_status)
    }

    pub fn reap_zombies(&mut self) {
        use nix::sys::wait::WaitPidFlag;

        loop {
            match waitpid(Pid::from_raw(-1), Some(WaitPidFlag::WNOHANG | WaitPidFlag::WUNTRACED)) {
                Ok(WaitStatus::Exited(pid, _)) => {
                    self.jobs.update_job_status(pid.as_raw(), JobStatus::Done);
                }
                Ok(WaitStatus::Signaled(pid, _, _)) => {
                    self.jobs.update_job_status(pid.as_raw(), JobStatus::Killed);
                }
                Ok(WaitStatus::Stopped(pid, _)) => {
                    self.jobs.update_job_status(pid.as_raw(), JobStatus::Stopped);
                }
                Ok(WaitStatus::StillAlive) | Ok(_) => break,
                Err(_) => break,
            }
        }
    }

    pub fn handle_sigint(&mut self) {
        if let Some(job) = self.jobs.get_foreground_job() {
            let pid = job.pid;
            let _ = kill(Pid::from_raw(pid), Signal::SIGINT);
        }
    }

    pub fn handle_sigtstp(&mut self) {
        if let Some(job) = self.jobs.get_foreground_job() {
            let pid = job.pid;
            let _ = kill(Pid::from_raw(pid), Signal::SIGTSTP);
        }
    }
}
