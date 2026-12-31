use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use win_ui_pilot_protocol::{CoordUnit, DiffOptions, LaunchConfig, Scenario, ScenarioReport, ScenarioStep, StepResult};
use win_ui_pilot_win32::OffScreenHost;

use crate::{
    args::RunArgs,
    artifacts::{baseline_dir, create_run, read_json, safe_id},
    capture, Result,
};

pub fn step_result(index: usize, action: &str, id: Option<&str>) -> StepResult {
    StepResult {
        index,
        id: id.map_or_else(|| format!("step_{:03}", index + 1), str::to_owned),
        action: action.into(),
        status: "pass".into(),
        elapsed_ms: 0,
        screenshot_path: None,
        baseline_path: None,
        diff_overlay_path: None,
        triptych_path: None,
        contact_sheet_path: None,
        blank: None,
        diff: None,
        filmstrip: None,
        uia_nodes: None,
        error: None,
    }
}

fn metadata(step: &ScenarioStep) -> (&'static str, Option<&str>) {
    use ScenarioStep::*;
    match step {
        Wait { .. } => ("wait", None),
        Snap { id, .. } => ("snap", Some(id.as_str())),
        Click { id, .. } => ("click", id.as_deref()),
        Move { .. } => ("move", None),
        Wheel { id, .. } => ("wheel", id.as_deref()),
        Key { id, .. } => ("key", id.as_deref()),
        Text { .. } => ("text", None),
        Resize { .. } => ("resize", None),
        UiaTree { id, .. } => ("uia_tree", id.as_deref()),
    }
}

pub fn describe(index: usize, step: &ScenarioStep) -> StepResult {
    let (action, id) = metadata(step);
    step_result(index, action, id)
}

fn plan(steps: &[ScenarioStep]) -> Result<Vec<StepResult>> {
    // Reserve explicit IDs before generating names for unnamed actions.
    let mut names = HashSet::new();
    for (_, id) in steps.iter().map(metadata) {
        if let Some(id) = id {
            if !names.insert(safe_id(id).to_uppercase()) {
                return Err(format!("duplicate step filename for id {id:?}").into());
            }
        }
    }
    Ok(steps
        .iter()
        .map(metadata)
        .enumerate()
        .map(|(index, (action, id))| {
            let mut result = step_result(index, action, id);
            while id.is_none() && names.contains(&result.id.to_ascii_uppercase()) {
                result.id.push('_');
            }
            result
        })
        .collect())
}

pub struct Runner<'a> {
    pub host: &'a OffScreenHost,
    pub out_dir: &'a Path,
    pub baselines: Option<PathBuf>,
    pub diff: DiffOptions,
    pub threshold: Option<f64>,
    pub hitch_ms: Option<u64>,
}

impl Runner<'_> {
    pub fn execute(&self, step: &ScenarioStep, result: &mut StepResult) -> Result<()> {
        use ScenarioStep::*;
        let host = self.host;
        // Resolve the path and validate the interval before sending input so
        // the first frame can be captured immediately after the action.
        let filmstrip = match step {
            Click { filmstrip: Some(config), .. }
            | Wheel { filmstrip: Some(config), .. }
            | Key { filmstrip: Some(config), .. } => {
                let path = capture::filmstrip_path(config, self.out_dir, &result.id, None)?;
                Some((config, path))
            }
            _ => None,
        };
        match step {
            Wait { ms } => thread::sleep(Duration::from_millis(*ms)),
            Snap { id, diff_baseline, diff_threshold } => {
                let name = format!("{}.png", safe_id(id));
                let baseline = self.baselines.as_ref().filter(|_| *diff_baseline).map(|dir| dir.join(&name));
                capture::snap(
                    host,
                    &self.out_dir.join(name),
                    baseline.as_deref(),
                    diff_threshold.or(self.threshold),
                    &self.diff,
                    result,
                )?;
            }
            Click { x, y, unit, button, double, uia, .. } => {
                let (x, y, unit) = if let Some(selector) = uia {
                    let node = host
                        .find_uia_element(selector)?
                        .ok_or("no UIA element matched the click selector")?;
                    (f64::from(node.client_center_x), f64::from(node.client_center_y), CoordUnit::Physical)
                } else {
                    let (x, y) = x.zip(*y).ok_or("click requires x and y or a UIA selector")?;
                    (x, y, *unit)
                };
                host.send_click(x, y, unit, *button, *double)?;
            }
            Move { x, y, unit } => host.send_mouse_move(*x, *y, *unit)?,
            Wheel { x, y, unit, delta, .. } => host.send_wheel(*x, *y, *unit, *delta)?,
            Key { key, modifiers, .. } => host.send_key(key, modifiers)?,
            Text { text } => host.send_text(text)?,
            Resize { w, h, unit } => host.resize_window(*w, *h, *unit)?,
            UiaTree { max_depth, .. } => {
                result.uia_nodes = Some(host.query_uia_tree(*max_depth)?);
            }
        };
        if let Some((config, out)) = filmstrip {
            capture::filmstrip(host, config, &out, self.hitch_ms, self.diff.channel_tolerance, result)?;
        }
        Ok(())
    }
}

fn overall_status(steps: &[StepResult]) -> &'static str {
    ["error", "blank", "hitch", "diff"]
        .into_iter()
        .find(|status| steps.iter().any(|s| s.status == *status))
        .unwrap_or("pass")
}

pub fn run(args: RunArgs) -> Result<ScenarioReport> {
    let scenario: Scenario = read_json(&args.scenario)?;
    let mut steps = plan(&scenario.steps)?;
    let variant = scenario.variant.unwrap_or_else(|| "default".into());
    let baselines = args
        .baselines_dir
        .map(std::path::absolute)
        .transpose()?
        .map(|dir| baseline_dir(&dir, &scenario.name, &variant));

    let start = Instant::now();
    let now = Utc::now();
    let (run_id, dir) = create_run(&args.out_dir, now)?;
    let host = crate::launch(&LaunchConfig {
        exe: scenario.exe,
        args: scenario.args,
        cwd: scenario.cwd,
        env: scenario.env,
        offscreen: scenario.offscreen,
        timeout_ms: scenario.timeout_ms,
        initial_wait_ms: scenario.initial_wait_ms,
        initial_size: scenario.size,
    })?;
    let window = host.window_info()?;
    let runner = Runner {
        host: &host,
        out_dir: &dir,
        baselines,
        diff: args.diff,
        threshold: args.diff_threshold,
        hitch_ms: args.hitch_ms,
    };
    for (step, result) in scenario.steps.iter().zip(&mut steps) {
        let timer = Instant::now();
        if let Err(error) = runner.execute(step, result) {
            result.status = "error".into();
            result.error = Some(error.to_string());
        }
        result.elapsed_ms = timer.elapsed().as_millis() as u64;
    }
    let report = ScenarioReport {
        run_id,
        scenario_name: scenario.name,
        variant,
        started_at: now.to_rfc3339(),
        elapsed_ms: start.elapsed().as_millis() as u64,
        overall_status: overall_status(&steps).into(),
        focus_stolen: host.focus_stolen(),
        window,
        artifacts_dir: dir.display().to_string(),
        steps,
    };
    let path = dir.join("report.json");
    fs::write(&path, serde_json::to_vec_pretty(&report)?).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_priority_is_order_independent() {
        let mut steps = Vec::new();
        assert_eq!(overall_status(&steps), "pass");
        for status in ["missing_baseline", "pass", "diff", "hitch", "blank", "error"] {
            let mut step = step_result(steps.len(), "test", None);
            step.status = status.into();
            steps.push(step);
            let expected = if status == "missing_baseline" { "pass" } else { status };
            assert_eq!(overall_status(&steps), expected);
            steps.reverse();
            assert_eq!(overall_status(&steps), expected);
        }
    }

    #[test]
    fn planning_keeps_original_ids_but_prevents_artifact_collisions() {
        let snap = |id: &str| ScenarioStep::Snap { id: id.into(), diff_baseline: true, diff_threshold: None };
        let steps = plan(&[ScenarioStep::Wait { ms: 0 }, snap("a/b")]).unwrap();
        assert_eq!(steps[0].id, "step_001");
        assert_eq!(steps[1].id, "a/b");
        assert_eq!(steps[1].index, 1);
        assert!(plan(&[snap("a/b"), snap("A_B")]).is_err());
        let steps = plan(&[ScenarioStep::Wait { ms: 0 }, snap("step_001")]).unwrap();
        assert_eq!(steps[1].id, "step_001");
        assert_ne!(steps[0].id, steps[1].id);
    }
}
