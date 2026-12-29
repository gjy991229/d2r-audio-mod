//! D2R resource composition. A packaged layer is based on the game, an edit on
//! the snapshot it read. Always rebase against the current staged file.
use super::{
    decode_excel_text, parse_json_value, read_local_or_casc_json, write_file, AudioModCompatibility,
};
use crate::game_storage::Storage;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct JsonEdit {
    path: PathBuf,
    base: Value,
}
impl JsonEdit {
    pub(super) fn open(
        root: &Path,
        storage: Option<&Storage>,
        rel: &str,
    ) -> Result<(Self, Value), String> {
        let base = read_local_or_casc_json(root, storage, rel)?;
        Ok((
            Self {
                path: root.join(rel),
                base: base.clone(),
            },
            base,
        ))
    }
    pub(super) fn save(self, document: &Value) -> Result<(), String> {
        let mut final_doc = if self.path.is_file() {
            parse_json_value(&super::read_utf8(&self.path)?)?
        } else {
            self.base.clone()
        };
        delta(&self.base, document, &mut final_doc);
        write_file(
            &self.path,
            serde_json::to_vec_pretty(&final_doc).map_err(|e| e.to_string())?,
        )
    }
}

// Complete, byte-validated templates and binary assets have a single owner.
// Keep the preceding layer's backup where required by the caller.
pub(super) fn exact(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_file(path, bytes)
}

pub(super) fn write_table(path: &Path, base: &str, patch: &str) -> Result<(), String> {
    let local = if path.is_file() {
        super::read_excel_text(path)?
    } else {
        String::new()
    };
    if local.is_empty() || base == local {
        return write_file(path, patch);
    }
    let merged = table(base, patch, &local).map_err(|e| format!("{}: {e}", path.display()))?;
    write_file(path, merged)
}

fn json(bytes: &[u8]) -> Result<Value, String> {
    parse_json_value(std::str::from_utf8(bytes).map_err(|e| e.to_string())?)
}

fn compose(
    rel: &str,
    base: Option<&[u8]>,
    local: &[u8],
    incoming: &[u8],
) -> Result<Vec<u8>, String> {
    if local.is_empty() || Some(local) == base || incoming == local {
        return Ok(incoming.to_vec());
    }
    if Some(incoming) == base {
        return Ok(local.to_vec());
    }
    if rel.ends_with(".json") {
        let patch = json(incoming)?;
        let mut current = json(local)?;
        let original = match base {
            Some(bytes) => json(bytes)?,
            None => Value::Null,
        };
        delta(&original, &patch, &mut current);
        return serde_json::to_vec(&current).map_err(|e| e.to_string());
    }
    if rel.ends_with(".txt") && incoming.contains(&b'\t') {
        let original = base.ok_or("缺少可比较的原版数据表")?;
        return Ok(table(
            &decode_excel_text(original)?,
            &decode_excel_text(incoming)?,
            &decode_excel_text(local)?,
        )?
        .into_bytes());
    }
    Ok(incoming.to_vec())
}

/// Apply an independent data tree after generated edits, in deterministic order.
/// Only a real NotFound means a new resource. I/O or decode errors abort staging.
pub(super) fn overlay(
    storage: &Storage,
    root: &Path,
    mpq: &Path,
    owner: &str,
    log: &mut Vec<AudioModCompatibility>,
) -> Result<(), String> {
    let mut todo = vec![root.join("data")];
    while let Some(path) = todo.pop() {
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 1024 != 0 {
            return Err("资源目录含链接".into());
        }
        if meta.is_dir() {
            let mut entries = fs::read_dir(path)
                .map_err(|e| e.to_string())?
                .map(|e| e.map(|item| item.path()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            entries.sort();
            todo.extend(entries);
            continue;
        }
        if !meta.is_file() {
            return Err("资源包含特殊文件".into());
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let target = mpq.join(&rel);
        // Map and MapWalk include stock icons. Keep source Mod overrides.
        if target.is_file()
            && matches!(
                rel.to_ascii_lowercase().as_str(),
                "data/hd/global/ui/automap/units.sprite"
                    | "data/hd/global/ui/automap/units.lowend.sprite"
            )
        {
            continue;
        }
        let incoming = fs::read(&path).map_err(|e| e.to_string())?;
        if !target.is_file() {
            exact(&target, &incoming)?;
            continue;
        }
        let local = fs::read(&target).map_err(|e| e.to_string())?;
        if local == incoming {
            continue;
        }
        let lower = rel.to_ascii_lowercase();
        let structured =
            lower.ends_with(".json") || (lower.ends_with(".txt") && incoming.contains(&b'\t'));
        let bytes = if structured && !local.is_empty() {
            let base = match storage.read(&super::casc_path(&rel)) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("读取原版 {rel}: {e}")),
            };
            compose(&lower, base.as_deref(), &local, &incoming)
                .map_err(|e| format!("融合 {owner} {rel}: {e}"))?
        } else {
            incoming.clone()
        };
        if bytes == local {
            continue;
        }
        let action = if bytes == incoming {
            "replace_resource"
        } else {
            "merge_resource"
        };
        write_file(&target, &bytes)?;
        log.push(AudioModCompatibility {
            target: rel,
            action: action.into(),
            detail: owner.into(),
        });
    }
    Ok(())
}

fn key(v: &Value) -> Option<(&str, &Value)> {
    ["name", "path", "id", "tileIdentifier", "type"]
        .into_iter()
        .find_map(|k| {
            v.get(k)
                .filter(|x| x.is_string() || x.is_number())
                .map(|x| (k, x))
        })
}
fn delta(base: &Value, incoming: &Value, local: &mut Value) {
    if base == incoming || local == incoming {
        return;
    }
    if local == base {
        *local = incoming.clone();
        return;
    }
    // If two layers introduce the same container, merge their members too.
    if base.is_null() && incoming.is_object() && local.is_object() {
        return delta(&serde_json::json!({}), incoming, local);
    }
    if base.is_null() && incoming.is_array() && local.is_array() {
        return delta(&serde_json::json!([]), incoming, local);
    }
    match (base, incoming, &mut *local) {
        (Value::Object(b), Value::Object(n), Value::Object(l)) => {
            for k in b.keys().filter(|k| !n.contains_key(*k)) {
                l.remove(k);
            }
            for (k, v) in n {
                if b.get(k) == Some(v) {
                    continue;
                }
                if let Some(dst) = l.get_mut(k) {
                    delta(b.get(k).unwrap_or(&Value::Null), v, dst)
                } else {
                    l.insert(k.clone(), v.clone());
                }
            }
        }
        (Value::Array(b), Value::Array(n), Value::Array(l))
            if n.iter().all(|v| key(v).is_some()) && b.iter().all(|v| key(v).is_some()) =>
        {
            // Distinguish repeated component names by occurrence.
            for (i, v) in n.iter().enumerate() {
                let same = |item: &&Value| key(item) == key(v);
                let index = n[..i].iter().filter(same).count();
                let old = b.iter().filter(same).nth(index);
                if old == Some(v) {
                    continue;
                }
                let dst = l.iter_mut().filter(|x| key(x) == key(v)).nth(index);
                match (old, dst) {
                    (Some(o), Some(d)) => delta(o, v, d),
                    (None, Some(d)) => delta(&Value::Null, v, d),
                    (_, None) => l.push(v.clone()),
                }
            }
            for old in b {
                if !n.iter().any(|v| key(v) == key(old)) {
                    l.retain(|v| key(v) != key(old))
                }
            }
        }
        (Value::Array(b), Value::Array(n), Value::Array(l)) if n.starts_with(b) => {
            // An append-only patch must not replace unrelated unkeyed entries.
            for (i, item) in n.iter().enumerate().skip(b.len()) {
                if l.iter().filter(|v| *v == item).count()
                    <= n[..i].iter().filter(|v| *v == item).count()
                {
                    l.push(item.clone())
                }
            }
        }
        (Value::Array(b), Value::Array(n), Value::Array(l))
            if b.len() == n.len() && l.len() >= b.len() =>
        {
            for ((o, v), dst) in b.iter().zip(n).zip(l) {
                delta(o, v, dst)
            }
        }
        _ => *local = incoming.clone(),
    }
}

fn table(base: &str, incoming: &str, local: &str) -> Result<String, String> {
    fn rows(s: &str) -> Vec<Vec<&str>> {
        s.trim_start_matches('\u{feff}')
            .lines()
            .map(|line| line.split('\t').collect())
            .collect()
    }
    fn positions<'a>(rows: &[Vec<&'a str>], column: usize) -> HashMap<&'a str, Vec<usize>> {
        let mut map = HashMap::new();
        for (i, r) in rows.iter().enumerate().skip(1) {
            map.entry(r.get(column).copied().unwrap_or(""))
                .or_insert_with(Vec::new)
                .push(i)
        }
        map
    }
    let (b, n, mut l) = (rows(base), rows(incoming), rows(local));
    if b.is_empty() || n.is_empty() || l.is_empty() || b[0] != n[0] {
        return Err("基准表与补丁表的列定义不匹配".into());
    }
    let cols: Vec<_> = n[0]
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let occurrence = n[0][..i].iter().filter(|x| *x == k).count();
            l[0].iter()
                .enumerate()
                .filter(|(_, c)| *c == k)
                .nth(occurrence)
                .map(|(j, _)| j)
        })
        .collect();
    // Prefer a stable ID to display names, which may repeat or be translated.
    let id = ["*hcIdx", "Id", "code", "Sound"]
        .iter()
        .find_map(|candidate| n[0].iter().position(|h| h.eq_ignore_ascii_case(candidate)))
        .unwrap_or(0);
    let local_id = cols[id].ok_or_else(|| format!("缺少行标识列 {}", n[0][id]))?;
    let (original, mut target) = (positions(&b, id), positions(&l, local_id));
    let mut seen = HashMap::new();
    for row in n.iter().skip(1) {
        let row_id = row.get(id).copied().unwrap_or("");
        let count = seen.entry(row_id).or_insert(0usize);
        let old = original
            .get(row_id)
            .and_then(|v| v.get(*count))
            .map(|i| &b[*i]);
        let dst = target.get(row_id).and_then(|v| v.get(*count)).copied();
        *count += 1;
        if old == Some(row) {
            continue;
        }
        let index = if let Some(i) = dst {
            i
        } else {
            let index = l.len();
            target.entry(row_id).or_default().push(index);
            l.push(vec![""; l[0].len()]);
            index
        };
        for (i, col) in cols.iter().enumerate() {
            let value = row.get(i).copied().unwrap_or("");
            if dst.is_some() && old.is_some_and(|r| r.get(i).copied().unwrap_or("") == value) {
                continue;
            }
            let j = col.ok_or_else(|| format!("缺少列 {}", n[0][i]))?;
            if l[index].len() <= j {
                l[index].resize(j + 1, "")
            }
            l[index][j] = value;
        }
    }
    let eol = if local.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = l.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join(eol);
    if local.ends_with('\n') {
        out.push_str(eol)
    }
    if local.starts_with('\u{feff}') {
        out.insert(0, '\u{feff}')
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn fields_preserve_local_changes_and_prioritize_navigation() {
        let mut local = json!({"objects":[{"name":"custom"},{"name":"wp","size":4,"color":8}]});
        delta(
            &json!({"objects":[{"name":"wp","size":1,"color":1}]}),
            &json!({"objects":[{"name":"wp","size":2,"color":1},{"name":"marker"}]}),
            &mut local,
        );
        assert_eq!(
            local,
            json!({"objects":[{"name":"custom"},{"name":"wp","size":2,"color":8},{"name":"marker"}]})
        );
    }
    #[test]
    fn independent_edits_compose_regardless_of_order() {
        let original = json!({"children":[{"name":"a","fields":{"x":1,"y":2}}]});
        let a = json!({"children":[{"name":"a","fields":{"x":9,"y":2}}]});
        let b = json!({"children":[{"name":"a","fields":{"x":1,"y":8}},{"name":"extra"}]});
        let mut left = a.clone();
        let mut right = b.clone();
        delta(&original, &b, &mut left);
        delta(&original, &a, &mut right);
        assert_eq!(left, right);
        assert_eq!(left["children"][0]["fields"], json!({"x":9,"y":8}));
        delta(&original, &b, &mut left);
        assert_eq!(left, right);
    }
    #[test]
    fn new_containers_and_arrays_keep_both_layers() {
        let mut local = json!({"fields":{"first":true},"items":[1,2]});
        delta(
            &json!({"items":[1]}),
            &json!({"fields":{"second":true},"items":[1,3]}),
            &mut local,
        );
        assert_eq!(
            local,
            json!({"fields":{"first":true,"second":true},"items":[1,2,3]})
        );
    }
    #[test]
    fn table_matches_reordered_ids_and_duplicate_names() {
        let result = table(
            "name\tID\tv\nx\t1\t0\nx\t2\t0",
            "name\tID\tv\nx\t1\t9\nx\t2\t0",
            "ID\tname\tv\n2\tlocal\t8\n1\tx\t7",
        )
        .unwrap();
        assert_eq!(result, "ID\tname\tv\n2\tlocal\t8\n1\tx\t9");
    }
    #[test]
    fn table_merges_by_row_and_column() {
        let out = table(
            "id\ta\tb\n1\t0\t0\n",
            "id\ta\tb\n1\t9\t0\n2\t1\t1\n",
            "id\tb\ta\n3\t7\t7\n1\t4\t5\n",
        )
        .unwrap();
        assert_eq!(out, "id\tb\ta\n3\t7\t7\n1\t4\t9\n2\t1\t1\n");
    }
}
