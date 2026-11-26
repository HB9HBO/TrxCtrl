//! Information from the installed Hamlib (`rigctld` binary).

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum HamlibError {
    #[error("rigctld not found (install Hamlib or set the path in the settings)")]
    NotFound,
    #[error("cannot run {path}: {source}")]
    Exec { path: PathBuf, source: std::io::Error },
}

fn exe_name() -> String {
    format!("rigctld{}", std::env::consts::EXE_SUFFIX)
}

/// Locate rigctld: the configured path if set, otherwise search `PATH`.
pub fn find_rigctld(configured: &str) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        return p.is_file().then_some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe_name())).find(|p| p.is_file())
}

fn run(path: &Path, arg: &str) -> Result<String, HamlibError> {
    let out = Command::new(path)
        .arg(arg)
        .output()
        .map_err(|source| HamlibError::Exec { path: path.to_owned(), source })?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Version string, e.g. `rigctld Hamlib 4.6.2 …`.
pub fn version(path: &Path) -> Result<String, HamlibError> {
    Ok(run(path, "--version")?.lines().next().unwrap_or_default().trim().to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct RigModel {
    pub id: u32,
    pub manufacturer: String,
    pub model: String,
    pub version: String,
    pub status: String,
    pub macro_name: String,
}

impl RigModel {
    /// Case-insensitive match against manufacturer, model, macro or id.
    pub fn matches(&self, filter: &str) -> bool {
        let f = filter.trim().to_ascii_lowercase();
        if f.is_empty() {
            return true;
        }
        let hay = format!("{} {} {} {}", self.id, self.manufacturer, self.model, self.macro_name)
            .to_ascii_lowercase();
        f.split_whitespace().all(|w| hay.contains(w))
    }
}

/// All rig models supported by the installed Hamlib (`rigctld -l`).
pub fn list_models(path: &Path) -> Result<Vec<RigModel>, HamlibError> {
    Ok(parse_model_list(&run(path, "-l")?))
}

/// Parse the table printed by `rigctld -l`. Column positions are taken from
/// the header line because manufacturer and model names may contain spaces.
pub fn parse_model_list(text: &str) -> Vec<RigModel> {
    let mut lines = text.lines();
    let Some(header) = lines.by_ref().find(|l| l.contains("Mfg") && l.contains("Model")) else {
        return Vec::new();
    };
    let col = |name: &str| header.find(name);
    let (Some(c_mfg), Some(c_model), Some(c_ver)) = (col("Mfg"), col("Model"), col("Version")) else {
        return Vec::new();
    };
    let c_status = col("Status");
    let c_macro = col("Macro");

    let field = |line: &str, start: usize, end: Option<usize>| -> String {
        let end = end.unwrap_or(line.len()).min(line.len());
        line.get(start.min(end)..end).unwrap_or("").trim().to_string()
    };

    lines
        .filter_map(|line| {
            let id: u32 = field(line, 0, Some(c_mfg)).parse().ok()?;
            Some(RigModel {
                id,
                manufacturer: field(line, c_mfg, Some(c_model)),
                model: field(line, c_model, Some(c_ver)),
                version: field(line, c_ver, c_status),
                status: c_status.map(|s| field(line, s, c_macro)).unwrap_or_default(),
                macro_name: c_macro.map(|s| field(line, s, None)).unwrap_or_default(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = " Rig #  Mfg                    Model                   Version         Status      Macro
     1  Hamlib                 Dummy                   20240709.0      Stable      RIG_MODEL_DUMMY
     2  Hamlib                 NET rigctl              20250211.0      Stable      RIG_MODEL_NETRIGCTL
  1042  Yaesu                  FTDX-10                 20260419.9      Stable      RIG_MODEL_FTDX10
";

    #[test]
    fn parses_table() {
        let models = parse_model_list(SAMPLE);
        assert_eq!(models.len(), 3);
        assert_eq!(models[1].model, "NET rigctl");
        let ftdx = &models[2];
        assert_eq!(ftdx.id, 1042);
        assert_eq!(ftdx.manufacturer, "Yaesu");
        assert_eq!(ftdx.model, "FTDX-10");
        assert_eq!(ftdx.status, "Stable");
        assert_eq!(ftdx.macro_name, "RIG_MODEL_FTDX10");
        assert!(ftdx.matches("yaesu ftdx-10"));
        assert!(!ftdx.matches("icom"));
    }
}
