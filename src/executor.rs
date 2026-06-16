use crate::ast::{Command, Expression, JobStatus, Pipeline, PipelineItem, Redirection, RedirectionOp};
use crate::builtins::Builtins;
use crate::expander::Expander;
use crate::shell::ShellState;
use nix::fcntl::{open, OFlag};
use nix::libc;
use nix::sys::signal::{kill, Signal};
use nix::sys::stat::Mode;
use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};
use nix::unistd::{dup2, execvp, fork, getpid, pipe, setpgid, tcsetpgrp, ForkResult, Pid};
use std::ffi::CString;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};
use std::path::Path;

pub struct Executor;

impl Executor {
    pub fn execute(shell: &mut ShellState, expr: &Expression) -> Result<i32, String> {
        match expr {
            Expression::List(exprs) => {
                let mut last_status = 0;
                for expr in exprs {
                    last_status = Executor::execute(shell, expr)?;
                    if shell.break_flag || shell.continue_flag || shell.return_flag {
                        break;
                    }
                }
                Ok(last_status)
            }
            Expression::And(left, right) => {
                let status = Executor::execute(shell, left)?;
                if status == 0 {
                    Executor::execute(shell, right)
                } else {
                    Ok(status)
                }
            }
            Expression::Or(left, right) => {
                let status = Executor::execute(shell, left)?;
                if status != 0 {
                    Executor::execute(shell, right)
                } else {
                    Ok(status)
                }
            }
            Expression::Assignment(name, value) => {
                let mut expander = Expander::new(shell);
                let expanded = expander.expand_string(value)?;
                shell.variables.insert(name.clone(), expanded);
                Ok(0)
            }
            Expression::Pipeline(pipeline) => Executor::execute_pipeline(shell, pipeline),
        }
    }

    fn execute_pipeline(shell: &mut ShellState, pipeline: &Pipeline) -> Result<i32, String> {
        if pipeline.items.is_empty() {
            return Ok(0);
        }

        let mut pipes: Vec<(RawFd, RawFd)> = Vec::new();
        for _ in 0..pipeline.items.len() - 1 {
            let (read_fd, write_fd) = pipe().map_err(|e| format!("pipe: {}", e))?;
            pipes.push((read_fd, write_fd));
        }

        let mut child_pids = Vec::new();
        let mut last_status = 0;
        let mut cmd_str = String::new();

        for (i, item) in pipeline.items.iter().enumerate() {
            let stdin_fd = if i > 0 {
                Some(pipes[i - 1].0)
            } else {
                None
            };
            let stdout_fd = if i < pipeline.items.len() - 1 {
                Some(pipes[i].1)
            } else {
                None
            };

            cmd_str = match item {
                PipelineItem::Command(cmd) => cmd.args.join(" "),
                PipelineItem::Subshell(_) => "(subshell)".to_string(),
            };

            match unsafe { fork() } {
                Ok(ForkResult::Parent { child }) => {
                    child_pids.push(child);

                    if let (Some(read), Some(write)) = (stdin_fd, stdout_fd) {
                        unsafe {
                            libc::close(read);
                            libc::close(write);
                        }
                    } else if let Some(read) = stdin_fd {
                        unsafe {
                            libc::close(read);
                        }
                    } else if let Some(write) = stdout_fd {
                        unsafe {
                            libc::close(write);
                        }
                    }

                    if i == 0 {
                        setpgid(child, child).ok();
                    } else {
                        setpgid(child, child_pids[0]).ok();
                    }
                }
                Ok(ForkResult::Child) => {
                    setpgid(Pid::this(), if i == 0 { Pid::this() } else { child_pids[0] }).ok();

                    if let Some(read) = stdin_fd {
                        dup2(read, 0).map_err(|e| format!("dup2: {}", e))?;
                        unsafe { libc::close(read) };
                    }
                    if let Some(write) = stdout_fd {
                        dup2(write, 1).map_err(|e| format!("dup2: {}", e))?;
                        unsafe { libc::close(write) };
                    }

                    for (read, write) in &pipes {
                        if Some(*read) != stdin_fd {
                            unsafe { libc::close(*read) };
                        }
                        if Some(*write) != stdout_fd {
                            unsafe { libc::close(*write) };
                        }
                    }

                    match item {
                        PipelineItem::Command(cmd) => {
                            Executor::execute_child_command(shell, cmd)?;
                        }
                        PipelineItem::Subshell(expr) => {
                            let status = Executor::execute(shell, expr)?;
                            std::process::exit(status);
                        }
                    }
                }
                Err(e) => return Err(format!("fork: {}", e)),
            }
        }

        for (read, write) in &pipes {
            unsafe {
                libc::close(*read);
                libc::close(*write);
            }
        }

        let foreground = !pipeline.background;
        let pgid = if !child_pids.is_empty() {
            child_pids[0]
        } else {
            Pid::from_raw(0)
        };

        if foreground && !child_pids.is_empty() {
            tcsetpgrp(0, pgid).ok();

            for &pid in &child_pids {
                if pid == child_pids[child_pids.len() - 1] {
                    shell.jobs.add_job(pid.as_raw(), cmd_str.clone(), true);
                } else {
                    shell.jobs.add_job(pid.as_raw(), cmd_str.clone(), false);
                }
            }

            last_status = shell.wait_for_foreground_job()?;

            tcsetpgrp(0, Pid::this()).ok();
        } else if !child_pids.is_empty() {
            for &pid in &child_pids {
                let job_id = shell.jobs.add_job(pid.as_raw(), cmd_str.clone(), false);
                if pid == child_pids[0] {
                    eprintln!("[{}] {}", job_id, pid);
                }
            }
        }

        shell.jobs.cleanup_completed_jobs();
        Ok(last_status)
    }

    fn execute_child_command(shell: &mut ShellState, cmd: &Command) -> Result<i32, String> {
        if cmd.args.is_empty() {
            std::process::exit(0);
        }

        let mut expander = Expander::new(shell);
        let mut expanded_args = Vec::new();

        for arg in &cmd.args {
            let expanded = expander.expand(arg)?;
            expanded_args.extend(expanded);
        }

        if expanded_args.is_empty() {
            std::process::exit(0);
        }

        for redir in &cmd.redirections {
            Executor::apply_redirection(redir)?;
        }

        if let Some(builtin) = Builtins::get(&expanded_args[0]) {
            let status = builtin(shell, &expanded_args)?;
            std::process::exit(status);
        }

        let cmd_path = if expanded_args[0].contains('/') {
            Path::new(&expanded_args[0]).to_path_buf()
        } else {
            which::which(&expanded_args[0])
                .map_err(|e| format!("{}: command not found", expanded_args[0]))?
        };

        let c_args: Vec<CString> = expanded_args
            .iter()
            .map(|s| CString::new(s.as_str()).unwrap())
            .collect();

        execvp(&CString::new(cmd_path.to_string_lossy().as_ref()).unwrap(), &c_args)
            .map_err(|e| format!("{}: {}", expanded_args[0], e))?;

        unreachable!()
    }

    fn apply_redirection(redir: &Redirection) -> Result<(), String> {
        match redir.op {
            RedirectionOp::Output => {
                let fd = open(
                    &redir.filename,
                    OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_TRUNC,
                    Mode::S_IRUSR | Mode::S_IWUSR | Mode::S_IRGRP | Mode::S_IROTH,
                )
                .map_err(|e| format!("{}: {}", redir.filename, e))?;
                dup2(fd, redir.fd).map_err(|e| format!("dup2: {}", e))?;
                unsafe { libc::close(fd) };
            }
            RedirectionOp::Append => {
                let fd = open(
                    &redir.filename,
                    OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_APPEND,
                    Mode::S_IRUSR | Mode::S_IWUSR | Mode::S_IRGRP | Mode::S_IROTH,
                )
                .map_err(|e| format!("{}: {}", redir.filename, e))?;
                dup2(fd, redir.fd).map_err(|e| format!("dup2: {}", e))?;
                unsafe { libc::close(fd) };
            }
            RedirectionOp::Input => {
                let fd = open(&redir.filename, OFlag::O_RDONLY, Mode::empty())
                    .map_err(|e| format!("{}: {}", redir.filename, e))?;
                dup2(fd, redir.fd).map_err(|e| format!("dup2: {}", e))?;
                unsafe { libc::close(fd) };
            }
            RedirectionOp::Stderr => {
                let fd = open(
                    &redir.filename,
                    OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_TRUNC,
                    Mode::S_IRUSR | Mode::S_IWUSR | Mode::S_IRGRP | Mode::S_IROTH,
                )
                .map_err(|e| format!("{}: {}", redir.filename, e))?;
                dup2(fd, 2).map_err(|e| format!("dup2: {}", e))?;
                unsafe { libc::close(fd) };
            }
            RedirectionOp::All => {
                let fd = open(
                    &redir.filename,
                    OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_TRUNC,
                    Mode::S_IRUSR | Mode::S_IWUSR | Mode::S_IRGRP | Mode::S_IROTH,
                )
                .map_err(|e| format!("{}: {}", redir.filename, e))?;
                dup2(fd, 1).map_err(|e| format!("dup2: {}", e))?;
                dup2(fd, 2).map_err(|e| format!("dup2: {}", e))?;
                unsafe { libc::close(fd) };
            }
            RedirectionOp::HereString => {
                let (read_fd, write_fd) = pipe().map_err(|e| format!("pipe: {}", e))?;
                let mut write_file = unsafe { File::from_raw_fd(write_fd) };
                write_file
                    .write_all(redir.filename.as_bytes())
                    .map_err(|e| format!("write: {}", e))?;
                write_file.write_all(b"\n").map_err(|e| format!("write: {}", e))?;
                drop(write_file);
                dup2(read_fd, 0).map_err(|e| format!("dup2: {}", e))?;
                unsafe { libc::close(read_fd) };
            }
            RedirectionOp::HereDocument => {
                let (read_fd, write_fd) = pipe().map_err(|e| format!("pipe: {}", e))?;
                let mut write_file = unsafe { File::from_raw_fd(write_fd) };
                let delimiter = redir.filename.clone();
                let mut input = String::new();
                loop {
                    let mut line = String::new();
                    io::stdin()
                        .read_line(&mut line)
                        .map_err(|e| format!("read: {}", e))?;
                    if line.trim() == delimiter {
                        break;
                    }
                    input.push_str(&line);
                }
                write_file
                    .write_all(input.as_bytes())
                    .map_err(|e| format!("write: {}", e))?;
                drop(write_file);
                dup2(read_fd, 0).map_err(|e| format!("dup2: {}", e))?;
                unsafe { libc::close(read_fd) };
            }
        }
        Ok(())
    }
}
