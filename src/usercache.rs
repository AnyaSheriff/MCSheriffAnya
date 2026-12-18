//! Локальный список недавних игроков. Не участвует в авторизации или выдаче прав.
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use crate::commands_admin::utc_stamp;

const FILE: &str = "usercache.json";
const MAX_ENTRIES: usize = 1000;
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    uuid: String,
    #[serde(rename = "expiresOn")]
    expiry: String,
}

struct Cache {
    entries: Vec<Entry>,
    original: Vec<u8>,
    dirty: bool,
}

impl Cache {
    fn load(path: &Path) -> io::Result<Self> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || crate::world::startup::is_reparse_point(&meta) {
            return Err(io::Error::other("ожидался обычный файл usercache.json"));
        }
        if meta.len() > 2 * 1024 * 1024 {
            return Err(io::Error::other("слишком большой список игроков"));
        }
        let original = fs::read(path)?;
        let entries: Vec<Entry> = serde_json::from_slice(&original)?;
        if entries.len() > MAX_ENTRIES {
            return Err(io::Error::other("больше 1000 записей, сохраняю исходный список"));
        }
        Ok(Self { entries, original, dirty: false })
    }

    fn remember(&mut self, name: &str, uuid: String, now: SystemTime) {
        let expiry = utc_stamp(now + Duration::from_secs(30 * 86400));
        let stamp = utc_stamp(now);
        self.entries.retain(|e| e.uuid != uuid && !e.name.eq_ignore_ascii_case(name)
            && (!e.expiry.ends_with(" +0000") || e.expiry >= stamp));
        self.entries.insert(0, Entry { name: name.into(), uuid, expiry });
        self.entries.truncate(MAX_ENTRIES);
        self.dirty = true;
    }

    fn check_original(&self, path: &Path) -> io::Result<()> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || crate::world::startup::is_reparse_point(&meta)
            || meta.len() != self.original.len() as u64 || fs::read(path)? != self.original {
            return Err(io::Error::other("список изменён вручную, сохраняю исходный файл"));
        }
        Ok(())
    }

    fn save(&mut self, path: &Path) -> io::Result<()> {
        self.save_with(path, |file, bytes| file.write_all(bytes))
    }

    fn save_with(&mut self, path: &Path, write: impl FnOnce(&mut fs::File, &[u8]) -> io::Result<()>) -> io::Result<()> {
        if !self.dirty { return Ok(()); }
        self.check_original(path)?;
        let bytes = serde_json::to_vec_pretty(&self.entries)?;
        let tmp = path.with_extension("json.new");
        let mut file = fs::File::create_new(&tmp)?;
        let result = (|| {
            write(&mut file, &bytes)?;
            file.sync_all()?;
            drop(file);
            // За время подготовки и сброса файла панель могла изменить список.
            self.check_original(path)?;
            fs::rename(&tmp, path)
        })();
        if result.is_err() { let _ = fs::remove_file(tmp); }
        result?;
        self.original = bytes;
        self.dirty = false;
        Ok(())
    }
}

pub fn start() {
    match Cache::load(Path::new(FILE)) {
        Ok(cache) => { let _ = CACHE.set(Mutex::new(cache)); }
        Err(e) => crate::log_warn!("Пропускаю {} ({})", FILE, e),
    }
}

pub fn remember(name: &str, uuid: &[u8; 16]) {
    if let Some(cache) = CACHE.get() {
        cache.lock().expect("кэш имён").remember(name, crate::network::login::format_uuid(uuid), SystemTime::now());
    }
}

pub fn save() {
    if let Some(cache) = CACHE.get()
        && let Err(e) = cache.lock().expect("кэш имён").save(Path::new(FILE)) {
        crate::log_warn!("Не записан {} ({})", FILE, e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::Scratch;
    use std::time::UNIX_EPOCH;

    #[test]
    fn recent_names_replace_renames_and_discard_expired_entries() {
        let dir = Scratch::new();
        let file = dir.0.join(FILE);
        fs::write(&file, "[]\n").unwrap();
        let mut cache = Cache::load(&file).unwrap();
        cache.remember("Alice", "a".into(), UNIX_EPOCH);
        cache.remember("Bob", "b".into(), UNIX_EPOCH);
        cache.remember("aLiCe", "b".into(), UNIX_EPOCH);
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(cache.entries[0].expiry, "1970-01-31 00:00:00 +0000");
        cache.remember("Other", "c".into(), UNIX_EPOCH + Duration::from_secs(31 * 86400));
        cache.save(&file).unwrap();
        let copy = Cache::load(&file).unwrap();
        assert_eq!(copy.entries.len(), 1);
        assert_eq!(copy.entries[0].name, "Other");
        assert_eq!(copy.entries[0].uuid, "c");
        assert!(!cache.dirty);
    }

    #[test]
    fn change_during_save_keeps_panel_edit_and_discards_our_temporary_file() {
        let dir = Scratch::new();
        let file = dir.0.join(FILE);
        fs::write(&file, "[]\n").unwrap();
        let mut cache = Cache::load(&file).unwrap();
        cache.remember("Alice", "a".into(), UNIX_EPOCH);
        let result = cache.save_with(&file, |out, bytes| {
            out.write_all(bytes)?;
            fs::write(&file, "[ ]") // Та же длина, другие байты.
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "[ ]");
        assert!(!file.with_extension("json.new").exists());
        assert!(cache.dirty);
        assert_eq!(cache.original, b"[]\n");
    }

    #[test]
    fn broken_or_edited_cache_and_existing_temporary_file_are_preserved() {
        let dir = Scratch::new();
        let file = dir.0.join(FILE);
        let tmp = dir.0.join("usercache.json.new");
        fs::write(&file, "[]").unwrap();
        let mut cache = Cache::load(&file).unwrap();
        cache.remember("Alice", "a".into(), UNIX_EPOCH);
        fs::write(&tmp, "pending").unwrap();
        assert!(cache.save(&file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "[]");
        assert_eq!(fs::read_to_string(&tmp).unwrap(), "pending");
        fs::remove_file(tmp).unwrap();
        fs::write(&file, "??").unwrap();
        assert!(cache.save(&file).is_err());
        assert!(Cache::load(&file).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "??");
    }
}
