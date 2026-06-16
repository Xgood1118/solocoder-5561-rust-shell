mod ast;
mod builtins;
mod completion;
mod executor;
mod expander;
mod jobs;
mod lexer;
mod parser;
mod shell;

use completion::ShellCompleter;
use nix::sys::signal::{signal, SigHandler, Signal};
use rustyline::config::Configurer;
use rustyline::history::DefaultHistory;
use rustyline::Editor;
use shell::ShellState;
use std::env;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    let interactive = args.len() == 1;

    let mut shell = ShellState::new(interactive);
    shell.init()?;

    if !interactive {
        if args.len() >= 3 && args[1] == "-c" {
            let cmd = args[2..].join(" ");
            match shell.execute_line(&cmd) {
                Ok(status) => std::process::exit(status),
                Err(e) => {
                    eprintln!("{}", e);
                    std::process::exit(1);
                }
            }
        }
        return Ok(());
    }

    let sigint = Arc::new(AtomicBool::new(false));
    let sigtstp = Arc::new(AtomicBool::new(false));

    let sigint_clone = sigint.clone();
    let sigtstp_clone = sigtstp.clone();

    unsafe {
        signal(Signal::SIGINT, SigHandler::Handler(handle_sigint))
            .expect("Failed to set SIGINT handler");
        signal(Signal::SIGTSTP, SigHandler::Handler(handle_sigtstp))
            .expect("Failed to set SIGTSTP handler");
    }

    let config = rustyline::Config::builder()
        .auto_add_history(true)
        .history_ignore_space(true)
        .build();

    let completer = ShellCompleter::new(&shell);
    let mut rl: Editor<ShellCompleter, DefaultHistory> = Editor::with_config(config)?;
    rl.set_helper(Some(completer));

    let home = env::var("HOME").unwrap_or_default();
    let hist_path = format!("{}/.shell_history", home);
    if rl.load_history(&hist_path).is_err() {
        eprintln!("No previous history.");
    }

    println!("Rust Shell v1.0.0");
    println!("Type 'exit' or Ctrl-D to quit.");

    loop {
        shell.reap_zombies();

        if sigint.load(Ordering::Relaxed) {
            sigint.store(false, Ordering::Relaxed);
            shell.handle_sigint();
            println!();
            continue;
        }

        if sigtstp.load(Ordering::Relaxed) {
            sigtstp.store(false, Ordering::Relaxed);
            shell.handle_sigtstp();
            continue;
        }

        let prompt = shell.generate_prompt();
        let readline = rl.readline(&prompt);

        match readline {
            Ok(line) => {
                if line.trim() == "exit" {
                    break;
                }

                shell.add_to_history(&line);
                rl.add_history_entry(line.as_str())?;

                if let Err(e) = shell.execute_line(&line) {
                    eprintln!("{}", e);
                }

                if shell.should_exit {
                    break;
                }
            }
            Err(rustyline::error::ReadlineError::Interrupted) => {
                shell.handle_sigint();
                println!();
            }
            Err(rustyline::error::ReadlineError::Eof) => {
                println!();
                break;
            }
            Err(err) => {
                eprintln!("Error: {:?}", err);
                break;
            }
        }
    }

    shell.save_history()?;
    rl.save_history(&hist_path).ok();

    Ok(())
}

extern "C" fn handle_sigint(_: i32) {}

extern "C" fn handle_sigtstp(_: i32) {}
