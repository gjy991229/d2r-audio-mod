//! Reads game assets by virtual name, independently of the distribution's archive layout.
use std::{io, path::Path};
mod steam;
pub(crate) enum Storage {
    BattleNet(casc_core::Storage),
    Steam(steam::StaticStorage),
}
impl Storage {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, String> {
        let root = root.as_ref();
        if root.join("data/.build.config").is_file() {
            return steam::StaticStorage::open(&root.join("data"))
                .map(Self::Steam)
                .map_err(|e| format!("读取 Steam 游戏数据失败: {e}"));
        }
        casc_core::Storage::open(root)
            .map(Self::BattleNet)
            .map_err(|e| e.to_string())
    }
    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        match self {
            Self::Steam(storage) => storage.read(path),
            Self::BattleNet(storage) => storage.read(path).map_err(|error| {
                let kind = match error {
                    casc_core::CascError::NotFound(_)
                    | casc_core::CascError::Backend { code: 2 | 3, .. } => io::ErrorKind::NotFound,
                    _ => io::ErrorKind::InvalidData,
                };
                io::Error::new(kind, error)
            }),
        }
    }
}
