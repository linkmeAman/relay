//! `relay-server matching-cards <folder>` import command (`ADR-066`).
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Component, Path, PathBuf},
};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::types::Uuid;

use crate::{
    config::{ConfigError, DatabaseConfig},
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, failure::storage_error,
        taste::PgTasteRepository,
    },
    modules::{
        taste::{CardImportError, CardImportService, ImportCard},
        uow::StorageError,
    },
};

pub const MAX_CARDS: usize = 1000;
pub const MAX_DESCRIPTION_CHARS: usize = 500;
pub const MAX_PICTURE_BYTES: usize = 307_200;
const MAX_CARDS_JSON_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCardEntry {
    id: Uuid,
    position: i32,
    language: String,
    description: String,
    file: String,
    rights: String,
    withdrawn: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FolderError {
    #[error("cards folder is missing or not a directory")]
    InvalidFolder,
    #[error("cards.json is missing")]
    MissingManifest,
    #[error("cards.json must be a regular file and not a symlink")]
    InvalidManifestFile,
    #[error("cards.json exceeds size limit")]
    ManifestTooLarge,
    #[error("cards.json is not a valid JSON array")]
    MalformedManifest,
    #[error("too many cards: maximum is {MAX_CARDS}")]
    TooManyCards,
    #[error("entry {entry}: {reason}")]
    Entry { entry: usize, reason: &'static str },
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Folder(#[from] FolderError),
    #[error(transparent)]
    Import(#[from] CardImportError),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

pub async fn run(folder: &Path) -> Result<(), RunError> {
    let db_config = DatabaseConfig::from_env(|name| std::env::var(name).ok())?;
    crate::telemetry::init_tracing();
    let cards = read_folder(folder)?;
    let pool = postgres::connect_pool(&db_config)
        .await
        .map_err(storage_error("matching_cards.connect"))?;
    let service = CardImportService::new(
        PgUnitOfWork::new(pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
    );
    let result = service.import(&cards).await;
    pool.close().await;
    let counts = result?;
    println!(
        "inserted={} updated={} withdrawn={} pictures={}",
        counts.inserted, counts.updated, counts.withdrawn, counts.pictures
    );
    Ok(())
}

/// Reads and validates `<folder>/cards.json` and every referenced picture without database I/O.
pub fn read_folder(folder: &Path) -> Result<Vec<ImportCard>, FolderError> {
    let folder_meta = fs::symlink_metadata(folder).map_err(|_| FolderError::InvalidFolder)?;
    if folder_meta.file_type().is_symlink() || !folder_meta.is_dir() {
        return Err(FolderError::InvalidFolder);
    }
    let folder_real = fs::canonicalize(folder).map_err(|_| FolderError::InvalidFolder)?;
    let values = read_manifest_values(&folder_real)?;
    if values.len() > MAX_CARDS {
        return Err(FolderError::TooManyCards);
    }

    let mut seen_ids = HashSet::with_capacity(values.len());
    let mut seen_positions = HashSet::with_capacity(values.len());
    let mut cards = Vec::with_capacity(values.len());
    for (idx, value) in values.into_iter().enumerate() {
        let entry = idx + 1;
        let card = parse_and_validate_entry(
            entry,
            value,
            &folder_real,
            &mut seen_ids,
            &mut seen_positions,
        )?;
        cards.push(card);
    }
    Ok(cards)
}

fn read_manifest_values(folder_real: &Path) -> Result<Vec<serde_json::Value>, FolderError> {
    let manifest_path = folder_real.join("cards.json");
    let meta = match fs::symlink_metadata(&manifest_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Err(FolderError::MissingManifest),
        Err(_) => return Err(FolderError::InvalidManifestFile),
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(FolderError::InvalidManifestFile);
    }
    if meta.len() > MAX_CARDS_JSON_BYTES {
        return Err(FolderError::ManifestTooLarge);
    }
    let file = File::open(&manifest_path).map_err(|_| FolderError::InvalidManifestFile)?;
    let mut bytes = Vec::new();
    file.take(MAX_CARDS_JSON_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| FolderError::InvalidManifestFile)?;
    if bytes.len() as u64 > MAX_CARDS_JSON_BYTES {
        return Err(FolderError::ManifestTooLarge);
    }
    serde_json::from_slice::<Vec<serde_json::Value>>(&bytes)
        .map_err(|_| FolderError::MalformedManifest)
}

fn parse_and_validate_entry(
    entry: usize,
    value: serde_json::Value,
    folder_real: &Path,
    seen_ids: &mut HashSet<Uuid>,
    seen_positions: &mut HashSet<i32>,
) -> Result<ImportCard, FolderError> {
    let raw: RawCardEntry = serde_json::from_value(value).map_err(|_| FolderError::Entry {
        entry,
        reason: "invalid card fields or unknown JSON field",
    })?;
    if raw.position <= 0 {
        return Err(FolderError::Entry {
            entry,
            reason: "position must be positive",
        });
    }
    if !seen_ids.insert(raw.id) {
        return Err(FolderError::Entry {
            entry,
            reason: "duplicate card id",
        });
    }
    if !seen_positions.insert(raw.position) {
        return Err(FolderError::Entry {
            entry,
            reason: "duplicate card position",
        });
    }
    if raw.language.len() != 2 || !raw.language.bytes().all(|b| b.is_ascii_lowercase()) {
        return Err(FolderError::Entry {
            entry,
            reason: "language must be two lowercase letters",
        });
    }
    if raw.description.trim().is_empty() || raw.description.chars().count() > MAX_DESCRIPTION_CHARS
    {
        return Err(FolderError::Entry {
            entry,
            reason: "description must be 1 to 500 characters",
        });
    }
    if raw.rights.trim().is_empty() {
        return Err(FolderError::Entry {
            entry,
            reason: "rights must not be empty",
        });
    }
    let (media_type, picture_bytes, picture_hash) = read_card_image(folder_real, &raw.file, entry)?;
    Ok(ImportCard {
        entry_number: entry,
        id: raw.id,
        position: raw.position,
        language: raw.language,
        description: raw.description,
        picture_hash,
        media_type: media_type.to_owned(),
        picture_bytes,
        rights: raw.rights,
        withdrawn: raw.withdrawn,
    })
}

fn read_card_image(
    folder_real: &Path,
    rel_str: &str,
    entry: usize,
) -> Result<(&'static str, Vec<u8>, [u8; 32]), FolderError> {
    if rel_str.is_empty() || rel_str.contains('\0') {
        return Err(FolderError::Entry {
            entry,
            reason: "picture file is missing",
        });
    }
    let rel_path = resolve_safe_relative(folder_real, rel_str, entry)?;
    let full_path = folder_real.join(&rel_path);
    let meta = fs::symlink_metadata(&full_path).map_err(|err| FolderError::Entry {
        entry,
        reason: if err.kind() == ErrorKind::NotFound {
            "picture file is missing"
        } else {
            "cannot inspect picture file"
        },
    })?;
    if meta.file_type().is_symlink() {
        return Err(FolderError::Entry {
            entry,
            reason: "picture path must not be a symlink",
        });
    }
    if !meta.is_file() {
        return Err(FolderError::Entry {
            entry,
            reason: "picture path is not a regular file",
        });
    }
    let canonical = fs::canonicalize(&full_path).map_err(|_| FolderError::Entry {
        entry,
        reason: "cannot resolve picture file",
    })?;
    if !canonical.starts_with(folder_real) {
        return Err(FolderError::Entry {
            entry,
            reason: "picture path leaves the folder",
        });
    }
    if meta.len() > MAX_PICTURE_BYTES as u64 {
        return Err(FolderError::Entry {
            entry,
            reason: "picture exceeds 300 KB",
        });
    }
    read_and_check_bytes(&full_path, entry)
}

fn resolve_safe_relative(
    folder_real: &Path,
    rel_str: &str,
    entry: usize,
) -> Result<PathBuf, FolderError> {
    let mut rel = PathBuf::new();
    let mut normal_count = 0usize;
    for comp in Path::new(rel_str).components() {
        match comp {
            Component::Normal(seg) => {
                rel.push(seg);
                normal_count += 1;
                let partial = folder_real.join(&rel);
                match fs::symlink_metadata(&partial) {
                    Ok(m) if m.file_type().is_symlink() => {
                        return Err(FolderError::Entry {
                            entry,
                            reason: "picture path must not be a symlink",
                        });
                    }
                    Ok(_) => {}
                    Err(err) if err.kind() == ErrorKind::NotFound => {
                        return Err(FolderError::Entry {
                            entry,
                            reason: "picture file is missing",
                        });
                    }
                    Err(_) => {
                        return Err(FolderError::Entry {
                            entry,
                            reason: "cannot inspect picture path",
                        });
                    }
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(FolderError::Entry {
                    entry,
                    reason: "picture path leaves the folder",
                });
            }
        }
    }
    if normal_count == 0 {
        return Err(FolderError::Entry {
            entry,
            reason: "picture file is missing",
        });
    }
    Ok(rel)
}

fn read_and_check_bytes(
    full_path: &Path,
    entry: usize,
) -> Result<(&'static str, Vec<u8>, [u8; 32]), FolderError> {
    let file = File::open(full_path).map_err(|_| FolderError::Entry {
        entry,
        reason: "cannot open picture file",
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_PICTURE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| FolderError::Entry {
            entry,
            reason: "cannot read picture file",
        })?;
    if bytes.len() > MAX_PICTURE_BYTES {
        return Err(FolderError::Entry {
            entry,
            reason: "picture exceeds 300 KB",
        });
    }
    let media_type = detect_media_type(&bytes).ok_or(FolderError::Entry {
        entry,
        reason: "picture is not WebP or JPEG",
    })?;
    let hash: [u8; 32] = Sha256::digest(&bytes).into();
    Ok((media_type, bytes, hash))
}

fn detect_media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.len() >= 3 && bytes[0..3] == [0xFF, 0xD8, 0xFF] {
        Some("image/jpeg")
    } else {
        None
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "relay-matching-cards-test-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn webp_bytes() -> Vec<u8> {
        b"RIFF\x04\x00\x00\x00WEBP".to_vec()
    }

    fn jpeg_bytes() -> Vec<u8> {
        vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]
    }

    fn write_entry(dir: &Path, entries: serde_json::Value) {
        fs::write(
            dir.join("cards.json"),
            serde_json::to_vec(&entries).unwrap(),
        )
        .unwrap();
    }

    fn valid_entry(id: Uuid, position: i32, file: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id,
            "position": position,
            "language": "en",
            "description": "secret-description-text",
            "file": file,
            "rights": "secret-rights-text",
            "withdrawn": false,
        })
    }

    #[test]
    fn refuses_every_invalid_folder_without_disclosing_contents() {
        let dir = TempDir::new();
        assert_eq!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::MissingManifest
        );
        assert_eq!(
            read_folder(&dir.0.join("missing")).unwrap_err(),
            FolderError::InvalidFolder
        );

        let id1 = Uuid::now_v7();
        let id2 = Uuid::now_v7();

        // Missing file
        write_entry(
            &dir.0,
            serde_json::json!([valid_entry(id1, 1, "missing.webp")]),
        );
        let err = read_folder(&dir.0).unwrap_err();
        assert!(matches!(err, FolderError::Entry { entry: 1, .. }));
        assert!(!err.to_string().contains("secret-"));

        // Larger than 300 KB (307201 bytes fails, 307200 succeeds)
        let mut oversized = webp_bytes();
        oversized.resize(MAX_PICTURE_BYTES + 1, 0);
        fs::write(dir.0.join("big.webp"), &oversized).unwrap();
        write_entry(&dir.0, serde_json::json!([valid_entry(id1, 1, "big.webp")]));
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 1, .. }
        ));
        let mut exact = webp_bytes();
        exact.resize(MAX_PICTURE_BYTES, 0);
        fs::write(dir.0.join("exact.webp"), &exact).unwrap();
        write_entry(
            &dir.0,
            serde_json::json!([valid_entry(id1, 1, "exact.webp")]),
        );
        assert_eq!(
            read_folder(&dir.0).unwrap()[0].picture_bytes.len(),
            MAX_PICTURE_BYTES
        );

        // Wrong magic bytes (PNG disguised as .jpg, plain text, truncated)
        fs::write(dir.0.join("fake.jpg"), b"\x89PNG\r\n\x1a\n").unwrap();
        write_entry(&dir.0, serde_json::json!([valid_entry(id1, 1, "fake.jpg")]));
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 1, .. }
        ));
        fs::write(dir.0.join("short.webp"), b"RIFF1234WEB").unwrap();
        write_entry(
            &dir.0,
            serde_json::json!([valid_entry(id1, 1, "short.webp")]),
        );
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 1, .. }
        ));

        // Symlink file and symlink directory
        fs::write(dir.0.join("real.webp"), webp_bytes()).unwrap();
        symlink(dir.0.join("real.webp"), dir.0.join("link.webp")).unwrap();
        write_entry(
            &dir.0,
            serde_json::json!([valid_entry(id1, 1, "link.webp")]),
        );
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 1, .. }
        ));

        let outside = TempDir::new();
        fs::write(outside.0.join("out.jpg"), jpeg_bytes()).unwrap();
        symlink(&outside.0, dir.0.join("sub")).unwrap();
        write_entry(
            &dir.0,
            serde_json::json!([valid_entry(id1, 1, "sub/out.jpg")]),
        );
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 1, .. }
        ));

        // Leaves the folder (parent traversal and absolute path)
        for bad_path in ["../outside.jpg", "nested/../../outside.jpg", "/etc/passwd"] {
            write_entry(&dir.0, serde_json::json!([valid_entry(id1, 1, bad_path)]));
            assert!(matches!(
                read_folder(&dir.0).unwrap_err(),
                FolderError::Entry { entry: 1, .. }
            ));
        }

        // Empty or >500-char description (500 succeeds)
        for bad_desc in ["", "   ", &"x".repeat(501)] {
            let mut item = valid_entry(id1, 1, "real.webp");
            item["description"] = serde_json::json!(bad_desc);
            write_entry(&dir.0, serde_json::json!([item]));
            assert!(matches!(
                read_folder(&dir.0).unwrap_err(),
                FolderError::Entry { entry: 1, .. }
            ));
        }
        let mut exact_desc = valid_entry(id1, 1, "real.webp");
        exact_desc["description"] = serde_json::json!("é".repeat(500));
        write_entry(&dir.0, serde_json::json!([exact_desc]));
        assert_eq!(read_folder(&dir.0).unwrap().len(), 1);

        // Empty rights
        for bad_rights in ["", " \t "] {
            let mut item = valid_entry(id1, 1, "real.webp");
            item["rights"] = serde_json::json!(bad_rights);
            write_entry(&dir.0, serde_json::json!([item]));
            assert!(matches!(
                read_folder(&dir.0).unwrap_err(),
                FolderError::Entry { entry: 1, .. }
            ));
        }

        // Duplicate ID (entry 2)
        write_entry(
            &dir.0,
            serde_json::json!([
                valid_entry(id1, 1, "real.webp"),
                valid_entry(id1, 2, "real.webp")
            ]),
        );
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 2, .. }
        ));

        // Duplicate position (entry 2) and non-positive position
        write_entry(
            &dir.0,
            serde_json::json!([
                valid_entry(id1, 1, "real.webp"),
                valid_entry(id2, 1, "real.webp")
            ]),
        );
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 2, .. }
        ));
        write_entry(
            &dir.0,
            serde_json::json!([valid_entry(id1, 0, "real.webp")]),
        );
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 1, .. }
        ));

        // Language not two lowercase letters
        for bad_lang in ["EN", "eng", "e", "12", "e1"] {
            let mut item = valid_entry(id1, 1, "real.webp");
            item["language"] = serde_json::json!(bad_lang);
            write_entry(&dir.0, serde_json::json!([item]));
            assert!(matches!(
                read_folder(&dir.0).unwrap_err(),
                FolderError::Entry { entry: 1, .. }
            ));
        }

        // Unknown JSON field
        let mut extra = valid_entry(id1, 1, "real.webp");
        extra
            .as_object_mut()
            .unwrap()
            .insert("extra".into(), serde_json::json!(1));
        write_entry(&dir.0, serde_json::json!([extra]));
        let err = read_folder(&dir.0).unwrap_err();
        assert!(matches!(err, FolderError::Entry { entry: 1, .. }));
        assert!(!err.to_string().contains("secret-"));

        // More than 1000 cards (1001 fails)
        let too_many: Vec<_> = (1..=1001)
            .map(|pos| valid_entry(Uuid::now_v7(), pos, "real.webp"))
            .collect();
        write_entry(&dir.0, serde_json::Value::Array(too_many));
        assert_eq!(read_folder(&dir.0).unwrap_err(), FolderError::TooManyCards);

        // Symlink cards.json is refused
        fs::write(outside.0.join("cards.json"), b"[]").unwrap();
        fs::remove_file(dir.0.join("cards.json")).unwrap();
        symlink(outside.0.join("cards.json"), dir.0.join("cards.json")).unwrap();
        assert_eq!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::InvalidManifestFile
        );

        // Malformed cards.json and directory cards.json are refused
        fs::remove_file(dir.0.join("cards.json")).unwrap();
        fs::write(dir.0.join("cards.json"), b"{}").unwrap();
        assert_eq!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::MalformedManifest
        );
        fs::remove_file(dir.0.join("cards.json")).unwrap();
        fs::create_dir(dir.0.join("cards.json")).unwrap();
        assert_eq!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::InvalidManifestFile
        );
        fs::remove_dir(dir.0.join("cards.json")).unwrap();

        // Empty picture file, directory picture path, and empty/dot picture path are refused
        fs::write(dir.0.join("empty.webp"), b"").unwrap();
        write_entry(
            &dir.0,
            serde_json::json!([valid_entry(id1, 1, "empty.webp")]),
        );
        assert!(matches!(
            read_folder(&dir.0).unwrap_err(),
            FolderError::Entry { entry: 1, .. }
        ));
        fs::create_dir(dir.0.join("picdir")).unwrap();
        for bad in ["picdir", "", "."] {
            write_entry(&dir.0, serde_json::json!([valid_entry(id1, 1, bad)]));
            assert!(matches!(
                read_folder(&dir.0).unwrap_err(),
                FolderError::Entry { entry: 1, .. }
            ));
        }
    }
}
