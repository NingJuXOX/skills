mod args;
mod artifacts;
mod capture;
mod scenario;
mod session;
#[cfg(windows)]
mod std_handles;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
    thread,
    time::Duration,
};

use serde::Serialize;
use serde_json::{json, Value};
use win_ui_pilot_win32::OffScreenHost;

use args::{Command, Target};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn error_json(error: impl std::fmt::Display) -> Value {
    json!({"ok": false, "error": error.to_string()})
}

fn write_line(output: &mut impl Write, value: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut *output, value)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

fn launch(config: &win_ui_pilot_protocol::LaunchConfig) -> Result<OffScreenHost> {
    // The CLI is single-threaded here. Keep the target away from the JSON
    // streams (including session stdin) for the duration of CreateProcessW.
    #[cfg(windows)]
    let _handles = std_handles::redirect()?;
    Ok(OffScreenHost::launch(config)?)
}

fn open(target: Target) -> Result<OffScreenHost> {
    match target {
        Target::Launch(config) => launch(&config),
        Target::Attach { pid, wait_ms } => {
            let host = OffScreenHost::attach(pid)?;
            thread::sleep(Duration::from_millis(wait_ms));
            Ok(host)
        }
    }
}

fn execute() -> Result<()> {
    let args = env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| "arguments must be valid Unicode"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let output = &mut io::stdout().lock();
    match args::parse(args.into_iter())? {
        Command::Run(args) => write_line(output, &scenario::run(args)?),
        Command::Snap { target, out } => {
            let host = open(target)?;
            write_line(output, &session::one_shot(&host, &out)?)
        }
        Command::Diff { baseline, current, overlay_out, triptych_out, options } => {
            let report = capture::diff(&baseline, &current, overlay_out.as_deref(), triptych_out.as_deref(), &options)?;
            write_line(output, &report)
        }
        Command::Session { target, out_dir } => session::run(&open(target)?, &out_dir, output),
        Command::Approve { run_dir, step_id, baselines_dir } => {
            let path = artifacts::approve(&run_dir, &step_id, &baselines_dir)?;
            write_line(output, &json!({"ok": true, "baseline_path": path}))
        }
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = write_line(&mut io::stderr().lock(), &error_json(error));
            ExitCode::FAILURE
        }
    }
}
