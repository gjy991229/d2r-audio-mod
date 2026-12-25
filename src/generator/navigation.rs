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
    // An additive build can inherit Map without downloading a new layer.
    restore_map_units(mpq, &report.feature_groups)
}

fn restore_map_units(mpq: &Path, groups: &[ModFeatureGroup]) -> Result<(), String> {
    if !groups.iter().any(|group| group.id == "d2rnav_map") {
        return Ok(());
    }
    let automap = mpq.join("data/hd/global/ui/automap");
    for name in ["units.sprite", "units.lowend.sprite"] {
        let path = automap.join(name);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("清理小地图图标失败 {}: {e}", path.display())),
        }
    }
    Ok(())
}

#[test]
fn only_map_restores_original_unit_icons_in_staged_copy() {
    use std::fs;
    let root = std::env::temp_dir().join(format!("nav-units-{}", uuid::Uuid::new_v4()));
    let source = root.join("source.mpq");
    let staged = root.join("staged.mpq");
    let relative = "data/hd/global/ui/automap";
    let icons = ["units.sprite", "units.lowend.sprite"];
    let other = [
        "default01/tiles.sprite",
        "default01/tiles.lowend.sprite",
        "other.sprite",
    ];
    fs::create_dir_all(source.join(relative).join("default01")).unwrap();
    for name in icons.into_iter().chain(other) {
        fs::write(source.join(relative).join(name), b"source").unwrap();
    }
    super::copy_directory(&source, &staged).unwrap();
    restore_map_units(&staged, &[]).unwrap();
    for mode in ["Full", "Head", "Feet", "Map"] {
        let group = ModFeatureGroup {
            id: format!("d2rnav_{}", mode.to_ascii_lowercase()),
            recipe_version: 1,
            fingerprint: format!("4.2.0-zhCN-{mode}"),
            reused_from_source: true,
        };
        let groups = [group];
        restore_map_units(&staged, &groups).unwrap();
        restore_map_units(&staged, &groups).unwrap();
        for name in icons {
            assert_eq!(staged.join(relative).join(name).is_file(), mode != "Map");
            assert_eq!(
                fs::read(source.join(relative).join(name)).unwrap(),
                b"source"
            );
        }
        for name in other {
            assert_eq!(
                fs::read(staged.join(relative).join(name)).unwrap(),
                b"source"
            );
        }
    }
    fs::remove_dir_all(root).unwrap();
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
