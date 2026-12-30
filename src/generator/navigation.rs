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
    // All five modes project monster markers through the stock player frame.
    // An additive build can inherit navigation without downloading a new layer.
    if let Some(group) = report
        .feature_groups
        .iter()
        .find(|g| g.id.starts_with("d2rnav_"))
    {
        let storage = storage.ok_or("恢复导航单位图标需要游戏原版数据")?;
        for name in ["units.sprite", "units.lowend.sprite"] {
            let rel = format!("data/hd/global/ui/automap/{name}");
            let bytes = storage
                .read(&super::casc_path(&rel))
                .map_err(|e| format!("读取原版单位图标失败 {rel}: {e}"))?;
            let target = mpq.join(&rel);
            if target.is_file() {
                if std::fs::read(&target).map_err(|e| e.to_string())? == bytes {
                    continue;
                }
                report.compatibility.push(super::AudioModCompatibility {
                    target: rel,
                    action: "replace_resource".into(),
                    detail: group.fingerprint.clone(),
                });
            }
            super::write_file(&target, bytes)?;
        }
    }
    normalize_map_resources(mpq, &report.feature_groups)
}

fn remove_map_override(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("清理小地图资源失败 {}: {e}", path.display())),
    }
}

fn remove_overlay_timers(node: &mut serde_json::Value) -> bool {
    let Some(children) = node
        .get_mut("children")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return false;
    };
    let initial = children.len();
    children.retain(|child| {
        !(child["type"] == "TimerWidget"
            && child["name"] == "NavWatchFullLayer"
            && child["fields"]["message"] == "PanelManager:OpenPanel:D2RNavOverlay")
    });
    let mut changed = children.len() != initial;
    for child in children {
        changed |= remove_overlay_timers(child);
    }
    changed
}

fn normalize_map_resources(mpq: &Path, groups: &[ModFeatureGroup]) -> Result<(), String> {
    if !groups
        .iter()
        .any(|group| matches!(group.id.as_str(), "d2rnav_map" | "d2rnav_mapwalk"))
    {
        return Ok(());
    }
    // A standalone Full/Head/Feet source has no Hub manifest. Remove only
    // D2RNav's launcher and dedicated overlay assets in the staged copy.
    for rel in ["hudpanelhd.json", "controller/hudpanelhd.json"] {
        let path = mpq.join(super::UI_LAYOUTS_DIRECTORY).join(rel);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("读取小地图界面失败 {}: {e}", path.display())),
        };
        let text = String::from_utf8_lossy(&bytes);
        if !text.contains("NavWatchFullLayer") || !text.contains("D2RNavOverlay") {
            continue;
        }
        let mut hud =
            super::parse_json_value(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
                .map_err(|e| format!("解析导航界面失败 {}: {e}", path.display()))?;
        if remove_overlay_timers(&mut hud) {
            super::write_file(
                &path,
                serde_json::to_vec_pretty(&hud).map_err(|e| e.to_string())?,
            )?;
        }
    }
    for rel in [
        "data/global/ui/layouts/d2rnavoverlayhd.json",
        "data/hd/global/ui/panel/hud_02/navwatch_full.sprite",
        "data/hd/global/ui/panel/hud_02/navwatch_full.lowend.sprite",
    ] {
        remove_map_override(&mpq.join(rel))?;
    }
    Ok(())
}

#[test]
fn map_removes_only_d2rnav_overlay_timers_and_dedicated_assets() {
    use std::fs;
    let mpq = std::env::temp_dir().join(format!("nav-overlay-{}", uuid::Uuid::new_v4()));
    let marker = serde_json::json!({
        "type":"TimerWidget","name":"NavWatchFullLayer",
        "fields":{"message":"PanelManager:OpenPanel:D2RNavOverlay"}
    });
    let unrelated = serde_json::json!({
        "type":"TimerWidget","name":"NavWatchFullLayer",
        "fields":{"message":"PanelManager:OpenPanel:MyMod"}
    });
    let hud =
        serde_json::json!({"children":[marker, unrelated, {"name":"custom","children":[marker]}]});
    let paths = ["hudpanelhd.json", "controller/hudpanelhd.json"]
        .map(|p| mpq.join(super::UI_LAYOUTS_DIRECTORY).join(p));
    for path in &paths {
        super::write_file(path, serde_json::to_vec(&hud).unwrap()).unwrap();
    }
    let files = [
        "data/global/ui/layouts/d2rnavoverlayhd.json",
        "data/hd/global/ui/panel/hud_02/navwatch_full.sprite",
        "data/hd/global/ui/panel/hud_02/navwatch_full.lowend.sprite",
    ]
    .map(|p| mpq.join(p));
    for path in &files {
        super::write_file(path, b"overlay").unwrap();
    }
    let groups = [ModFeatureGroup {
        id: "d2rnav_map".into(),
        recipe_version: 1,
        fingerprint: "unknown-zhCN-Map".into(),
        reused_from_source: true,
    }];
    for _ in 0..2 {
        normalize_map_resources(&mpq, &groups).unwrap();
        for path in &paths {
            let result = super::parse_json_value(&super::read_utf8(path).unwrap()).unwrap();
            assert_eq!(
                result,
                serde_json::json!({"children":[unrelated, {"name":"custom","children":[]}]})
            );
        }
        assert!(files.iter().all(|p| !p.exists()));
    }
    fs::remove_dir_all(mpq).unwrap();
}

#[test]
fn hud_cleanup_preserves_staged_automap_resources() {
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
    normalize_map_resources(&staged, &[]).unwrap();
    for mode in ["Full", "Head", "Feet", "Map", "MapWalk"] {
        let group = ModFeatureGroup {
            id: format!("d2rnav_{}", mode.to_ascii_lowercase()),
            recipe_version: 1,
            fingerprint: format!("4.2.0-zhCN-{mode}"),
            reused_from_source: true,
        };
        let groups = [group];
        normalize_map_resources(&staged, &groups).unwrap();
        normalize_map_resources(&staged, &groups).unwrap();
        for name in icons {
            assert_eq!(
                fs::read(staged.join(relative).join(name)).unwrap(),
                b"source"
            );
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
    if !matches!(mode, "Full" | "Head" | "Feet" | "Map" | "MapWalk")
        || !dir.join("data/hd/shaders/ps_ui_p.bin").is_file()
        || dir
            .join("data/global/ui/layouts/d2rnavoverlayhd.json")
            .is_file()
            != !matches!(mode, "Map" | "MapWalk")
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
