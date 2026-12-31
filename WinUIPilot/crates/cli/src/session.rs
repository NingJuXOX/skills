use std::{
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_json::{json, Map, Value};
use win_ui_pilot_protocol::{DiffOptions, FilmstripConfig, ScenarioStep, StepResult};
use win_ui_pilot_win32::OffScreenHost;

use crate::{
    capture, error_json,
    scenario::{describe, step_result, Runner},
    write_line, Result,
};

#[derive(Debug, Deserialize)]
struct Snap {
    out: PathBuf,
    baseline: Option<PathBuf>,
    diff_threshold: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct Filmstrip {
    id: Option<String>,
    out: Option<PathBuf>,
    #[serde(flatten)]
    config: FilmstripConfig,
}

#[derive(Debug)]
enum Request {
    Info,
    Snap(Snap),
    Action(ScenarioStep),
    Filmstrip(Filmstrip),
    Close,
}

fn parse(line: &str) -> Result<Request> {
    let line = line.trim_start_matches('\u{FEFF}');
    let mut params: Map<String, Value> = serde_json::from_str(line)?;
    let Some(Value::String(cmd)) = params.remove("cmd") else {
        return Err("expected a string cmd".into());
    };
    Ok(match cmd.as_str() {
        "info" => Request::Info,
        "close" => Request::Close,
        "snap" => Request::Snap(serde_json::from_value(Value::Object(params))?),
        "filmstrip" => Request::Filmstrip(serde_json::from_value(Value::Object(params))?),
        _ => {
            // Reuse the protocol's input types and defaults for all shared actions.
            let action = if cmd == "uia" { "uia_tree".into() } else { cmd };
            params.insert("action".into(), Value::String(action));
            Request::Action(serde_json::from_value(Value::Object(params))?)
        }
    })
}

fn info(host: &OffScreenHost) -> Result<Value> {
    Ok(json!({"ok": true, "window": host.window_info()?, "focus_stolen": host.focus_stolen()}))
}

pub fn one_shot(host: &OffScreenHost, out: &Path) -> Result<Value> {
    snapshot(host, out, None)
}

fn snapshot(host: &OffScreenHost, out: &Path, request: Option<&Snap>) -> Result<Value> {
    let mut result = step_result(0, "snap", None);
    let (width, height) = capture::snap(
        host,
        out,
        request.and_then(|s| s.baseline.as_deref()),
        request.and_then(|s| s.diff_threshold),
        &DiffOptions::default(),
        &mut result,
    )?;
    let mut response = info(host)?;
    response["path"] = json!(result.screenshot_path);
    response["width"] = json!(width);
    response["height"] = json!(height);
    response["blank"] = json!(result.blank);
    if request.is_some() {
        response["status"] = json!(result.status);
        if let Some(path) = result.baseline_path {
            response["baseline_path"] = json!(path);
        }
        if let Some(diff) = result.diff {
            response["diff"] = json!(diff);
        }
        if let Some(path) = result.diff_overlay_path {
            response["diff_overlay_path"] = json!(path);
            response["triptych_path"] = json!(result.triptych_path);
        }
    }
    Ok(response)
}

fn action_reply(result: StepResult) -> Value {
    let mut reply = json!({"ok": true, "status": result.status});
    if let Some(nodes) = result.uia_nodes {
        reply["nodes"] = json!(nodes);
    }
    if let Some(filmstrip) = result.filmstrip {
        reply["filmstrip"] = json!(filmstrip);
        reply["contact_sheet_path"] = json!(result.contact_sheet_path);
    }
    reply
}

fn respond(runner: &Runner<'_>, index: usize, request: Request) -> Result<Value> {
    match request {
        Request::Info => info(runner.host),
        Request::Snap(s) => snapshot(runner.host, &runner.out_dir.join(&s.out), Some(&s)),
        Request::Filmstrip(f) => {
            let mut result = step_result(index, "filmstrip", f.id.as_deref());
            let path = capture::filmstrip_path(&f.config, runner.out_dir, &result.id, f.out)?;
            capture::filmstrip(runner.host, &f.config, &path, None, runner.diff.channel_tolerance, &mut result)?;
            Ok(action_reply(result))
        }
        Request::Action(step) => {
            let mut result = describe(index, &step);
            runner.execute(&step, &mut result)?;
            Ok(action_reply(result))
        }
        Request::Close => Ok(json!({"ok": true})),
    }
}

fn serve(input: impl BufRead, output: &mut impl Write, mut handle: impl FnMut(usize, Request) -> Result<Value>) -> Result<()> {
    for (index, line) in input.lines().enumerate() {
        let line = line?;
        let request = parse(&line);
        let close = matches!(request, Ok(Request::Close));
        let reply = request
            .and_then(|cmd| handle(index, cmd))
            .unwrap_or_else(|error| error_json(&error));
        write_line(output, &reply)?;
        if close {
            break;
        }
    }
    Ok(())
}

pub fn run(host: &OffScreenHost, out_dir: &Path, output: &mut impl Write) -> Result<()> {
    let dir = std::path::absolute(out_dir)?;
    let runner = Runner { host, out_dir: &dir, baselines: None, diff: DiffOptions::default(), threshold: None, hitch_ms: None };
    let mut ready = info(host)?;
    ready["event"] = json!("ready");
    write_line(output, &ready)?;
    serve(io::stdin().lock(), output, |index, request| respond(&runner, index, request))
}

#[cfg(test)]
mod tests {
    use super::*;

    use win_ui_pilot_protocol::{CoordUnit, MouseButton};

    #[test]
    fn click_uses_protocol_defaults_and_nested_config() {
        let Request::Action(ScenarioStep::Click { uia: Some(selector), unit, button, double, filmstrip: Some(config), .. }) =
            parse(r#"{"cmd":"click","uia":{"automation_id":"save"},"filmstrip":{"duration_ms":99}}"#).unwrap()
        else {
            panic!()
        };
        assert_eq!(selector.automation_id.as_deref(), Some("save"));
        assert_eq!(unit, CoordUnit::Logical);
        assert_eq!(button, MouseButton::Left);
        assert!(!double);
        assert_eq!(config.duration_ms, 99);
        assert_eq!(config.interval_ms, FilmstripConfig::default().interval_ms);
    }

    #[test]
    fn standalone_filmstrip_and_snap_params() {
        let Request::Filmstrip(f) =
            parse(r#"{"cmd":"filmstrip","out":"strip.png","interval_ms":16,"hitch_threshold_ms":45,"max_tiles":3}"#).unwrap()
        else {
            panic!()
        };
        assert_eq!(f.out.as_deref(), Some(Path::new("strip.png")));
        assert_eq!(f.config.interval_ms, 16);
        assert_eq!(f.config.hitch_threshold_ms, 45);
        assert_eq!(f.config.max_tiles, 3);
        assert_eq!(f.config.duration_ms, FilmstripConfig::default().duration_ms);
        let Request::Snap(s) = parse(r#"{"cmd":"snap","out":"new.png","baseline":"old.png","diff_threshold":0.01}"#).unwrap()
        else {
            panic!()
        };
        assert_eq!(s.out, Path::new("new.png"));
        assert_eq!(s.baseline.as_deref(), Some(Path::new("old.png")));
        assert_eq!(s.diff_threshold, Some(0.01));
    }

    #[test]
    fn session_actions_deserialize_as_scenario_steps() {
        for (line, action) in [
            (r#"{"cmd":"wait","ms":10}"#, "wait"),
            (r#"{"cmd":"move","x":0.2,"y":0.1,"unit":"relative"}"#, "move"),
            (r#"{"cmd":"wheel","x":2,"y":5,"delta":-120,"filmstrip":{}}"#, "wheel"),
            (r#"{"cmd":"key","key":"A","modifiers":["ctrl"],"filmstrip":{}}"#, "key"),
            (r#"{"cmd":"text","text":"hello\nworld"}"#, "text"),
            (r#"{"cmd":"resize","w":320,"h":200,"unit":"physical"}"#, "resize"),
            (r#"{"cmd":"uia","max_depth":4}"#, "uia_tree"),
        ] {
            let Request::Action(step) = parse(line).unwrap() else {
                panic!("{line}")
            };
            assert_eq!(describe(0, &step).action, action);
        }
        assert!(matches!(parse(r#"{"cmd":"uia"}"#), Ok(Request::Action(ScenarioStep::UiaTree { max_depth: 5, .. }))));
        for line in [
            r#"{}"#,
            r#"{"cmd":"missing"}"#,
            r#"{"cmd":"snap"}"#,
            r#"{"cmd":"wait","ms":-1}"#,
            r#"{"cmd":"key","key":3}"#,
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn errors_are_per_line_and_close_stops_before_eof() {
        let input = "bad\n{\"cmd\":\"info\"}\r\n{\"cmd\":\"wait\",\"ms\":0}\n{\"cmd\":\"close\"}\ninvalid\n";
        let mut output = Vec::new();
        serve(input.as_bytes(), &mut output, |_, cmd| {
            if matches!(cmd, Request::Info) {
                return Err("window closed".into());
            }
            Ok(json!({"ok": true}))
        })
        .unwrap();
        let lines: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["ok"], false);
        assert!(lines[0]["error"].is_string());
        assert_eq!(lines[1], error_json("window closed"));
        assert_eq!(lines[2]["ok"], true);
        assert_eq!(lines[3]["ok"], true);
    }
}
