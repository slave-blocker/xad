#![forbid(unsafe_code)]
mod app;
use std::io::{self, BufRead, IsTerminal, Write};
use xad::{Error, Result};

fn run() -> Result<()> {
    #[cfg(feature = "renewal-v19")]
    eprintln!(
        "XAD v19 experiment. Cutoff conversion can reduce all surviving receipts. Use isolated test funds."
    );
    #[cfg(not(feature = "renewal-v19"))]
    eprintln!(
        "XAD v18 with rolling conservation rewards. Experiments only. Use isolated test funds."
    );
    let mut console = app::Console::new()?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("status") => return console.command(&["status"]),
        Some("--help" | "help" | "-h") => return console.command(&["help"]),
        Some("shell") if args.len() == 1 => {}
        _ => return Err(Error("run xad status, xad shell or xad help")),
    }
    eprintln!("{}", app::PRIVACY_WARNING);
    let interactive = io::stdin().is_terminal();
    if interactive {
        println!("Isolated XAD console. Type help for commands.");
    }
    let mut lines = io::stdin().lock().lines();
    loop {
        if interactive {
            print!("xad> ");
            io::stdout()
                .flush()
                .map_err(|_| Error("console output failed"))?;
        }
        let Some(line) = lines.next() else { break };
        let line = line.map_err(|_| Error("console input failed"))?;
        let words: Vec<_> = line.split_whitespace().collect();
        if words == ["quit"] {
            break;
        }
        match console.command(&words) {
            Err(error) if interactive => eprintln!("{error}"),
            result => result?,
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
