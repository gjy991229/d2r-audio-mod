//! Validate the navigation package identity. Resource composition is shared.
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

pub(super) fn prepare(dir: &Path) -> Result<Installed, String> {
    let version = dir
        .parent()
        .and_then(Path::file_name)
        .and_then(|v| v.to_str())
        .and_then(|v| v.strip_prefix('v'))
        .ok_or("导航目录需要版本号 vX.Y.Z")?;
    if version.split('.').count() != 3 || !version.split('.').all(|v| v.parse::<u32>().is_ok()) {
        return Err("导航版本号无效".into());
    }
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
