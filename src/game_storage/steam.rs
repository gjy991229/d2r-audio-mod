//! Steam D2R static container: TVFS directory tables and offset-addressed BLTE spans.
use flate2::read::ZlibDecoder;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
type Key = [u8; 16];
const LIMIT: usize = 256 * 1024 * 1024;
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "无效或尚未支持的 Steam 数据格式",
    )
}
fn take<'a>(data: &mut &'a [u8], size: usize) -> io::Result<&'a [u8]> {
    let (a, b) = data.split_at_checked(size).ok_or_else(invalid)?;
    *data = b;
    Ok(a)
}
fn number(bytes: &[u8]) -> usize {
    bytes.iter().fold(0, |n, b| (n << 8) | usize::from(*b))
}
fn key(text: &str) -> io::Result<Key> {
    if text.len() != 32 || !text.is_ascii() {
        return Err(invalid());
    }
    let mut k = [0; 16];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| invalid())?;
    }
    Ok(k)
}
fn normalize(path: &str) -> String {
    path.trim_start_matches('/')
        .replace(['\\', ':'], "/")
        .to_ascii_lowercase()
}
struct Span {
    key: Key,
    offset: usize,
    size: usize,
}
pub(crate) struct StaticStorage {
    dir: PathBuf,
    layout: [u32; 4],
    files: HashMap<String, Vec<Span>>,
    // Some TVFS names omit a separator. Only accept an unambiguous alternate spelling.
    aliases: HashMap<String, Option<String>>,
}
impl StaticStorage {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let config = fs::read_to_string(dir.join(".build.config"))?;
        let fields: HashMap<_, _> = config
            .lines()
            .filter_map(|s| s.split_once('='))
            .map(|(k, v)| (k.trim(), v.trim()))
            .collect();
        if fields.get("key-layout-index-bits") != Some(&"0") {
            return Err(invalid());
        }
        let layout: [u32; 4] = fields
            .get("key-layout-0")
            .ok_or_else(invalid)?
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| invalid())?
            .try_into()
            .map_err(|_| invalid())?;
        if layout[..3].iter().map(|b| u64::from(*b)).sum::<u64>() > 56 {
            return Err(invalid());
        }
        let get_key = |v: &str| key(v.split_whitespace().nth(1).ok_or_else(invalid)?);
        let root = get_key(fields.get("vfs-root").ok_or_else(invalid)?)?;
        let mut subdirs = HashSet::new();
        for (k, v) in fields {
            if k.strip_prefix("vfs-")
                .is_some_and(|n| n.parse::<u32>().is_ok())
            {
                subdirs.insert(get_key(v)?);
            }
        }
        let mut store = Self {
            dir: dir.to_owned(),
            layout,
            files: HashMap::new(),
            aliases: HashMap::new(),
        };
        let bytes = store.blob(&root, LIMIT)?;
        store.directory(&bytes, "", &subdirs, 0)?;
        for path in store.files.keys() {
            let alias = path.replace('/', "");
            store
                .aliases
                .entry(alias)
                .and_modify(|p| *p = None)
                .or_insert_with(|| Some(path.clone()));
        }
        Ok(store)
    }
    fn blob(&self, key: &Key, limit: usize) -> io::Result<Vec<u8>> {
        let hi = u64::from_be_bytes(key[8..].try_into().unwrap());
        let [chunk_bits, archive_bits, offset_bits, scale] = self.layout;
        let mut remaining = 56;
        let mut field = |bits| {
            remaining -= bits;
            (hi >> remaining) & ((1u64 << bits) - 1)
        };
        let chunk = field(chunk_bits);
        let archive = field(archive_bits);
        let offset = field(offset_bits)
            .checked_mul(u64::from(scale.max(1)))
            .ok_or_else(invalid)?;
        let mut file = File::open(self.dir.join(format!("{chunk:02}-{archive:08x}.data")))?;
        file.seek(SeekFrom::Start(offset))?;
        let mut header = [0; 12];
        file.read_exact(&mut header)?;
        if header[0] == 0x78 {
            file.seek(SeekFrom::Start(offset))?;
            let mut out = Vec::new();
            ZlibDecoder::new(file)
                .take(limit as u64 + 1)
                .read_to_end(&mut out)?;
            if out.len() > limit {
                return Err(invalid());
            }
            return Ok(out);
        }
        let count = number(&header[9..12]);
        if &header[..4] != b"BLTE"
            || header[8] != 15
            || count == 0
            || count > 65535
            || number(&header[4..8]) != 12 + 24 * count
        {
            return Err(invalid());
        }
        let mut blocks = vec![0; 24 * count];
        file.read_exact(&mut blocks)?;
        let mut out = Vec::new();
        for block in blocks.as_chunks::<24>().0 {
            let compressed = number(&block[..4]);
            let raw = number(&block[4..8]);
            if compressed == 0 || compressed > LIMIT || raw > limit - out.len() {
                return Err(invalid());
            }
            let mut encoded = vec![0; compressed];
            file.read_exact(&mut encoded)?;
            let before = out.len();
            match encoded[0] {
                b'N' if encoded.len() - 1 == raw => out.extend_from_slice(&encoded[1..]),
                b'Z' => {
                    ZlibDecoder::new(&encoded[1..])
                        .take(raw as u64 + 1)
                        .read_to_end(&mut out)?;
                }
                _ => return Err(invalid()),
            }
            if out.len() - before != raw {
                return Err(invalid());
            }
        }
        Ok(out)
    }
    fn directory(
        &mut self,
        data: &[u8],
        prefix: &str,
        subdirs: &HashSet<Key>,
        depth: usize,
    ) -> io::Result<()> {
        if data.len() < 46 || &data[..5] != b"TVFS\x01" || data[6] != 16 || depth > 96 {
            return Err(invalid());
        }
        let table = |i| {
            let start = number(&data[i..i + 4]);
            let len = number(&data[i + 4..i + 8]);
            data.get(start..start + len).ok_or_else(invalid)
        };
        let paths = table(12)?;
        let vfs = table(20)?;
        let cft = table(28)?;
        self.walk(paths, prefix, vfs, cft, subdirs, depth)
    }
    fn walk(
        &mut self,
        mut paths: &[u8],
        prefix: &str,
        vfs: &[u8],
        cft: &[u8],
        subdirs: &HashSet<Key>,
        depth: usize,
    ) -> io::Result<()> {
        if depth > 96 {
            return Err(invalid());
        }
        let mut path = prefix.to_owned();
        while !paths.is_empty() {
            if paths.first() == Some(&0) {
                paths = &paths[1..];
                path.push('/');
            }
            if paths.first() != Some(&255) {
                let len = number(take(&mut paths, 1)?);
                path.push_str(std::str::from_utf8(take(&mut paths, len)?).map_err(|_| invalid())?);
            }
            if paths.first() == Some(&0) {
                paths = &paths[1..];
                path.push('/');
            }
            if paths.first() != Some(&255) {
                path.push('/');
                continue;
            }
            paths = &paths[1..];
            let node = number(take(&mut paths, 4)?);
            if node & 0x80000000 != 0 {
                let size = (node & 0x7fffffff).checked_sub(4).ok_or_else(invalid)?;
                self.walk(take(&mut paths, size)?, &path, vfs, cft, subdirs, depth + 1)?;
            } else {
                let mut record = vfs.get(node..).ok_or_else(invalid)?;
                let count = number(take(&mut record, 1)?);
                if count == 0 || count > 224 {
                    return Err(invalid());
                }
                let width = if cft.len() > 0xffffff {
                    4
                } else if cft.len() > 65535 {
                    3
                } else if cft.len() > 255 {
                    2
                } else {
                    1
                };
                let mut spans = Vec::with_capacity(count);
                for _ in 0..count {
                    let offset = number(take(&mut record, 4)?);
                    let size = number(take(&mut record, 4)?);
                    let k = number(take(&mut record, width)?);
                    spans.push(Span {
                        key: cft.get(k..k + 16).ok_or_else(invalid)?.try_into().unwrap(),
                        offset,
                        size,
                    });
                }
                if count == 1 && subdirs.contains(&spans[0].key) {
                    let child = self.blob(&spans[0].key, LIMIT)?;
                    self.directory(&child, &format!("{path}/"), subdirs, depth + 1)?;
                } else {
                    self.files.insert(normalize(&path), spans);
                }
            }
            path.truncate(prefix.len());
        }
        Ok(())
    }
    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let path = normalize(path);
        let spans = self
            .files
            .get(&path)
            .or_else(|| {
                self.aliases
                    .get(&path.replace('/', ""))
                    .and_then(Option::as_ref)
                    .and_then(|p| self.files.get(p))
            })
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path))?;
        let size = spans
            .iter()
            .map(|span| span.offset + span.size)
            .max()
            .unwrap_or(0);
        if size > LIMIT {
            return Err(invalid());
        }
        let mut out = vec![0; size];
        for span in spans {
            let blob = self
                .blob(&span.key, span.size)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            if blob.len() != span.size {
                return Err(invalid());
            }
            out[span.offset..span.offset + span.size].copy_from_slice(&blob);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn reads_a_named_asset_from_static_storage_without_battle_net_metadata() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let name = b"data/data/global/excel/levels.txt";
        let mut paths = vec![name.len() as u8];
        paths.extend(name);
        paths.extend([255, 0, 0, 0, 0]);
        let spans = [1, 0, 0, 0, 0, 0, 0, 0, 5, 0];
        let mut directory = vec![0; 46];
        directory[..5].copy_from_slice(b"TVFS\x01");
        directory[6] = 16;
        let mut file_key = [0; 16];
        file_key[10] = 1;
        for (i, part) in [paths.as_slice(), &spans, &file_key]
            .into_iter()
            .enumerate()
        {
            let start = directory.len() as u32;
            directory[12 + i * 8..16 + i * 8].copy_from_slice(&start.to_be_bytes());
            directory[16 + i * 8..20 + i * 8].copy_from_slice(&(part.len() as u32).to_be_bytes());
            directory.extend_from_slice(part);
        }
        let mut compressed =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        compressed.write_all(&directory).unwrap();
        fs::write(dir.join("00-00000000.data"), compressed.finish().unwrap()).unwrap();
        let mut blte = b"BLTE\0\0\0\x24\x0f\0\0\x01\0\0\0\x06\0\0\0\x05".to_vec();
        blte.extend([0; 16]);
        blte.extend(b"Ntable");
        fs::write(dir.join("00-00000001.data"), blte).unwrap();
        fs::write(dir.join(".build.config"),"vfs-root = 00000000000000000000000000000000 00000000000000000000000000000000\nkey-layout-index-bits = 0\nkey-layout-0 = 8 8 40 1\n").unwrap();
        let storage = StaticStorage::open(&dir).unwrap();
        assert_eq!(
            storage.read(r"data:data\global\excel\levels.txt").unwrap(),
            b"table"
        );
        assert_eq!(
            storage.read("missing").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
