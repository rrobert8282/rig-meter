//! The size of each WSL distro's virtual disk, the `.vhdx` that grows but doesn't shrink by itself. Reading a file's
//! size on the Windows side doesn't wake WSL.

use crate::registry;
use crate::sample::Sample;
use std::path::Path;

pub const DISTROS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
/// The name every distro's disk had before Windows started noting it.
const DEFAULT_FILE: &str = "ext4.vhdx";
const GB: f64 = 1_073_741_824.0;

/// `wsl_disk.<distro>.gb` for each installed distro.
pub fn poll(ts: i64) -> Vec<Sample> {
    registry::subkeys(DISTROS_KEY)
        .iter()
        .filter_map(|id| {
            let key = format!(r"{DISTROS_KEY}\{id}");
            let name = registry::read_text(&key, "DistributionName")?;
            let folder = registry::read_text(&key, "BasePath")?;
            let file =
                registry::read_text(&key, "VhdFileName").unwrap_or_else(|| DEFAULT_FILE.into());
            let bytes = Path::new(&folder).join(file).metadata().ok()?.len();
            Some(Sample::new(
                format!("wsl_disk.{name}.gb"),
                ts,
                bytes as f64 / GB,
            ))
        })
        .collect()
}
