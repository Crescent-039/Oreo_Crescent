//! A v2 campaign is a verified directory of independent *compiled* stages.
//! No scripts execute on the player host. Only the selected stage is expanded.
use super::*;

const TAG: &[u8; 8] = b"OREOPAK\x02";
const DIRECTORY: usize = 16 << 20;
pub(super) const MAX_BOOK: usize = 2 << 30;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Directory {
    version: u32,
    flow: String,
    stages: Vec<Part>,
    chunks: Vec<Blob>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    id: String,
    files: Vec<Item>,
}

pub(super) struct Book {
    start: u64,
    chunks: BTreeMap<String, Blob>,
    stages: BTreeMap<String, Vec<Item>>,
}

pub(super) fn open(path: &Path, expected: Option<&str>) -> Result<Build> {
    let mut magic = [0; 8];
    File::open(path)?.read_exact(&mut magic)?;
    if magic == *MAGIC {
        return decode(path, expected);
    }
    ensure!(magic == *TAG, "unknown campaign version");
    let (id, mut file) = open_bounded(path, expected, MAX_BOOK)?;
    file.read_exact(&mut magic)?;
    ensure!(magic == *TAG, "campaign changed");
    let total = file.metadata()?.len();
    let mut n = [0; 4];
    file.read_exact(&mut n)?;
    let size = u32::from_le_bytes(n) as usize;
    ensure!(
        (1..=DIRECTORY).contains(&size),
        "invalid stage directory size"
    );
    let mut digest = [0; 32];
    file.read_exact(&mut digest)?;
    let mut raw = vec![0; size];
    file.read_exact(&mut raw)?;
    ensure!(
        digest_hex(digest) == sha256_hex(&raw),
        "stage directory checksum mismatch"
    );
    let catalog: Directory = serde_json::from_slice(&raw)?;
    let (info, maps) = flow::book_info(catalog.flow.as_bytes())?;
    ensure!(
        catalog.version == 2 && catalog.stages.len() == maps.len() && catalog.chunks.len() <= 65536,
        "invalid stage directory"
    );
    let mut book = Book {
        start: file.stream_position()?,
        chunks: Default::default(),
        stages: Default::default(),
    };
    let (mut physical, mut logical) = (0u64, 0u64);
    for blob in catalog.chunks {
        valid_id(&blob.key)?;
        ensure!(
            (1..=SINGLE).contains(&(blob.plain as usize))
                && blob.stored > 0
                && blob.stored <= blob.plain
                && blob.zlib == (blob.stored < blob.plain)
                && blob.offset == physical,
            "invalid campaign block"
        );
        physical += u64::from(blob.stored);
        logical += u64::from(blob.plain);
        ensure!(
            logical <= 4u64 << 30 && book.chunks.insert(blob.key.clone(), blob).is_none(),
            "duplicate or oversized campaign payload"
        );
    }
    ensure!(
        book.start + physical == total,
        "truncated or trailing campaign payload"
    );
    let mut referenced = BTreeSet::new();
    let mut map_keys = BTreeMap::new();
    for part in catalog.stages {
        let id = part.id;
        let map = maps
            .get(&id)
            .context("unknown stage in campaign directory")?;
        let target = map
            .strip_prefix("project/")
            .map(|rel| format!("Maps/{rel}"));
        ensure!(
            (2..=2050).contains(&part.files.len()),
            "invalid file count for {id}"
        );
        let mut names = BTreeSet::new();
        let mut expanded = 0u64;
        for link in &part.files {
            let path = &link.name;
            allowed(path)?;
            ensure!(
                path != "flow.json" && names.insert(path.to_uppercase()),
                "ambiguous stage file {path}"
            );
            let blob = book.chunks.get(&link.blob).context("missing stage block")?;
            expanded += u64::from(blob.plain);
            ensure!(
                expanded <= (TOTAL + EXTRA) as u64,
                "stage {id} exceeds unpacked limit"
            );
            if path.starts_with("Maps/") {
                ensure!(
                    target.as_ref() == Some(path) && blob.plain <= 16 << 20,
                    "unexpected stage map {path}"
                );
                if let Some(other) = map_keys.insert(path.clone(), link.blob.clone()) {
                    ensure!(other == link.blob, "same map path has different contents");
                }
            }
            referenced.insert(link.blob.clone());
        }
        let has = |path: &str| part.files.iter().any(|link| link.name == path);
        ensure!(
            has(GAME) && has(HUD) && target.as_deref().is_none_or(has),
            "missing rules, HUD or map for stage {id}"
        );
        ensure!(
            book.stages.insert(id, part.files).is_none(),
            "duplicate campaign stage"
        );
    }
    ensure!(
        referenced.len() == book.chunks.len(),
        "unused campaign blocks"
    );
    let mut image = Image::default();
    image
        .files
        .insert("flow.json".into(), catalog.flow.into_bytes().into());
    let descriptor = json!({"id":id,"format":2,"bytes":total,"uniqueBytes":logical,
        "chunks":book.chunks.len(),"campaign":info});
    Ok(Build {
        image,
        names: vec![],
        descriptor,
        player_home: None,
        book: Some(book),
    })
}

impl Book {
    fn get(&self, file: &mut File, key: &str) -> Result<Bytes> {
        let block = self.chunks.get(key).context("missing block")?;
        file.seek(std::io::SeekFrom::Start(self.start + block.offset))?;
        let mut encoded = vec![0; block.stored as usize];
        file.read_exact(&mut encoded)?;
        let raw = plain_bytes(encoded, block.plain as usize, block.zlib)?;
        ensure!(sha256_hex(&raw) == key, "corrupt stage block {key}");
        Ok(raw.into())
    }
}
impl Build {
    // The library may ask for one PNG, never arbitrary files from the book
    // or the game directory. Do not unpack a stage to obtain the cover.
    pub(in super::super) fn cover_png(
        &self,
        path: &Path,
        id: &str,
        name: &str,
    ) -> Result<Option<Bytes>> {
        const CAP: usize = 5 << 20;
        let data = if let Some(book) = &self.book {
            let Some(item) = book
                .stages
                .get(id)
                .context("missing stage")?
                .iter()
                .find(|v| v.name == name)
            else {
                return Ok(None);
            };
            ensure!(
                book.chunks
                    .get(&item.blob)
                    .is_some_and(|v| v.plain as usize <= CAP),
                "cover exceeds 5 MiB"
            );
            book.get(&mut File::open(path)?, &item.blob)?
        } else {
            let Some(data) = self.image.files.get(name) else {
                return Ok(None);
            };
            data.clone()
        };
        ensure!(
            data.len() <= CAP && data.starts_with(b"\x89PNG\r\n\x1a\n"),
            "invalid cover PNG"
        );
        let (w, h) = image::ImageReader::with_format(
            std::io::Cursor::new(data.as_ref()),
            image::ImageFormat::Png,
        )
        .into_dimensions()?;
        ensure!(
            (1..=4096).contains(&w) && (1..=4096).contains(&h),
            "cover exceeds 4096 px"
        );
        Ok(Some(data))
    }

    pub(in super::super) fn preview_map(&self, path: &Path, id: &str, map: &str) -> Result<Bytes> {
        if let Some(book) = &self.book
            && let Some(rel) = map.strip_prefix("project/")
        {
            let target = format!("Maps/{rel}");
            let entry = book
                .stages
                .get(id)
                .context("missing stage")?
                .iter()
                .find(|f| f.name == target)
                .context("map not in stage")?;
            return book.get(&mut File::open(path)?, &entry.blob);
        }
        Ok(map_bytes(&self.image, map)?.into())
    }
    pub(in super::super) fn stage(&self, path: &Path, id: &str) -> Result<(Image, Vec<String>)> {
        let Some(book) = &self.book else {
            return Ok((self.image.clone(), self.names.clone()));
        };
        let mut file = File::open(path)?;
        let mut image = self.image.clone();
        let mut decoded: BTreeMap<&str, Bytes> = BTreeMap::new();
        for item in book.stages.get(id).context("unknown stage")? {
            let data = match decoded.get(item.blob.as_str()) {
                Some(bytes) => bytes.clone(),
                None => {
                    let bytes = book
                        .get(&mut file, &item.blob)
                        .with_context(|| format!("{id}/{}", item.name))?;
                    decoded.insert(&item.blob, bytes.clone());
                    bytes
                }
            };
            image.files.insert(item.name.clone(), data);
        }
        let game = runtime::decode_game(&image.files[GAME]).map_err(anyhow::Error::msg)?;
        runtime::decode_hud(&image.files[HUD], &game.plugins).map_err(anyhow::Error::msg)?;
        flow::validate_part(&image, Some(id))?;
        let names = game
            .plugins
            .iter()
            .map(|(name, version)| format!("{name}@{version}"))
            .collect();
        Ok((image, names))
    }
    pub(in super::super) fn check_parts(&self, path: &Path) -> Result<Value> {
        let mut parts = Vec::new();
        if let Some(book) = &self.book {
            for id in book.stages.keys() {
                let (image, names) = self
                    .stage(path, id)
                    .with_context(|| format!("stage {id}"))?;
                parts.push(json!({"stage":id,"files":image.files.len()-1,
                    "expanded":image.files.values().map(|s|s.len() as u64).sum::<u64>(),
                    "rules":sha256_hex(&image.files[GAME]),"plugins":names}));
            }
        }
        self.verify_unchanged(path)?;
        Ok(
            json!({"ok":true,"format":self.descriptor["format"],"id":self.descriptor["id"],
            "campaign":self.descriptor["campaign"],"parts":parts}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> Value {
        let flow = json!({"schema":1,"id":"book","plugin":"ice.beacon","title":"Test",
            "difficulties":[{"id":"story","title":"Story"}],
            "stages":[{"id":"one","title":"One","map":"project/one.map","objective":"One"},
                      {"id":"two","title":"Two","map":"project/two.map","objective":"Two"}]});
        let key = sha256_hex(b"map");
        let other = sha256_hex(b"two");
        let parts = ["one", "two"].map(|id| {
            json!({"id":id,"files":[{"name":GAME,"blob":key},{"name":HUD,"blob":key},
            {"name":format!("Maps/{id}.map"),"blob":if id=="one"{&key}else{&other}}]})
        });
        json!({"version":2,"flow":flow.to_string(),"stages":parts,
            "chunks":[{"key":key,"plain":3,"stored":3,"offset":0,"zlib":false},
                {"key":other,"plain":3,"stored":3,"offset":3,"zlib":false}]})
    }
    fn write(path: &Path, dir: &Value, data: &[u8]) -> Result<()> {
        let bytes = serde_json::to_vec(dir)?;
        let mut file = File::create(path)?;
        file.write_all(TAG)?;
        file.write_all(&(bytes.len() as u32).to_le_bytes())?;
        let mut sha = Sha256::new();
        sha.update(&bytes);
        file.write_all(&sha.finalize())?;
        file.write_all(&bytes)?;
        file.write_all(data)?;
        Ok(())
    }
    #[test]
    fn gameplay_studio_book_checks_catalog_and_defers_unselected_blocks() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("test.oreopak");
        let dir = demo();
        write(&path, &dir, b"maptwo")?;
        let b = open(&path, None)?;
        assert_eq!(b.image.files.len(), 1);
        assert_eq!(
            b.preview_map(&path, "two", "project/two.map")?.as_ref(),
            b"two"
        );
        assert!(b.preview_map(&path, "two", "project/one.map").is_err());
        assert!(b.stage(&path, "one").is_err()); // map bytes are not compiled rules
        write(&path, &dir, b"mapbad")?;
        assert!(b.verify_unchanged(&path).is_err());
        let b = open(&path, None)?;
        assert!(b.preview_map(&path, "two", "project/two.map").is_err());
        assert_eq!(
            b.preview_map(&path, "one", "project/one.map")?.as_ref(),
            b"map"
        );
        for (loc, value) in [
            ("/stages/0/files/0/name", json!("../other")),
            ("/stages/1/id", json!("one")),
            ("/chunks/1/offset", json!(0)),
            ("/chunks/0/plain", json!(0)),
            ("/version", json!(3)),
            ("/stages/1/files/2/name", json!("Maps/one.map")),
        ] {
            let mut bad = dir.clone();
            *bad.pointer_mut(loc).unwrap() = value;
            write(&path, &bad, b"maptwo")?;
            assert!(open(&path, None).is_err(), "{loc}");
        }
        write(&path, &dir, b"maptwo!")?;
        assert!(open(&path, None).is_err());
        Ok(())
    }
}
