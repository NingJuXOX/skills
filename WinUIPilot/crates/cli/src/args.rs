use std::{collections::HashMap, path::PathBuf, str::FromStr};

use win_ui_pilot_protocol::{DiffOptions, LaunchConfig};

use crate::Result;

#[derive(Debug)]
pub enum Command {
    Run(RunArgs),
    Snap {
        target: Target,
        out: PathBuf,
    },
    Diff {
        baseline: PathBuf,
        current: PathBuf,
        overlay_out: Option<PathBuf>,
        triptych_out: Option<PathBuf>,
        options: DiffOptions,
    },
    Session {
        target: Target,
        out_dir: PathBuf,
    },
    Approve {
        run_dir: PathBuf,
        step_id: String,
        baselines_dir: PathBuf,
    },
}

#[derive(Debug)]
pub struct RunArgs {
    pub scenario: PathBuf,
    pub out_dir: PathBuf,
    pub baselines_dir: Option<PathBuf>,
    pub diff_threshold: Option<f64>,
    pub hitch_ms: Option<u64>,
    pub diff: DiffOptions,
}

#[derive(Debug)]
pub enum Target {
    Launch(LaunchConfig),
    Attach { pid: u32, wait_ms: u64 },
}

#[derive(Default)]
struct Flags {
    values: HashMap<String, String>,
    app_args: Vec<String>,
}

impl Flags {
    fn read(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut flags = Self::default();
        while let Some(arg) = args.next() {
            if !arg.starts_with("--") {
                return Err(format!("unexpected argument {arg:?}").into());
            }
            let (key, value) = match arg.split_once('=') {
                Some(("--onscreen", _)) => return Err("--onscreen takes no value".into()),
                Some((key, value)) => (key, value.to_owned()),
                None if arg == "--onscreen" => (arg.as_str(), String::new()),
                None => {
                    let value = args
                        .next()
                        .filter(|s| arg == "--arg" || !s.starts_with("--"))
                        .ok_or_else(|| format!("missing value for {arg}"))?;
                    (arg.as_str(), value)
                }
            };
            if key == "--arg" {
                flags.app_args.push(value);
                continue;
            }
            if value.is_empty() && key != "--onscreen" {
                return Err(format!("empty value for {key}").into());
            }
            if flags.values.insert(key.to_owned(), value).is_some() {
                return Err(format!("duplicate option {key}").into());
            }
        }
        Ok(flags)
    }

    fn required(&mut self, key: &str) -> Result<String> {
        self.values.remove(key).ok_or_else(|| format!("missing {key}").into())
    }

    fn number<T: FromStr>(&mut self, key: &str) -> Result<Option<T>> {
        self.values
            .remove(key)
            .map(|s| s.parse().map_err(|_| format!("invalid value for {key}: {s:?}").into()))
            .transpose()
    }

    fn diff_options(&mut self, key: &str) -> Result<DiffOptions> {
        let mut opts = DiffOptions::default();
        if let Some(tolerance) = self.number(key)? {
            opts.channel_tolerance = tolerance;
        }
        Ok(opts)
    }

    fn target(&mut self, wait_flag: &str, allow_cwd: bool) -> Result<Target> {
        let exe = self.values.remove("--exe");
        let pid = self.number("--pid")?;
        let wait = self.number(wait_flag)?;
        let timeout = self.number("--timeout-ms")?;
        let onscreen = self.values.remove("--onscreen").is_some();
        match (exe, pid) {
            (Some(exe), None) => Ok(Target::Launch(LaunchConfig {
                exe,
                args: std::mem::take(&mut self.app_args),
                cwd: if allow_cwd { self.values.remove("--cwd") } else { None },
                env: Vec::new(),
                offscreen: !onscreen,
                timeout_ms: timeout.unwrap_or(10_000),
                initial_wait_ms: wait.unwrap_or(600),
                initial_size: None,
            })),
            (None, Some(0)) => Err("--pid must be positive".into()),
            (None, Some(pid)) => Ok(Target::Attach { pid, wait_ms: wait.unwrap_or(0) }),
            _ => Err("specify exactly one of --exe or --pid".into()),
        }
    }
}

pub fn check_threshold(value: f64) -> Result<f64> {
    if !(0.0..=1.0).contains(&value) {
        return Err("diff threshold must be a number between 0 and 1".into());
    }
    Ok(value)
}

pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Command> {
    let name = args.next().ok_or("expected run, snap, diff, session, or approve")?;
    let mut flags = Flags::read(args)?;
    let command = match name.as_str() {
        "run" => Command::Run(RunArgs {
            scenario: flags.required("--scenario")?.into(),
            out_dir: flags.required("--out-dir")?.into(),
            baselines_dir: flags.values.remove("--baselines-dir").map(Into::into),
            diff_threshold: flags.number("--diff-threshold")?.map(check_threshold).transpose()?,
            hitch_ms: flags.number("--hitch-ms")?,
            diff: flags.diff_options("--channel-tolerance")?,
        }),
        "snap" => Command::Snap { target: flags.target("--wait-ms", false)?, out: flags.required("--out")?.into() },
        "diff" => Command::Diff {
            baseline: flags.required("--baseline")?.into(),
            current: flags.required("--current")?.into(),
            overlay_out: flags.values.remove("--overlay-out").map(Into::into),
            triptych_out: flags.values.remove("--triptych-out").map(Into::into),
            options: flags.diff_options("--tolerance")?,
        },
        "session" => Command::Session {
            target: flags.target("--initial-wait-ms", true)?,
            out_dir: flags.values.remove("--out-dir").map_or_else(|| ".".into(), Into::into),
        },
        "approve" => Command::Approve {
            run_dir: flags.required("--run-dir")?.into(),
            step_id: flags.required("--step-id")?,
            baselines_dir: flags.required("--baselines-dir")?.into(),
        },
        _ => return Err(format!("unknown command {name:?}").into()),
    };
    if !flags.app_args.is_empty() {
        return Err("--arg requires a launch with --exe".into());
    }
    if let Some(key) = flags.values.keys().next() {
        return Err(format!("unexpected option {key} for {name}").into());
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::Path;

    fn command(args: &[&str]) -> Result<Command> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn session_forwards_arguments_including_flags_and_empty_values() {
        let Command::Session { target: Target::Launch(cfg), out_dir } = command(&[
            "session",
            "--exe",
            "my app.exe",
            "--arg",
            "--debug",
            "--arg=--size=5",
            "--arg",
            "a b",
            "--arg=",
            "--cwd",
            "app",
            "--onscreen",
            "--out-dir=results",
            "--timeout-ms",
            "800",
            "--initial-wait-ms",
            "0",
        ])
        .unwrap() else {
            panic!("expected a session launch")
        };
        assert_eq!(cfg.exe, "my app.exe");
        assert_eq!(cfg.args, ["--debug", "--size=5", "a b", ""]);
        assert_eq!(cfg.cwd.as_deref(), Some("app"));
        assert!(!cfg.offscreen);
        assert_eq!((cfg.timeout_ms, cfg.initial_wait_ms), (800, 0));
        assert_eq!(out_dir, Path::new("results"));
    }

    #[test]
    fn snap_launch_and_attach_use_distinct_targets() {
        let Command::Snap { target: Target::Launch(cfg), .. } = command(&["snap", "--exe", "app", "--out", "out.png"]).unwrap()
        else {
            panic!("expected a launch")
        };
        assert!(cfg.offscreen);
        assert_eq!((cfg.timeout_ms, cfg.initial_wait_ms), (10_000, 600));
        assert!(matches!(
            command(&["snap", "--out", "p.png", "--pid=42", "--wait-ms", "75"]).unwrap(),
            Command::Snap { target: Target::Attach { pid: 42, wait_ms: 75 }, .. }
        ));
        assert!(matches!(
            command(&["session", "--pid", "7"]).unwrap(),
            Command::Session { target: Target::Attach { pid: 7, wait_ms: 0 }, .. }
        ));
    }

    #[test]
    fn parses_run_diff_and_approval() {
        let Command::Run(run) = command(&[
            "run",
            "--scenario",
            "a.json",
            "--out-dir",
            "reports",
            "--baselines-dir",
            "refs",
            "--diff-threshold",
            "0.02",
            "--hitch-ms",
            "60",
            "--channel-tolerance",
            "255",
        ])
        .unwrap() else {
            panic!()
        };
        assert_eq!(run.diff_threshold, Some(0.02));
        assert_eq!(run.hitch_ms, Some(60));
        assert_eq!(run.diff.channel_tolerance, 255);
        assert_eq!(run.baselines_dir.as_deref(), Some(Path::new("refs")));

        let Command::Diff { options, overlay_out, triptych_out, .. } = command(&[
            "diff",
            "--baseline",
            "before",
            "--current",
            "after",
            "--overlay-out",
            "mask",
            "--triptych-out",
            "all",
            "--tolerance=0",
        ])
        .unwrap() else {
            panic!()
        };
        assert_eq!(options.channel_tolerance, 0);
        assert_eq!(overlay_out.as_deref(), Some(Path::new("mask")));
        assert_eq!(triptych_out.as_deref(), Some(Path::new("all")));
        assert!(matches!(
            command(&["approve", "--run-dir", "run", "--step-id", "a", "--baselines-dir", "b"]),
            Ok(Command::Approve {step_id, ..}) if step_id == "a"
        ));
    }

    #[test]
    fn rejects_invalid_flags_and_values() {
        for args in [
            "",
            "unknown",
            "snap --out file",
            "snap --pid 42 --exe app --out file",
            "session --pid 0",
            "session --pid -1",
            "session --pid 4294967296",
            "snap --exe app --out",
            "snap --exe --out p",
            "snap --pid 1 --arg x --out b",
            "session --exe app --exe second",
            "session --exe app --onscreen=false",
            "session --exe app --unknown x",
            "session --exe app --wait-ms 10",
            "diff --baseline b --current c --tolerance 256",
            "run --scenario a --out-dir b --diff-threshold NaN",
            "run --scenario a --out-dir b --diff-threshold 1.1",
            "approve --run-dir a --step-id b",
        ] {
            assert!(parse(args.split_whitespace().map(str::to_owned)).is_err(), "{args}");
        }
    }
}
