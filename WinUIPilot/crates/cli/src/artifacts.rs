use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use serde::{de::DeserializeOwned, Deserialize};

use crate::Result;

/// Produce one filename component, including on Windows where a drive prefix,
/// alternate data stream, or reserved device can change the meaning of a path.
pub fn safe_id(id: &str) -> String {
    let mut name: String = id
        .chars()
        .map(|ch| {
            if ch.is_alphabetic() || ch.is_ascii_digit() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let upper = name.to_ascii_uppercase();
    if name.is_empty()
        || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(upper.as_bytes(), [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9'])
    {
        name.insert(0, '_');
    }
    name
}

pub fn baseline_dir(root: &Path, name: &str, variant: &str) -> PathBuf {
    root.join(safe_id(name)).join(safe_id(variant))
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    // Windows PowerShell can write a UTF-8 BOM.
    let data = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(data).map_err(|e| format!("parsing {}: {e}", path.display()).into())
}

pub fn create_run(root: &Path, now: DateTime<Utc>) -> Result<(String, PathBuf)> {
    let root = std::path::absolute(root)?;
    fs::create_dir_all(&root)?;
    let mut suffix = now.timestamp_subsec_nanos() ^ std::process::id();
    loop {
        let id = format!("run_{}_{suffix:08x}", now.format("%Y%m%d_%H%M%S"));
        let dir = root.join(&id);
        match fs::create_dir(&dir) {
            Ok(()) => return Ok((id, dir)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => suffix = suffix.wrapping_add(1),
            Err(e) => return Err(format!("creating {}: {e}", dir.display()).into()),
        }
    }
}

// Approval only needs the image references, even for a report with large
// UIA trees and long filmstrips.
#[derive(Deserialize)]
struct RunImages {
    scenario_name: String,
    variant: String,
    steps: Vec<StepImage>,
}

#[derive(Deserialize)]
struct StepImage {
    id: String,
    screenshot_path: Option<PathBuf>,
}

pub fn approve(run_dir: &Path, id: &str, baselines: &Path) -> Result<PathBuf> {
    let report: RunImages = read_json(&run_dir.join("report.json"))?;
    let step = report
        .steps
        .into_iter()
        .find(|step| step.id == id)
        .ok_or_else(|| format!("no step with id {id:?}"))?;
    let path = step.screenshot_path.ok_or_else(|| format!("step {id:?} has no screenshot"))?;
    let source = run_dir
        .join(&path)
        .canonicalize()
        .map_err(|e| format!("locating screenshot {}: {e}", path.display()))?;
    if !source.starts_with(run_dir.canonicalize()?) || !source.is_file() {
        return Err("screenshot must be a file in the run directory".into());
    }

    let dir = baseline_dir(baselines, &report.scenario_name, &report.variant);
    fs::create_dir_all(&dir)?;
    let dest = dir.join(format!("{}.png", safe_id(id)));
    atomic_copy(&source, &dest)?;
    Ok(dest)
}

fn atomic_copy(source: &Path, dest: &Path) -> io::Result<()> {
    let mut input = File::open(source)?;
    let temp = dest.with_extension(format!("{}.{}.tmp", std::process::id(), Utc::now().timestamp_subsec_nanos()));
    // Exclusive creation and a same-directory rename keep a previous approval
    // intact until the new file has been copied and flushed successfully.
    let mut output = File::create_new(&temp)?;
    let result = (|| {
        io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        drop(output);
        fs::rename(&temp, dest)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;
    use std::path::Component;

    #[test]
    fn only_safe_single_components_survive() {
        for input in [
            "",
            ".",
            "..",
            "../x",
            r"..\..\evil",
            r"C:\root",
            r"\\server\share",
            r"\\?\C:\x",
            "/tmp",
            "x:y",
            "name. ",
            "a\0b",
            "con.txt",
            "lpt²",
        ] {
            let name = safe_id(input);
            let mut parts = Path::new(&name).components();
            assert!(matches!(parts.next(), Some(Component::Normal(_))), "{input}");
            assert!(parts.next().is_none());
            assert!(!name.contains(['.', ':', '/', '\\', '\0', ' ']));
        }
        assert_eq!(safe_id(""), "_");
        assert_eq!(safe_id("登录-Form_12"), "登录-Form_12");
        for device in ["CON", "pRn", "aux", "NuL", "com1", "LPT9"] {
            assert_eq!(safe_id(device), format!("_{device}"));
        }
    }

    #[test]
    fn approval_sanitizes_all_levels_and_replaces_existing_file() -> Result<()> {
        let (_, root) = create_run(&std::env::temp_dir(), Utc::now())?;
        let dir = root.join("run");
        let baselines = root.join("baselines");
        fs::create_dir(&dir)?;
        let shot = dir.join("actual.png");
        let report = json!({
            "scenario_name": "../main", "variant": "AUX",
            "steps": [
                {"id": "a/b", "screenshot_path": shot},
                {"id": "relative", "screenshot_path": "actual.png"},
                {"id": "outside", "screenshot_path": "../outside.png"},
                {"id": "wait"}
            ]
        });
        fs::write(dir.join("report.json"), serde_json::to_vec(&report)?)?;
        fs::write(&shot, b"first")?;
        fs::write(root.join("outside.png"), b"outside")?;

        let dest = approve(&dir, "a/b", &baselines)?;
        assert_eq!(dest, baselines.join("___main").join("_AUX").join("a_b.png"));
        assert_eq!(fs::read(&dest)?, b"first");
        fs::write(&shot, b"second")?;
        assert_eq!(approve(&dir, "a/b", &baselines)?, dest);
        assert_eq!(fs::read(&dest)?, b"second");
        assert_eq!(fs::read_dir(dest.parent().unwrap())?.count(), 1);
        assert_eq!(fs::read(approve(&dir, "relative", &baselines)?)?, b"second");
        for id in ["wait", "unknown", "outside"] {
            assert!(approve(&dir, id, &baselines).is_err(), "{id}");
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
