//! Check navigation mode and resources. The version is optional metadata.
use super::{composition, ModFeatureGroup};
use crate::game_storage::Storage;
use std::path::{Path, PathBuf};
pub(super) struct Installed {
    group: ModFeatureGroup,
    dir: PathBuf,
}
pub(super) fn finish(
    nav: Option<Installed>,
    storage: Option<&Storage>,
    mpq: &Path,
    report: &mut super::BuildAudioModReport,
) -> Result<(), String> {
    if let Some(layer) = nav {
        composition::overlay(
            storage.ok_or("导航加工需要游戏原版数据")?,
            &layer.dir,
            mpq,
            &layer.group.fingerprint,
            &mut report.compatibility,
        )?;
    }
    Ok(())
}
pub(super) fn record(
    nav: &Option<Installed>,
    groups: &mut Vec<ModFeatureGroup>,
    caps: &mut Vec<String>,
) {
    if let Some(Installed { group, .. }) = nav {
        groups.retain(|g| !g.id.starts_with("d2rnav_"));
        caps.retain(|c| !c.starts_with("d2rnav_"));
        groups.push(group.clone());
        caps.push(group.id.clone());
    }
}

fn package_version(dir: &Path) -> &str {
    dir.parent()
        .and_then(Path::file_name)
        .and_then(|v| v.to_str())
        .and_then(|v| v.strip_prefix('v'))
        .filter(|v| !v.is_empty())
        .unwrap_or("unknown")
}

#[test]
fn version_is_optional_metadata() {
    assert_eq!(package_version(Path::new("Map")), "unknown");
    assert_eq!(package_version(Path::new("vcustom/Map")), "custom");
    assert_eq!(package_version(Path::new("v4.2.0/Map")), "4.2.0");
}

pub(super) fn prepare(dir: &Path) -> Result<Installed, String> {
    let version = package_version(dir);
    let mode = dir
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("缺少导航模式")?;
    if !matches!(mode, "Full" | "Head" | "Feet" | "Map")
        || !dir.join("data/hd/shaders/ps_ui_p.bin").is_file()
        || dir
            .join("data/global/ui/layouts/d2rnavoverlayhd.json")
            .is_file()
            != (mode != "Map")
    {
        return Err("导航资源或模式无效".into());
    }
    Ok(Installed {
        dir: dir.to_owned(),
        group: ModFeatureGroup {
            id: format!("d2rnav_{}", mode.to_ascii_lowercase()),
            recipe_version: 1,
            fingerprint: format!("{version}-zhCN-{mode}"),
            reused_from_source: false,
        },
    })
}
