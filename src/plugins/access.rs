//! Права хоста привязаны к экземпляру расширения. Системные переменные,
//! стандартные потоки и команды администратора ни одно правило не открывает.
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use cap_primitives::fs::{self, DirOptions, FollowSymlinks, OpenOptions};
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder};

use crate::config::plugin_access::PluginAccess;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Access {
    pub network: bool,
    roots: BTreeMap<String, Root>,
}

struct Root {
    dir: File,
    #[cfg(not(unix))]
    path: PathBuf,
    #[cfg(windows)]
    _guards: Vec<File>,
}

// В Windows WASI принимает путь. До открытия корня и следующих каталогов
// удерживаем родителей без FILE_SHARE_DELETE, включая конечную папку.
// https://doc.rust-lang.org/std/os/windows/fs/trait.OpenOptionsExt.html#tymethod.share_mode
#[cfg(windows)]
fn guard_directory(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let guard = File::options().access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = guard.metadata()?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(guard)
}

impl Root {
    // Не разыменовываем заменённую ссылкой папку из настроек, в том числе
    // при следующей /plugman reload. Далее операции идут от открытого каталога.
    fn open(server: &Path, configured: &str) -> io::Result<Self> {
        let path = Path::new(configured);
        let base = if path.is_absolute() {
            path.ancestors().last().ok_or(ErrorKind::InvalidInput)?
        } else { server };
        #[cfg(not(unix))]
        let mut current = base.canonicalize()?;
        #[cfg(windows)]
        let mut guards = Vec::new();
        let mut dir = fs::open_ambient_dir(base, cap_primitives::ambient_authority())?;
        for component in path.components() {
            if let Component::Normal(name) = component {
                #[cfg(not(unix))]
                current.push(name);
                #[cfg(windows)]
                guards.push(guard_directory(&current)?);
                dir = fs::open_dir_nofollow(&dir, Path::new(name))?;
            }
        }
        Ok(Self {
            dir,
            #[cfg(not(unix))]
            path: current,
            #[cfg(windows)]
            _guards: guards,
        })
    }

    fn wasi_path(&self) -> PathBuf {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // Передаём WASI тот же каталог, даже если на диске его переименовали.
            let prefix = if cfg!(any(target_os = "linux", target_os = "android")) {
                "/proc/self/fd"
            } else { "/dev/fd" };
            Path::new(prefix).join(self.dir.as_raw_fd().to_string())
        }
        #[cfg(not(unix))]
        self.path.clone()
    }
}

fn describe(e: io::Error) -> String {
    format!("не удалось обратиться к файлу ({})", e.kind())
}

fn optional<T>(result: io::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(describe(e)),
    }
}

// cap-primitives проверяет все части пути относительно открытого каталога,
// включая переходы по ссылкам. Простого сравнения строк путей недостаточно.
struct Target<'a> {
    root: &'a File,
    path: &'a Path,
}

impl Target<'_> {
    fn file(&self) -> Result<&Path, String> {
        if self.path.as_os_str().is_empty() { return Err("нельзя менять саму выданную папку".into()); }
        Ok(self.path)
    }

    fn metadata(&self) -> Result<Option<fs::Metadata>, String> {
        let path = if self.path.as_os_str().is_empty() { Path::new(".") } else { self.path };
        optional(fs::stat(self.root, path, FollowSymlinks::Yes))
    }

    fn create_dirs(&self) -> Result<(), String> {
        let mut current = PathBuf::new();
        for part in self.path.iter() {
            current.push(part);
            match fs::create_dir(self.root, &current, &DirOptions::new()) {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    fs::open_dir(self.root, &current).map_err(describe)?;
                }
                Err(e) => return Err(describe(e)),
            }
        }
        Ok(())
    }

    fn read(&self, limit: usize) -> Result<Option<Vec<u8>>, String> {
        let path = self.file()?;
        let Some(info) = self.metadata()? else { return Ok(None) };
        if !info.is_file() { return Err("ожидается обычный файл".into()); }
        if info.len() > limit as u64 { return Err("файл превышает лимит одного чтения".into()); }
        let mut bytes = Vec::new();
        let file = fs::open(self.root, path, OpenOptions::new().read(true)).map_err(describe)?;
        file.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(describe)?;
        if bytes.len() > limit { return Err("файл превышает лимит одного чтения".into()); }
        Ok(Some(bytes))
    }

    fn write(&self, bytes: &[u8], replace: bool, parents: bool) -> Result<(), String> {
        let path = self.file()?;
        if self.metadata()?.is_some_and(|s| !s.is_file()) { return Err("ожидается обычный файл".into()); }
        if parents && let Some(parent) = path.parent() {
            Target { root: self.root, path: parent }.create_dirs()?;
        }
        let mut opts = OpenOptions::new();
        opts.write(true);
        if replace { opts.create(true).truncate(true); } else { opts.create_new(true); }
        let mut file = fs::open(self.root, path, &opts).map_err(describe)?;
        file.write_all(bytes).map_err(describe)
    }

    fn delete(&self, allow_dir: bool) -> Result<bool, String> {
        let path = self.file()?;
        let Some(info) = optional(fs::stat(self.root, path, FollowSymlinks::No))? else { return Ok(false) };
        let removed = if allow_dir && info.is_dir() {
            fs::remove_dir(self.root, path)
        } else { fs::remove_file(self.root, path) };
        Ok(optional(removed)?.is_some())
    }
}

impl Access {
    pub fn open(server: &Path, rules: &PluginAccess, kind: &str, name: &str) -> Result<Self, String> {
        let grants = rules.for_extension(kind, name)?;
        let mut roots = BTreeMap::new();
        for (alias, host) in grants.folders {
            let root = Root::open(server, &host)
                .map_err(|e| format!("plugin-folders-full — не открыть «{alias}» для {kind}/{name} ({})", e.kind()))?;
            roots.insert(alias, root);
        }
        if grants.network || !roots.is_empty() {
            crate::log_warn!("[{kind}/{name}] Расширенные права. Полная сеть — {}, папок с записью — {}",
                if grants.network { "да" } else { "нет" }, roots.len());
        }
        Ok(Self { network: grants.network, roots })
    }

    pub fn wasi(&self) -> Result<WasiCtx, String> {
        let mut builder = WasiCtxBuilder::new();
        if self.network {
            builder.inherit_network().allow_tcp(true).allow_udp(true).allow_ip_name_lookup(true);
        }
        for (guest, root) in &self.roots {
            builder.preopened_dir(root.wasi_path(), guest, FsPerms::ReadWrite)
                .map_err(|_| format!("не удалось выдать WASI доступ к «{guest}»"))?;
        }
        Ok(builder.build())
    }

    pub fn jar(server: &Path, rules: &PluginAccess, kind: mcsa_jar::Kind, name: &str)
        -> Result<Option<Arc<dyn mcsa_jar::GuestIo>>, String> {
        let kind = match kind { mcsa_jar::Kind::Fabric => "fabric", mcsa_jar::Kind::Bukkit => "bukkit" };
        let access = Self::open(server, rules, kind, name)?;
        if !access.network && access.roots.is_empty() { return Ok(None); }
        Ok(Some(Arc::new(access)))
    }

    fn target<'a>(&'a self, name: &'a str) -> Result<Target<'a>, String> {
        let path = Path::new(name);
        if name.is_empty() || name.contains('\0') || (!cfg!(windows) && name.contains('\\'))
            || name.starts_with("//") || name.starts_with("\\\\")
            || path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err("недопустимый путь к файлу".into());
        }
        // При совпадении нескольких правил берём самое точное. Сравнение
        // по частям пути отличает shared/ от shared-old/.
        let (root, path) = self.roots.iter().filter_map(|(alias, root)| {
            let tail = path.strip_prefix(Path::new(alias)).ok()?;
            Some((alias.len(), (root, tail)))
        }).max_by_key(|(length, _)| *length).map(|(_, v)| v)
          .ok_or("папка не разрешена в plugin-folders-full")?;
        if path.components().any(|c| !matches!(c, Component::Normal(_))) || path.as_os_str().to_string_lossy().contains(':') {
            return Err("неверное имя внутри выданной папки".into());
        }
        Ok(Target { root: &root.dir, path })
    }

    // У старых расширений без разрешений имена с @ остаются обычными
    // именами в data/. Выданные каталоги всегда требуют явного префикса.
    pub fn shared<'a>(&self, name: &'a str) -> Option<&'a str> {
        if self.roots.is_empty() { return None; }
        name.strip_prefix('@')
    }

    pub fn storage_read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.target(name)?.read(super::api::MAX_FILE)
    }

    pub fn storage_write(&self, name: &str, bytes: &[u8], replace: bool) -> Result<(), String> {
        if bytes.len() > super::api::MAX_FILE { return Err("файл превышает лимит одной записи".into()); }
        self.target(name)?.write(bytes, replace, true)
    }

    pub fn storage_delete(&self, name: &str) -> Result<bool, String> {
        self.target(name)?.delete(false)
    }

    // Два разных имени могут указывать на один и тот же файл, в том числе
    // при выдаче data/ под псевдонимом. Перенос с заменой всегда делает ОС
    // одной операцией. На разных дисках источник останется целым при отказе.
    pub fn storage_move(&self, from: &str, to: &str, data: &Path) -> Result<(), String> {
        let (source, target) = (self.shared(from), self.shared(to));
        let local;
        let (from, to) = match (source, target) {
            (Some(a), Some(b)) => (self.target(a)?, self.target(b)?),
            (Some(a), None) => {
                let from = self.target(a)?;
                super::api::data_path(data, to)?;
                std::fs::create_dir_all(data).map_err(describe)?;
                local = fs::open_ambient_dir(data, cap_primitives::ambient_authority()).map_err(describe)?;
                (from, Target { root: &local, path: Path::new(to) })
            }
            (None, Some(b)) => {
                super::api::data_path(data, from)?;
                local = fs::open_ambient_dir(data, cap_primitives::ambient_authority()).map_err(describe)?;
                (Target { root: &local, path: Path::new(from) }, self.target(b)?)
            }
            (None, None) => return Err("нужна общая папка".into()),
        };
        let info = fs::stat(from.root, from.file()?, FollowSymlinks::No).map_err(describe)?;
        if !info.is_file() { return Err("переносить можно только обычные файлы".into()); }
        if let Some(parent) = to.file()?.parent() {
            Target { root: to.root, path: parent }.create_dirs()?;
        }
        fs::rename(from.root, from.file()?, to.root, to.file()?).map_err(describe)
    }
}

impl mcsa_jar::GuestIo for Access {
    fn read_text(&self, path: &str) -> Result<String, String> {
        let data = self.target(path)?.read(4096)?.ok_or("файл не найден")?;
        String::from_utf8(data).map_err(|_| "текст файла не в UTF-8".into())
    }

    fn write_text(&self, path: &str, text: &str) -> Result<(), String> {
        self.target(path)?.write(text.as_bytes(), true, false)
    }

    fn exists(&self, path: &str) -> Result<bool, String> {
        Ok(self.target(path)?.metadata()?.is_some())
    }

    fn is_directory(&self, path: &str) -> Result<bool, String> {
        Ok(self.target(path)?.metadata()?.is_some_and(|s| s.is_dir()))
    }

    fn create_dirs(&self, path: &str) -> Result<(), String> {
        self.target(path)?.create_dirs()
    }

    fn delete(&self, path: &str) -> Result<bool, String> {
        self.target(path)?.delete(true)
    }

    fn request(&self, method: &str, url: &str, body: &str) -> Result<(u16, String), String> {
        if !self.network { return Err("сеть не разрешена в plugin-network-full".into()); }
        super::network::jar_request(method, url, body)
    }
}
