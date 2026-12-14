//! Finds the agents' files when the config leaves their paths empty: in the Windows home folder, then in the homes of
//! the default WSL distro.

use crate::collectors::wsl_disk::DISTROS_KEY;
use crate::{config, registry};
use std::path::{Path, PathBuf};

const CLAUDE_PROJECTS: &str = r".claude\projects";
const OPENCODE_DB: &str = r".local\share\opencode\opencode.db";

/// Whether `fill_in` still has something to look for.
pub fn incomplete(paths: &config::Agents) -> bool {
    is_empty(&paths.claude_projects) || is_empty(&paths.opencode_db)
}

/// Gives each empty path the first home that has it. What isn't there yet stays empty.
pub fn fill_in(paths: &mut config::Agents, homes: &[PathBuf]) {
    for (path, place) in [
        (&mut paths.claude_projects, CLAUDE_PROJECTS),
        (&mut paths.opencode_db, OPENCODE_DB),
    ] {
        if is_empty(path) {
            let mut places = homes.iter().map(|home| home.join(place));
            *path = places.find(|place| place.exists()).unwrap_or_default();
        }
    }
}

/// The WSL homes are only listed while WSL runs: touching them would start it.
pub fn homes(wsl_running: bool) -> Vec<PathBuf> {
    let mut homes: Vec<PathBuf> = dirs::home_dir().into_iter().collect();
    if let Some(distro) = default_distro().filter(|_| wsl_running) {
        let root = PathBuf::from(format!(r"\\wsl.localhost\{distro}"));
        homes.extend(super::entries(&root.join("home")).map(|entry| entry.path()));
        homes.push(root.join("root"));
    }
    homes
}

fn default_distro() -> Option<String> {
    let id = registry::read_text(DISTROS_KEY, "DefaultDistribution")?;
    registry::read_text(&format!(r"{DISTROS_KEY}\{id}"), "DistributionName")
}

fn is_empty(path: &Path) -> bool {
    path.as_os_str().is_empty()
}
