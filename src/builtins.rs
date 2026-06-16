use crate::shell::ShellState;
use nix::sys::signal::{kill, Signal};
use nix::unistd::Pid;
use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub struct Builtins;

impl Builtins {
    pub fn get(name: &str) -> Option<fn(&mut ShellState, &[String]) -> Result<i32, String>> {
        match name {
            "cd" => Some(Builtins::cd),
            "echo" => Some(Builtins::echo),
            "export" => Some(Builtins::export),
            "alias" => Some(Builtins::alias),
            "source" => Some(Builtins::source),
            "type" => Some(Builtins::type_cmd),
            "jobs" => Some(Builtins::jobs),
            "history" => Some(Builtins::history),
            "read" => Some(Builtins::read),
            "test" => Some(Builtins::test),
            "umask" => Some(Builtins::umask),
            "times" => Some(Builtins::times),
            "exit" => Some(Builtins::exit),
            "pwd" => Some(Builtins::pwd),
            "true" => Some(Builtins::true_cmd),
            "false" => Some(Builtins::false_cmd),
            "break" => Some(Builtins::break_cmd),
            "continue" => Some(Builtins::continue_cmd),
            "return" => Some(Builtins::return_cmd),
            "set" => Some(Builtins::set),
            "shift" => Some(Builtins::shift),
            "wait" => Some(Builtins::wait),
            "fg" => Some(Builtins::fg),
            "bg" => Some(Builtins::bg),
            "kill" => Some(Builtins::kill),
            "unalias" => Some(Builtins::unalias),
            "unset" => Some(Builtins::unset),
            _ => None,
        }
    }

    fn cd(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let target = if args.len() < 2 {
            std::env::var("HOME").map_err(|_| "HOME not set".to_string())?
        } else {
            args[1].clone()
        };

        let path = Path::new(&target);
        env::set_current_dir(path)
            .map(|_| {
                shell.variables.insert(
                    "PWD".to_string(),
                    env::current_dir().unwrap().to_string_lossy().to_string(),
                );
                0
            })
            .map_err(|e| format!("cd: {}: {}", target, e))
    }

    fn echo(_shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let mut newline = true;
        let mut start = 1;

        if args.len() > 1 && args[1] == "-n" {
            newline = false;
            start = 2;
        }

        let output = args[start..].join(" ");
        if newline {
            println!("{}", output);
        } else {
            print!("{}", output);
            io::stdout().flush().unwrap();
        }
        Ok(0)
    }

    fn export(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        if args.len() < 2 {
            for (key, val) in &shell.variables {
                println!("{}={}", key, val);
            }
            return Ok(0);
        }

        for arg in &args[1..] {
            if let Some(pos) = arg.find('=') {
                let key = &arg[..pos];
                let val = &arg[pos + 1..];
                shell.variables.insert(key.to_string(), val.to_string());
                std::env::set_var(key, val);
            } else {
                if let Some(val) = shell.variables.get(arg) {
                    std::env::set_var(arg, val);
                }
            }
        }
        Ok(0)
    }

    fn alias(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        if args.len() < 2 {
            let mut aliases: Vec<_> = shell.aliases.iter().collect();
            aliases.sort_by_key(|(k, _)| *k);
            for (name, cmd) in aliases {
                println!("alias {}='{}'", name, cmd);
            }
            return Ok(0);
        }

        for arg in &args[1..] {
            if let Some(pos) = arg.find('=') {
                let name = &arg[..pos];
                let cmd = &arg[pos + 1..];
                let cmd = cmd.trim_matches('\'').trim_matches('"').to_string();
                shell.aliases.insert(name.to_string(), cmd);
                shell.save_aliases()?;
            } else {
                if let Some(cmd) = shell.aliases.get(arg) {
                    println!("alias {}='{}'", arg, cmd);
                } else {
                    return Err(format!("alias: {}: not found", arg));
                }
            }
        }
        Ok(0)
    }

    fn unalias(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        if args.len() < 2 {
            return Err("unalias: usage: unalias name".to_string());
        }

        for arg in &args[1..] {
            if shell.aliases.remove(arg).is_none() {
                return Err(format!("unalias: {}: not found", arg));
            }
        }
        shell.save_aliases()?;
        Ok(0)
    }

    fn source(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        if args.len() < 2 {
            return Err("source: usage: source filename".to_string());
        }

        let path = Path::new(&args[1]);
        let content = fs::read_to_string(path)
            .map_err(|e| format!("source: {}: {}", args[1], e))?;

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Err(e) = shell.execute_line(line) {
                eprintln!("{}", e);
            }
        }
        Ok(0)
    }

    fn type_cmd(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        if args.len() < 2 {
            return Err("type: usage: type name".to_string());
        }

        let name = &args[1];
        if Builtins::get(name).is_some() {
            println!("{} is a shell builtin", name);
        } else if shell.aliases.contains_key(name) {
            println!("{} is aliased to `{}'", name, shell.aliases.get(name).unwrap());
        } else if let Ok(path) = which::which(name) {
            println!("{} is {}", name, path.to_string_lossy());
        } else {
            println!("{} not found", name);
            return Ok(1);
        }
        Ok(0)
    }

    fn jobs(shell: &mut ShellState, _args: &[String]) -> Result<i32, String> {
        for job in shell.jobs.list_jobs() {
            println!(
                "[{}] {}  {}  {}",
                job.id,
                job.status_str(),
                job.pid,
                job.cmd
            );
        }
        Ok(0)
    }

    fn history(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let count = if args.len() > 1 {
            args[1]
                .parse::<usize>()
                .map_err(|e| format!("history: {}: {}", args[1], e))?
        } else {
            shell.history.len()
        };

        let start = if shell.history.len() > count {
            shell.history.len() - count
        } else {
            0
        };

        for (i, line) in shell.history[start..].iter().enumerate() {
            println!("  {}  {}", start + i + 1, line);
        }
        Ok(0)
    }

    fn read(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let var_name = if args.len() > 1 {
            args[1].clone()
        } else {
            "REPLY".to_string()
        };

        let mut input = String::new();
        io::stdin()
            .read_line(&mut input)
            .map_err(|e| format!("read: {}", e))?;

        let input = input.trim_end_matches('\n').to_string();
        shell.variables.insert(var_name, input);
        Ok(0)
    }

    fn test(_shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        if args.len() < 2 {
            return Ok(1);
        }

        let args = if args[args.len() - 1] == "]" {
            &args[1..args.len() - 1]
        } else {
            &args[1..]
        };

        if args.is_empty() {
            return Ok(1);
        }

        let result = match args.len() {
            1 => !args[0].is_empty(),
            2 => match args[0].as_str() {
                "-d" => Path::new(&args[1]).is_dir(),
                "-f" => Path::new(&args[1]).is_file(),
                "-e" => Path::new(&args[1]).exists(),
                "-r" => Path::new(&args[1]).metadata().map(|m| m.permissions().readonly()).unwrap_or(false),
                "-w" => Path::new(&args[1]).metadata().map(|m| !m.permissions().readonly()).unwrap_or(false),
                "-x" => Path::new(&args[1]).metadata().map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false),
                "-z" => args[1].is_empty(),
                "-n" => !args[1].is_empty(),
                "!" => args[1].is_empty(),
                _ => return Err(format!("test: unknown operator: {}", args[0])),
            },
            3 => match args[1].as_str() {
                "=" => args[0] == args[2],
                "!=" => args[0] != args[2],
                "<" => args[0] < args[2],
                ">" => args[0] > args[2],
                "-eq" => {
                    let a: i64 = args[0].parse().unwrap_or(0);
                    let b: i64 = args[2].parse().unwrap_or(0);
                    a == b
                }
                "-ne" => {
                    let a: i64 = args[0].parse().unwrap_or(0);
                    let b: i64 = args[2].parse().unwrap_or(0);
                    a != b
                }
                "-lt" => {
                    let a: i64 = args[0].parse().unwrap_or(0);
                    let b: i64 = args[2].parse().unwrap_or(0);
                    a < b
                }
                "-gt" => {
                    let a: i64 = args[0].parse().unwrap_or(0);
                    let b: i64 = args[2].parse().unwrap_or(0);
                    a > b
                }
                "-le" => {
                    let a: i64 = args[0].parse().unwrap_or(0);
                    let b: i64 = args[2].parse().unwrap_or(0);
                    a <= b
                }
                "-ge" => {
                    let a: i64 = args[0].parse().unwrap_or(0);
                    let b: i64 = args[2].parse().unwrap_or(0);
                    a >= b
                }
                _ => return Err(format!("test: unknown operator: {}", args[1])),
            },
            _ => return Err("test: too many arguments".to_string()),
        };

        Ok(if result { 0 } else { 1 })
    }

    fn umask(_shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        use nix::sys::stat::Mode;

        if args.len() > 1 {
            let mask = u32::from_str_radix(&args[1], 8)
                .map_err(|e| format!("umask: {}: {}", args[1], e))?;
            let mode = Mode::from_bits_truncate(mask);
            nix::sys::stat::umask(mode);
            Ok(0)
        } else {
            let current = nix::sys::stat::umask(Mode::empty());
            println!("{:03o}", current.bits() & 0o777);
            Ok(0)
        }
    }

    fn times(_shell: &mut ShellState, _args: &[String]) -> Result<i32, String> {
        use nix::sys::resource::{getrusage, UsageWho};

        let self_usage = getrusage(UsageWho::RUSAGE_SELF).map_err(|e| format!("times: {}", e))?;
        let children_usage = getrusage(UsageWho::RUSAGE_CHILDREN).map_err(|e| format!("times: {}", e))?;

        let self_user = self_usage.user_time();
        let self_sys = self_usage.system_time();
        let child_user = children_usage.user_time();
        let child_sys = children_usage.system_time();

        println!(
            "{}.{:02} {}.{:02} {}.{:02} {}.{:02}",
            self_user.tv_sec,
            self_user.tv_usec / 10000,
            self_sys.tv_sec,
            self_sys.tv_usec / 10000,
            child_user.tv_sec,
            child_user.tv_usec / 10000,
            child_sys.tv_sec,
            child_sys.tv_usec / 10000
        );
        Ok(0)
    }

    fn exit(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let code = if args.len() > 1 {
            args[1].parse::<i32>().unwrap_or(0)
        } else {
            0
        };
        shell.exit_code = code;
        shell.should_exit = true;
        Ok(code)
    }

    fn pwd(_shell: &mut ShellState, _args: &[String]) -> Result<i32, String> {
        match env::current_dir() {
            Ok(path) => {
                println!("{}", path.to_string_lossy());
                Ok(0)
            }
            Err(e) => Err(format!("pwd: {}", e)),
        }
    }

    fn true_cmd(_shell: &mut ShellState, _args: &[String]) -> Result<i32, String> {
        Ok(0)
    }

    fn false_cmd(_shell: &mut ShellState, _args: &[String]) -> Result<i32, String> {
        Ok(1)
    }

    fn break_cmd(shell: &mut ShellState, _args: &[String]) -> Result<i32, String> {
        shell.break_flag = true;
        Ok(0)
    }

    fn continue_cmd(shell: &mut ShellState, _args: &[String]) -> Result<i32, String> {
        shell.continue_flag = true;
        Ok(0)
    }

    fn return_cmd(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let code = if args.len() > 1 {
            args[1].parse::<i32>().unwrap_or(0)
        } else {
            0
        };
        shell.return_flag = true;
        shell.return_code = code;
        Ok(code)
    }

    fn set(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        if args.len() < 2 {
            let mut vars: Vec<_> = shell.variables.iter().collect();
            vars.sort_by_key(|(k, _)| *k);
            for (key, val) in vars {
                println!("{}={}", key, val);
            }
            return Ok(0);
        }

        for arg in &args[1..] {
            match arg.as_str() {
                "-u" => shell.nounset = true,
                "+u" => shell.nounset = false,
                "-x" => shell.xtrace = true,
                "+x" => shell.xtrace = false,
                _ => {
                    if let Some(pos) = arg.find('=') {
                        let key = &arg[..pos];
                        let val = &arg[pos + 1..];
                        shell.variables.insert(key.to_string(), val.to_string());
                    }
                }
            }
        }
        Ok(0)
    }

    fn unset(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        for arg in &args[1..] {
            shell.variables.remove(arg);
            std::env::remove_var(arg);
        }
        Ok(0)
    }

    fn shift(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let n = if args.len() > 1 {
            args[1].parse::<usize>().unwrap_or(1)
        } else {
            1
        };

        if n > shell.positional_args.len() {
            return Err("shift: shift count out of range".to_string());
        }

        shell.positional_args.drain(0..n);
        Ok(0)
    }

    fn wait(shell: &mut ShellState, _args: &[String]) -> Result<i32, String> {
        use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};

        let jobs: Vec<usize> = shell.jobs.list_jobs().iter().map(|j| j.id).collect();
        for job_id in jobs {
            if let Some(job) = shell.jobs.get_job(job_id) {
                let pid = Pid::from_raw(job.pid);
                match waitpid(pid, Some(WaitPidFlag::WUNTRACED)) {
                    Ok(WaitStatus::Exited(_, _)) => {
                        shell.jobs.update_job_status(job.pid, crate::ast::JobStatus::Done);
                    }
                    Ok(WaitStatus::Signaled(_, _, _)) => {
                        shell.jobs.update_job_status(job.pid, crate::ast::JobStatus::Killed);
                    }
                    Ok(_) => {}
                    Err(_) => {}
                }
            }
        }
        shell.jobs.cleanup_completed_jobs();
        Ok(0)
    }

    fn fg(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let job_id = if args.len() > 1 {
            let arg = &args[1];
            if arg.starts_with('%') {
                arg[1..].parse::<usize>().map_err(|e| format!("fg: {}", e))?
            } else {
                arg.parse::<usize>().map_err(|e| format!("fg: {}", e))?
            }
        } else {
            shell
                .jobs
                .list_jobs()
                .last()
                .map(|j| j.id)
                .ok_or_else(|| "fg: no current job".to_string())?
        };

        shell.jobs.bring_to_foreground(job_id)?;
        shell.wait_for_foreground_job()
    }

    fn bg(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        let job_id = if args.len() > 1 {
            let arg = &args[1];
            if arg.starts_with('%') {
                arg[1..].parse::<usize>().map_err(|e| format!("bg: {}", e))?
            } else {
                arg.parse::<usize>().map_err(|e| format!("bg: {}", e))?
            }
        } else {
            shell
                .jobs
                .list_jobs()
                .iter()
                .find(|j| j.status == crate::ast::JobStatus::Stopped)
                .map(|j| j.id)
                .ok_or_else(|| "bg: no stopped job".to_string())?
        };

        let job = shell.jobs.get_job(job_id).unwrap().clone();
        shell.jobs.send_to_background(job_id)?;
        eprintln!("[{}] {}  {}", job.id, job.status_str(), job.cmd);
        Ok(0)
    }

    fn kill(shell: &mut ShellState, args: &[String]) -> Result<i32, String> {
        if args.len() < 2 {
            return Err("kill: usage: kill [-signal] pid|%job".to_string());
        }

        let mut signal = Signal::SIGTERM;
        let mut arg_idx = 1;

        if args[1].starts_with('-') {
            let sig_name = &args[1][1..];
            signal = match sig_name.to_uppercase().as_str() {
                "HUP" | "1" => Signal::SIGHUP,
                "INT" | "2" => Signal::SIGINT,
                "QUIT" | "3" => Signal::SIGQUIT,
                "KILL" | "9" => Signal::SIGKILL,
                "TERM" | "15" => Signal::SIGTERM,
                "STOP" | "19" => Signal::SIGSTOP,
                "CONT" | "18" => Signal::SIGCONT,
                _ => return Err(format!("kill: unknown signal: {}", sig_name)),
            };
            arg_idx = 2;
        }

        if args.len() <= arg_idx {
            return Err("kill: missing argument".to_string());
        }

        let target = &args[arg_idx];
        if target.starts_with('%') {
            let job_id = target[1..]
                .parse::<usize>()
                .map_err(|e| format!("kill: {}", e))?;
            shell.jobs.kill_job(job_id, signal)?;
        } else {
            let pid = target
                .parse::<i32>()
                .map_err(|e| format!("kill: {}", e))?;
            kill(Pid::from_raw(pid), signal).map_err(|e| format!("kill: {}", e))?;
        }
        Ok(0)
    }
}
