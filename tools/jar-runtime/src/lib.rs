//! Перевод поддерживаемых серверных JAR при загрузке, без запуска Java.
#![forbid(unsafe_code)]

mod descriptor;
mod version;
mod loader;
mod bundle;
pub use bundle::fabric_bundle;
mod library;
pub use library::Libraries;
mod permissions;
mod class;
mod arrays;
mod number;
mod translate;
mod runtime;
mod execute;
mod api;
#[cfg(test)]
mod contracts;
pub use runtime::{Actor, ActorKind, Action, Block, Output, Plugin, TickPart, check, valid_completion_parts};
pub use runtime::bukkit::{BukkitEvent, Dispatch};
pub use runtime::startup::{FabricPhase, FabricStartup};
pub use class::Priority;
pub use api::fabric_metadata::FabricMod;
pub use api::io::GuestIo;

use std::io::{Cursor, Read};
use zip::ZipArchive;
pub use descriptor::{Command, Info, Kind};

type Result<T> = std::result::Result<T, String>;
type Text = std::sync::Arc<str>;
type Jar<'a> = ZipArchive<Cursor<&'a [u8]>>;

/// Размер внешнего файла. Записи и классы считаем вместе с библиотеками.
pub const MAX_JAR: usize = 16 * 1024 * 1024;
// В основном архиве Fabric могут лежать крупные ресурсы клиента. Для них
// расширяем только пределы файла и индекса, не объём читаемого кода.
pub fn jar_limit(kind: Kind) -> usize {
    match kind { Kind::Fabric => 32 * 1024 * 1024, Kind::Bukkit => MAX_JAR }
}
const FABRIC_ENTRIES: usize = 16_384;
const MAX_DESCRIPTOR: usize = 32 * 1024;
const MAX_CLASSES: usize = 128;
const MAX_CLASS: usize = 256 * 1024;
const MAX_CODE: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;

// PKWARE APPNOTE §4.3.12 и §4.3.16. Проверяем размер обычного каталога
// ZIP до выделения его индекса. В пределах наших лимитов ZIP64 не нужен.
fn directory_count(bytes: &[u8], limit: usize) -> Result<usize> {
    const BAD: &str = "не читается JAR (ожидается одиночный архив ZIP32)";
    let tail = &bytes[bytes.len().saturating_sub(22 + u16::MAX as usize)..];
    let i = tail.windows(4).rposition(|sig| sig == b"PK\x05\x06").ok_or(BAD)?;
    let end = tail.get(i..i + 22).ok_or(BAD)?;
    let short = |n| u16::from_le_bytes([end[n], end[n+1]]) as usize;
    let word = |n| u32::from_le_bytes([end[n], end[n+1], end[n+2], end[n+3]]) as usize;
    let count = short(10);
    if count > limit { return Err("слишком много записей в JAR вместе с библиотеками".into()); }
    let start = word(16);
    let length = word(12);
    if short(4) != 0 || short(6) != 0 || short(8) != count || i + 22 + short(20) != tail.len()
        || start.checked_add(length) != Some(bytes.len() - tail.len() + i) || length < 46 * count {
        return Err(BAD.into());
    }
    Ok(count)
}

fn archive(bytes: &[u8], entries_left: usize) -> Result<Jar<'_>> {
    bounded_archive(bytes, MAX_JAR, entries_left.min(MAX_ENTRIES))
}

fn root_archive(bytes: &[u8], kind: Kind) -> Result<Jar<'_>> {
    let entries = if kind == Kind::Fabric { FABRIC_ENTRIES } else { MAX_ENTRIES };
    bounded_archive(bytes, jar_limit(kind), entries)
}

fn bounded_archive(bytes: &[u8], limit: usize, entries_left: usize) -> Result<Jar<'_>> {
    if bytes.len() > limit { return Err(format!("JAR больше {} МиБ", limit >> 20)); }
    let count = directory_count(bytes, entries_left)?;
    let jar = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("не читается JAR ({e})"))?;
    // Индекс zip адресует файлы по имени. Если две записи заняли одно
    // имя, разные загрузчики могли бы увидеть разные версии описания.
    if jar.len() != count {
        return Err("повтор имени или неверное число записей в JAR".into());
    }
    Ok(jar)
}

fn resource(jar: &mut Jar<'_>, name: &str, max: usize) -> Result<Vec<u8>> {
    let file = jar.by_name(name).map_err(|e| format!("{name} ({e})"))?;
    let size = file.size();
    if size > max as u64 || !file.is_file() {
        return Err(format!("недопустимый размер или тип {name}"));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(size + 1).read_to_end(&mut bytes).map_err(|e| format!("{name} ({e})"))?;
    if bytes.len() as u64 != size {
        return Err(format!("не совпал размер {name}"));
    }
    Ok(bytes)
}

/// Доверенная JVM загружает классы сама. Разбор plugin.yml и права команд
/// остаются у ядра и одинаковы для двух способов запуска Bukkit.
pub struct BukkitManifest {
    pub info: Info,
    pub display_name: String,
    pub main: String,
    pub description: Option<String>,
    pub commands: Vec<Command>,
    permissions: permissions::Permissions,
}

impl BukkitManifest {
    pub fn has_permission(&self, name: &str, level: u8, assigned: bool) -> bool {
        if assigned { self.permissions.is_set(name, level) } else { self.permissions.has(name, level) }
    }
}

pub fn bukkit_manifest(bytes: &[u8]) -> Result<BukkitManifest> {
    let (descriptor, _) = loader::read(Kind::Bukkit, bytes, loader::Mode::Metadata, &Libraries::default())?;
    let [(entry, descriptor::Init::Plugin)] = descriptor.entries.as_slice() else {
        return Err("нужна одна точка входа Bukkit".into());
    };
    Ok(BukkitManifest {
        info: descriptor.info,
        display_name: descriptor.display_name,
        main: entry.replace('/', "."),
        description: descriptor.description,
        commands: descriptor.commands,
        permissions: descriptor.permissions,
    })
}

/// Для списка на диске проверяем описание и объявленные библиотеки без перевода кода.
pub fn inspect(kind: Kind, bytes: &[u8]) -> Result<Info> {
    inspect_with_libraries(kind, bytes, &Libraries::default())
}

pub fn inspect_with_libraries(kind: Kind, bytes: &[u8], libraries: &Libraries) -> Result<Info> {
    let (descriptor, _) = loader::read(kind, bytes, loader::Mode::Metadata, libraries)?;
    Ok(descriptor.info)
}
