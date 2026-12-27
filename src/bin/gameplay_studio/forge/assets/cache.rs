//! One bounded, atomically replaced slot per recipe ID. Copy operations keep
//! only a receipt, never a second copy of an artist's WAV or large model.
//! A hit is a hint: callers still validate against the actual source.
use super::*;

const MAGIC: &[u8; 8] = b"ForgeA01";
const HEADER: usize = 8 + 64 + 64;
const MAX_CACHE: u64 = 1 << 30;

// Decoded facts are kept in one live service, never deserialized from
// disk. The caller hashes both the source and cached artifact on every hit.
impl Verified {
    pub(super) fn recall(&self, key: &str, hash: &str) -> Option<Value> {
        self.0
            .get(key)
            .filter(|(stored, _)| stored == hash)
            .map(|(_, info)| info.clone())
    }

    pub(super) fn remember(&mut self, key: &str, hash: &str, info: &Value) {
        if !serde_json::to_vec(info).is_ok_and(|v| v.len() <= 32 << 10) {
            return;
        }
        if self.0.len() >= MAX_RECIPES && !self.0.contains_key(key) {
            self.0.clear();
        }
        self.0
            .insert(key.to_owned(), (hash.to_owned(), info.clone()));
    }
}

pub(super) struct Cache(PathBuf);

impl Cache {
    pub fn open(ws: &Workspace) -> Result<Self> {
        Ok(Self(transaction::home(ws)?.join("asset-cache")))
    }

    fn file(&self, id: &str) -> PathBuf {
        self.0.join(format!("{}.bin", sha256_hex(id.as_bytes())))
    }

    fn exists(path: &Path) -> Result<bool> {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
            Ok(_) => {
                plain(path)?;
                Ok(true)
            }
        }
    }

    pub fn load(
        &self,
        id: &str,
        key: &str,
        copy: Option<&str>,
    ) -> Result<Option<(String, Vec<u8>)>> {
        if !Self::exists(&self.0)? {
            return Ok(None);
        }
        ensure!(plain(&self.0)?.is_dir(), "invalid asset cache");
        let path = self.file(id);
        if !Self::exists(&path)? {
            return Ok(None);
        }
        let metadata = plain(&path)?;
        ensure!(metadata.is_file(), "invalid cache entry {id}");
        if metadata.len() > (SINGLE + HEADER) as u64
            || (copy.is_some() && metadata.len() != HEADER as u64)
        {
            return Ok(None);
        }
        let mut data = read_bounded(&path, SINGLE + HEADER)?;
        if data.len() < HEADER || &data[..8] != MAGIC || &data[8..72] != key.as_bytes() {
            return Ok(None);
        }
        let hash = &data[72..HEADER];
        if let Some(expected) = copy {
            return Ok((data.len() == HEADER && hash == expected.as_bytes())
                .then(|| (expected.to_owned(), Vec::new())));
        }
        let actual = sha256_hex(&data[HEADER..]);
        if data.len() == HEADER || hash != actual.as_bytes() {
            return Ok(None);
        }
        data.drain(..HEADER);
        Ok(Some((actual, data)))
    }

    pub fn store(&self, ws: &Workspace, items: &BTreeMap<String, Item>) -> Result<()> {
        if items.values().all(|v| v.hit) {
            return Ok(());
        }
        let _lock = transaction::lock(ws)?;
        let folder = transaction::folder(&transaction::home(ws)?, "asset-cache")?;
        ensure!(folder == self.0, "cache root changed");
        let mut entries = BTreeMap::new();
        let mut used = 0u64;
        for entry in fs::read_dir(&folder)? {
            let path = entry?.path();
            let meta = plain(&path)?;
            ensure!(
                meta.is_file() && entries.len() < 4096,
                "invalid or excessive asset cache"
            );
            used = used.checked_add(meta.len()).context("cache too large")?;
            entries.insert(path, meta.len());
        }
        for (id, item) in items.iter().filter(|(_, v)| !v.hit) {
            let path = self.file(id);
            let bytes = if item.copy { 0 } else { item.bytes.len() };
            used = used
                .checked_sub(*entries.get(&path).unwrap_or(&0))
                .and_then(|n| n.checked_add((bytes + HEADER) as u64))
                .context("cache size overflow")?;
            if !entries.contains_key(&path) {
                ensure!(entries.len() < 4096, "asset cache slot limit");
                entries.insert(path, 0);
            }
        }
        ensure!(
            used <= MAX_CACHE,
            "asset cache exceeds 1 GiB; clear this project's StudioOutput asset-cache"
        );
        for (id, item) in items.iter().filter(|(_, v)| !v.hit) {
            let mut temp = tempfile::NamedTempFile::new_in(&folder)?;
            temp.write_all(MAGIC)?;
            temp.write_all(item.key.as_bytes())?;
            temp.write_all(item.hash.as_bytes())?;
            if !item.copy {
                temp.write_all(&item.bytes)?;
            }
            temp.as_file().sync_all()?;
            let path = self.file(id);
            if Self::exists(&path)? {
                ensure!(plain(&path)?.is_file(), "invalid cache slot");
            }
            temp.persist(path).map_err(|e| e.error)?;
        }
        Ok(())
    }
}
