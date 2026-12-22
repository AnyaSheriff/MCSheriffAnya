//! Каталоги сервера. Выбор делается до запуска, а раскладку уже созданного
//! мира задаёт его манифест. Старый мир никогда не перемещается при чтении.
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use crate::dimension::Dimension;

#[cfg(test)]
pub(crate) mod tests;

pub const PROPERTIES: &str = "server.properties";
pub const LEGACY_PROPERTIES: &str = "config/server.properties";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Directories {
    #[default]
    Legacy,
    Dimensions,
}

#[derive(Debug)]
pub struct Server {
    pub properties: &'static str,
    pub world: PathBuf,
    pub preferred: Directories,
}

static SERVER: OnceLock<Server> = OnceLock::new();

pub fn world() -> &'static Path {
    SERVER.get().map_or_else(|| Path::new("world"), |s| s.world.as_path())
}

pub fn properties() -> &'static str {
    SERVER.get().map_or(PROPERTIES, |s| s.properties)
}

pub fn install() -> io::Result<&'static Server> {
    let server = Server::detect(Path::new("."))?;
    SERVER.set(server).map_err(|_| io::Error::other("папки сервера уже выбраны"))?;
    Ok(SERVER.get().expect("папки установлены"))
}

fn invalid(s: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.into())
}

// Не принимаем повреждённую ссылку за отсутствие файла. Иначе при
// следующем старте рядом с прежними настройками может появиться второй мир.
fn properties_present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
        Ok(_) if fs::metadata(path)?.is_file() => Ok(true),
        Ok(_) => Err(invalid(format!("ожидался файл настроек {}", path.display()))),
    }
}

fn reserved(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if matches!(lower.as_str(),
        "config" | "logs" | "backups" | "skins" | "mods" | "plugins" | "modules" | "libraries" |
        "versions" | "crash-reports" | "server.properties" | "server.jar" | "eula.txt" | "ops.json" |
        "usercache.json" | "whitelist.json" | "banned-ips.json" | "banned-players.json" | "auth.db" |
        "mcsa-guard" | "viaproxy" | "auth.db.tmp" | "ops.json.tmp" | "ops.json.broken" |
        "usercache.json.new" | "whitelist.json.tmp" | "banned-ips.json.tmp" | "banned-players.json.tmp") {
        return true;
    }
    // Учитываем имена устройств Windows и при переносе мира с другой ОС.
    let base = lower.split('.').next().unwrap_or_default().trim_end();
    matches!(base, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
        || matches!(base.as_bytes(), [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9'])
}

fn world_name(_root: &Path, name: &str) -> io::Result<PathBuf> {
    // Не позволяем принять рабочие каталоги за мир или выйти за корень.
    fn check(name: &str) -> io::Result<()> {
        if !matches!(Path::new(name).components().next(), Some(Component::Normal(_)))
            || name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
            || name.starts_with('.') || name.ends_with('.') || name.chars().any(char::is_control)
            || reserved(name) {
            return Err(invalid("level-name должен быть именем одной папки мира рядом с сервером"));
        }
        Ok(())
    }
    check(name)?;
    // Проверяем и длинное имя папки. Хранилище и внешний замок должны
    // обращаться к одному миру, даже когда в настройках записано имя 8.3.
    #[cfg(windows)]
    let path = crate::world::startup::world_path(&_root.join(name))?;
    #[cfg(windows)]
    let name = {
        let actual = path.file_name().and_then(|s| s.to_str()).ok_or_else(|| invalid("неверное имя папки мира"))?;
        check(actual)?;
        actual
    };
    Ok(name.into())
}

impl Server {
    pub fn detect(root: &Path) -> io::Result<Self> {
        // Прежний путь также используют Android и панели с готовым конфигом.
        let legacy = properties_present(&root.join(LEGACY_PROPERTIES))?;
        // Панель может хранить исходный файл в корне и активный с
        // назначенным портом в config. При обновлении сохраняем её выбор.
        if legacy {
            return Ok(Self { properties: LEGACY_PROPERTIES, world: world_name(root, "world")?, preferred: Directories::Legacy });
        }
        let world = if properties_present(&root.join(PROPERTIES))? {
            let text = fs::read_to_string(root.join(PROPERTIES))?;
            let values = crate::config::server_properties::parse_properties(&text);
            values.get("level-name").filter(|s| !s.is_empty()).map_or("world", String::as_str).to_owned()
        } else { "world".into() };
        Ok(Self { properties: PROPERTIES, world: world_name(root, &world)?, preferred: Directories::Dimensions })
    }
}

/// Каталоги одного измерения. У обычного мира level.dat и session.lock
/// общие с корнем мира. Чанки и отложенные действия принадлежат измерению.
#[derive(Clone, Debug, Default)]
pub struct Storage {
    pub terrain: PathBuf,
    pub level: PathBuf,
    pub data: PathBuf,
    pub entities: PathBuf,
    pub session: PathBuf,
}

impl Storage {
    pub fn legacy(root: &Path) -> Self {
        Self {
            terrain: root.into(), level: root.into(), data: root.into(),
            entities: root.into(), session: root.into(),
        }
    }

    pub fn dimension(root: &Path, dimension: Dimension) -> Self {
        let terrain = root.join("dimensions/minecraft").join(dimension.short());
        let data = terrain.join("data/minecraft");
        let primary = dimension == Dimension::Overworld;
        Self {
            level: if primary { root.into() } else { data.clone() },
            session: if primary { root.into() } else { terrain.clone() },
            entities: terrain.join("entities"), terrain, data,
        }
    }
}

// Для записи на месте одной проверки имени недостаточно. Повторяем её
// по открытому файлу до обнуления, в том числе для session.lock.
pub(crate) fn check_world_file(path: &Path, meta: &fs::Metadata, in_place: bool) -> io::Result<()> {
    if !meta.is_file() || crate::world::startup::is_reparse_point(meta) {
        return Err(invalid(format!("ожидался обычный файл {}", path.display())));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if in_place && meta.nlink() != 1 {
            return Err(invalid(format!("у файла {} несколько жёстких ссылок", path.display())));
        }
    }
    #[cfg(windows)]
    if in_place {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        // Для проверки нужны только метаданные. Не переходим по ссылке,
        // если файл заменили после symlink_metadata.
        let file = fs::File::options().access_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
        check_open_world_file(path, &file)?;
    }
    #[cfg(not(any(unix, windows)))]
    let _ = in_place;
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn check_open_world_file(path: &Path, file: &fs::File) -> io::Result<()> {
    check_world_file(path, &file.metadata()?, true)
}

#[cfg(windows)]
pub(crate) fn check_open_world_file(path: &Path, file: &fs::File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_REPARSE_POINT, GetFileInformationByHandle};

    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: дескриптор принадлежит file до конца вызова. Читаем структуру
    // только после успешного заполнения GetFileInformationByHandle.
    let info = unsafe {
        if GetFileInformationByHandle(file.as_raw_handle() as _, info.as_mut_ptr()) == 0 {
            return Err(io::Error::last_os_error());
        }
        info.assume_init()
    };
    if info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(invalid(format!("ожидался обычный файл {}", path.display())));
    }
    if info.nNumberOfLinks != 1 {
        return Err(invalid(format!("у файла {} несколько жёстких ссылок", path.display())));
    }
    Ok(())
}

// Для каждого суффикса указываем, меняет ли сервер файл на месте.
// Не спускаемся в подкаталоги и не читаем содержимое файлов.
fn check_world_entries(directory: &Path, suffixes: &[(&str, bool)]) -> io::Result<()> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some(&(_, in_place)) = suffixes.iter().find(|(suffix, _)| name.get(name.len().saturating_sub(suffix.len())..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))) {
            check_world_file(&entry.path(), &entry.metadata()?, in_place)?;
        }
    }
    Ok(())
}

impl Directories {
    pub fn is_legacy(&self) -> bool { *self == Self::Legacy }

    pub fn players(self, root: &Path) -> PathBuf {
        root.join(if self.is_legacy() { "playerdata" } else { "players/data" })
    }

    pub fn maps(self, root: &Path) -> PathBuf {
        if self.is_legacy() { root.into() } else { root.join("data/minecraft") }
    }

    pub fn scoreboard(self, root: &Path) -> PathBuf {
        root.join(if self.is_legacy() { "data" } else { "data/minecraft" })
    }

    fn storage(self, root: &Path, dimension: Dimension) -> Storage {
        if self.is_legacy() { Storage::legacy(&dimension.folder(root)) }
        else { Storage::dimension(root, dimension) }
    }

    /// Проверяем все участки пути до первой записи. Ссылка в месте папки
    /// не должна уводить часть мира за пределы защищённого каталога.
    pub fn check(self, root: &Path, dimensions: &[Dimension]) -> io::Result<()> {
        let check = |path: &Path| -> io::Result<()> {
            let mut here = root.to_path_buf();
            for component in path.strip_prefix(root).map_err(|_| invalid("путь вне мира"))? {
                here.push(component);
                match fs::symlink_metadata(&here) {
                    Ok(meta) if meta.is_dir() && !crate::world::startup::is_reparse_point(&meta) => (),
                    Ok(_) => return Err(invalid(format!("ожидалась обычная папка {}", here.display()))),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        };
        let file = |path: &Path, in_place: bool| -> io::Result<bool> {
            check(path.parent().ok_or_else(|| invalid("путь вне мира"))?)?;
            match fs::symlink_metadata(path) {
                Ok(meta) => {
                    check_world_file(path, &meta, in_place)?;
                    Ok(true)
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            }
        };
        let mixed = |path: &Path| invalid(format!(
            "найдены данные другой раскладки в {}. Проверь копию мира и mcsa-world.json", path.display()));
        for sub in ["players/advancements", "players/stats", "players/recipes"] {
            let folder = root.join(sub);
            check(&folder)?;
            check_world_entries(&folder, &[(".json.tmp", true), (".json", false)])?;
        }
        check(&root.join("datapacks"))?;
        check(&root.join("data/minecraft"))?;
        file(&root.join("data/datapacks.json"), true)?;
        let other = if self.is_legacy() { Self::Dimensions } else { Self::Legacy };
        check(&self.players(root))?;
        check_world_entries(&self.players(root), &[(".tmp", true), (".mcrw", false)])?;
        let players = other.players(root);
        check(&players)?;
        if players.try_exists()? && fs::read_dir(&players)?.next().transpose()?.is_some() {
            return Err(mixed(&players));
        }
        for path in [other.maps(root).join("maps.json"), other.scoreboard(root).join("scoreboard.dat")] {
            if file(&path, false)? { return Err(mixed(&path)); }
        }
        file(&self.maps(root).join("maps.json"), false)?;
        file(&self.maps(root).join("maps.json.new"), true)?;
        file(&self.scoreboard(root).join("scoreboard.dat"), false)?;
        file(&self.scoreboard(root).join("scoreboard.dat_new"), true)?;
        for &dimension in dimensions {
            let storage = self.storage(root, dimension);
            let alternate = other.storage(root, dimension);
            let region = storage.terrain.join("region");
            check(&region.join("corrupt"))?;
            check_world_entries(&region, &[(".mcs", true), (".mcs.tmp", true)])?;
            file(&storage.session.join("session.lock"), true)?;
            file(&storage.level.join("level.dat_new"), true)?;
            file(&storage.data.join("ticks.dat_new"), true)?;
            file(&storage.data.join("portals.dat_new"), true)?;
            file(&storage.data.join("terrain-edges.dat_new"), true)?;
            if alternate.terrain != storage.terrain {
                let region = alternate.terrain.join("region");
                check(&region)?;
                if region.try_exists()? && fs::read_dir(&region)?.next().transpose()?.is_some() {
                    return Err(mixed(&region));
                }
            }
            // У Незера и Энда обе раскладки используют один region, но разные
            // файлы метаданных. Одна лишь проверка region не обнаружит подмену.
            for (here, there, name) in [
                (&storage.level, &alternate.level, "level.dat"),
                (&storage.level, &alternate.level, "level.dat_old"),
                (&storage.data, &alternate.data, "ticks.dat"),
                (&storage.data, &alternate.data, "portals.dat"),
                (&storage.data, &alternate.data, "terrain-edges.dat"),
                (&storage.entities, &alternate.entities, "dropped-items.mcri"),
            ] {
                file(&here.join(name), false)?;
                if here != there && file(&there.join(name), false)? {
                    return Err(mixed(&there.join(name)));
                }
            }
        }
        Ok(())
    }

    pub fn create_common(self, root: &Path) -> io::Result<()> {
        fs::create_dir_all(self.players(root))?;
        if !self.is_legacy() {
            for sub in ["players/advancements", "players/stats", "datapacks", "data/minecraft"] {
                fs::create_dir_all(root.join(sub))?;
            }
        }
        Ok(())
    }
}
