// Файлы игроков: где кто стоял и куда смотрел.
//
// Положение игрока — такая же часть мира, как блоки. Если сервер упадёт или
// его выключат, игрок должен вернуться туда, где стоял, а не в точку
// появления. Поэтому файл игрока пишется на диск сразу, как только игрок
// заметно сдвинулся, — тем же способом, каким сохраняется каждый
// поставленный блок.
//
// Файлов столько, сколько игроков заходило на сервер: у каждого своё имя —
// опознаватель игрока. Имя для этого не годится (его можно сменить), а
// опознаватель остаётся тем же. Так же устроено и в оригинале, где данные
// игроков лежат в директории мира, в поддиректории playerdata.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::inventory::Inventory;
use crate::gameplay_catalog::{Catalog, Profile, StackError, StackLocation, StackProblem};
use crate::log_warn;

#[cfg(test)]
mod effects_tests;
mod cursor;
mod effects;
pub use effects::SavedEffects;

/// Подпись файла игрока: по ней сервер понимает, что файл его.
const MAGIC: &[u8; 4] = b"MCPD";

/// Версия формата файла. Меняется, если меняется раскладка записи, чтобы
/// старый файл не был прочитан неправильно.
///
/// Версия 1 — только место, поворот и режим игры. Версия 2 — то же самое
/// и инвентарь следом. Файлы первой версии читаются по-прежнему: игрок
/// встанет там, где вышел, просто с пустым инвентарём.
///
/// Версия 3 — плюс измерение последним байтом. Версия 4 — плюс здоровье,
/// еда, насыщение, изнурение, воздух, огонь и высота падения: постоянный
/// хвост из `VITALS_SIZE` байт после измерения. Файлы версий 1–3 читаются:
/// игрок зайдёт сытым и здоровым.
///
/// Версия 6 — плюс семя зачарования перед точкой возрождения
/// (`XP_SEED_SIZE`). Файлы ранних версий читаются с семенем 0: оно
/// заведётся заново, как у оригинала («when joining a world with … seed of
/// 0, it will be regenerated», вики, Enchanting mechanics).
///
/// Версия 7 — плюс эндер-сундук игрока в самом конце: записи ячеек и после
/// них четыре байта длины записи (`write_ender`). Файлы версий 1–6 читаются
/// с пустым эндер-сундуком.
/// Версия 8 — после эндер-сундука сущности попугаев на плечах.
// Версия 9 — общий полученный опыт отдельно от очков шкалы (anvil-rename-repair).
/// Версия 10 — отдельный ограниченный хвост курсора после общего опыта.
/// Старое ядро v9 не читает v10: обратный переход требует резервной копии.
/// Версия 11 — новые полные записи мобов внутри переносимых ульев;
/// старые читатели должны отвергнуть файл до изменения инвентаря.
/// Версия 12 — сохранённые способности после хвоста курсора.
/// Версия 13 — ограниченный хвост эффектов, скрытых слоёв и поглощения.
/// Версия 14 — наклон личной точки возрождения после эффектов (f32).
pub(crate) const FORMAT_VERSION: u32 = 14;
const RESPAWN_PITCH_VERSION: u32 = 14;
const EFFECTS_VERSION: u32 = 13;
const ABILITIES_VERSION: u32 = 12;
const MOB_STORAGE_VERSION: u32 = 11;
const ABILITIES_SIZE: usize = 13;
const CURSOR_VERSION: u32 = 10;
const TOTAL_EXPERIENCE_VERSION: u32 = 9;
const SHOULDERS_VERSION: u32 = 8;
const ENDER_VERSION: u32 = 7;

/// Версия с семенем зачарования, но без эндер-сундука.
const XP_SEED_VERSION: u32 = 6;

/// Версия 5 — плюс личная точка возрождения (кровать, якорь, `spawnpoint`):
/// постоянный хвост `bed::RespawnPoint::SIZE` после здоровья.
const RESPAWN_VERSION: u32 = 5;

/// Версия со здоровьем, но без точки возрождения.
const VITALS_VERSION: u32 = 4;

/// Семя зачарования: четыре байта после здоровья.
const XP_SEED_SIZE: usize = 4;

/// Версия с измерением, но без здоровья.
const DIMENSION_VERSION: u32 = 3;

/// Длина записи о здоровье: здоровье, еда, насыщение, изнурение, воздух,
/// огонь, высота падения, очки опыта — по четыре байта.
const VITALS_SIZE: usize = 8 * 4;

/// Версия с инвентарём, но без измерения: такой игрок — в обычном мире.
const INVENTORY_VERSION: u32 = 2;

/// Прежняя версия формата, которую сервер ещё умеет читать.
const OLD_FORMAT_VERSION: u32 = 1;

/// Длина постоянной части файла: подпись, версия, три координаты, два угла
/// и режим игры. Дальше идёт инвентарь, а он разной длины.
const SIZE: usize = 4 + 4 + 8 * 3 + 4 * 2 + 4;

/// Здоровье игрока, каким оно ложится в файл.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SavedVitals {
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub air: i32,
    /// Сколько тактов ещё горит.
    pub fire: i32,
    pub fall: f32,
    /// Всего очков опыта.
    pub experience: i32,
    pub experience_total: i32,
    /// Семя зачарования (`XpSeed`).
    pub xp_seed: i32,
}

impl Default for SavedVitals {
    /// Новорождённый: полное здоровье и еда, насыщение 5, воздуха 300.
    fn default() -> Self {
        Self { health: 20.0, food: 20, saturation: 5.0, exhaustion: 0.0, air: 300, fire: 0, fall: 0.0, experience: 0, experience_total: 0, xp_seed: 0 }
    }
}

impl SavedVitals {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.health.to_be_bytes());
        out.extend_from_slice(&self.food.to_be_bytes());
        out.extend_from_slice(&self.saturation.to_be_bytes());
        out.extend_from_slice(&self.exhaustion.to_be_bytes());
        out.extend_from_slice(&self.air.to_be_bytes());
        out.extend_from_slice(&self.fire.to_be_bytes());
        out.extend_from_slice(&self.fall.to_be_bytes());
        out.extend_from_slice(&self.experience.to_be_bytes());
    }

    /// None — запись не той длины или числа не годятся (не число, здоровье
    /// вне 0…1024, еда вне 0…20): такому файлу не верим.
    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != VITALS_SIZE {
            return None;
        }

        let vitals = Self {
            health: f32::from_be_bytes(take(bytes, 0)?),
            food: i32::from_be_bytes(take(bytes, 4)?),
            saturation: f32::from_be_bytes(take(bytes, 8)?),
            exhaustion: f32::from_be_bytes(take(bytes, 12)?),
            air: i32::from_be_bytes(take(bytes, 16)?),
            fire: i32::from_be_bytes(take(bytes, 20)?),
            fall: f32::from_be_bytes(take(bytes, 24)?),
            experience: i32::from_be_bytes(take(bytes, 28)?),
            experience_total: i32::from_be_bytes(take(bytes, 28)?),
            xp_seed: 0,
        };

        let sane = vitals.health.is_finite()
            && (0.0..=1024.0).contains(&vitals.health)
            && (0..=20).contains(&vitals.food)
            && vitals.saturation.is_finite()
            && vitals.saturation >= 0.0
            && vitals.exhaustion.is_finite()
            && vitals.exhaustion >= 0.0
            && vitals.fall.is_finite()
            && vitals.fall >= 0.0
            && (-20..=300).contains(&vitals.air)
            && (0..=100_000).contains(&vitals.fire)
            && vitals.experience >= 0;

        sane.then_some(vitals)
    }
}

/// Способности из minecraft.wiki/w/Player.dat_format: «abilities», «flying»,
/// «mayfly», «instabuild», «invulnerable», «mayBuild», «flySpeed», «walkSpeed».
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Abilities {
    pub flying: bool,
    pub mayfly: bool,
    pub instabuild: bool,
    pub invulnerable: bool,
    pub may_build: bool,
    pub fly_speed: f32,
    pub walk_speed: f32,
}

impl Default for Abilities {
    fn default() -> Self {
        Self { flying: false, mayfly: false, instabuild: false, invulnerable: false,
            may_build: true, fly_speed: 0.05, walk_speed: 0.1 }
    }
}

impl Abilities {
    pub fn for_mode(mode: i32) -> Self {
        let mut abilities = Self::default();
        abilities.apply_mode(mode);
        abilities
    }

    /// Вики, Creative: «flight»; Spectator: «always flying».
    pub fn apply_mode(&mut self, mode: i32) {
        self.mayfly = matches!(mode, 1 | 3);
        self.instabuild = mode == 1;
        self.invulnerable = matches!(mode, 1 | 3);
        self.may_build = matches!(mode, 0 | 1);
        self.flying = self.mayfly && (self.flying || mode == 3);
    }

    pub fn client_flying(&mut self, flags: u8) {
        if self.mayfly { self.flying = flags & 2 != 0; }
    }

    pub fn flags(self) -> u8 {
        u8::from(self.invulnerable) | (u8::from(self.flying) << 1)
            | (u8::from(self.mayfly) << 2) | (u8::from(self.instabuild) << 3)
    }

    fn write(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[u8::from(self.flying), u8::from(self.mayfly),
            u8::from(self.instabuild), u8::from(self.invulnerable), u8::from(self.may_build)]);
        out.extend_from_slice(&self.fly_speed.to_be_bytes());
        out.extend_from_slice(&self.walk_speed.to_be_bytes());
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != ABILITIES_SIZE || bytes[..5].iter().any(|b| *b > 1) { return None; }
        let value = Self { flying: bytes[0] != 0, mayfly: bytes[1] != 0,
            instabuild: bytes[2] != 0, invulnerable: bytes[3] != 0, may_build: bytes[4] != 0,
            fly_speed: f32::from_be_bytes(take(bytes, 5)?), walk_speed: f32::from_be_bytes(take(bytes, 9)?) };
        (value.fly_speed.is_finite() && value.walk_speed.is_finite()).then_some(value)
    }
}

/// Что сервер помнит об игроке между заходами.
#[derive(Clone, PartialEq, Debug)]
pub struct PlayerData {
    pub effects: SavedEffects,
    pub abilities: Abilities,
    /// Сущности попугаев на плечах: независимые записи Mob.
    pub shoulders: [Option<Vec<u8>>; 2],
    pub x: f64,
    pub y: f64,
    pub z: f64,

    /// Поворот вокруг вертикали: куда игрок смотрит.
    pub yaw: f32,

    /// Наклон: вверх или вниз.
    pub pitch: f32,

    /// Режим игры — каким он был при выходе, таким и останется при заходе.
    pub game_mode: i32,

    /// Инвентарь — с чем игрок вышел, с тем и зайдёт.
    pub inventory: Inventory,

    /// В каком измерении игрок вышел. Записан последним байтом файла.
    pub dimension: crate::dimension::Dimension,

    /// Здоровье, еда, воздух, огонь: хвост файла версии 4.
    pub vitals: SavedVitals,

    /// Личная точка возрождения: хвост файла версии 5.
    pub respawn: Option<crate::bed::RespawnPoint>,

    /// Эндер-сундук игрока, 27 ячеек: хвост файла версии 7.
    pub ender: Vec<Option<crate::inventory::Stack>>,
}

/// Ячеек в эндер-сундуке.
pub const ENDER_SLOTS: usize = 27;

/// Пустой эндер-сундук.
pub fn empty_ender() -> Vec<Option<crate::inventory::Stack>> {
    vec![None; ENDER_SLOTS]
}

/// Записывает эндер-сундук: число занятых ячеек, у каждой номер, предмет,
/// число и довески; в конце — длина записи, чтобы читать файл с хвоста.
fn write_ender(slots: &[Option<crate::inventory::Stack>], out: &mut Vec<u8>) {
    write_ender_with_legacy_metadata(slots, out, false);
}

fn write_ender_with_legacy_metadata(slots: &[Option<crate::inventory::Stack>], out: &mut Vec<u8>, legacy: bool) {
    let start = out.len();
    let filled: Vec<_> = slots.iter().enumerate().filter_map(|(slot, stack)| stack.map(|stack| (slot, stack))).collect();

    out.push(filled.len() as u8);

    for (slot, stack) in filled {
        out.push(slot as u8);
        out.extend_from_slice(&stack.stored_item().to_be_bytes());
        out.extend_from_slice(&stack.count.to_be_bytes());
        stack.write_extras_with_legacy_metadata(out, legacy);
    }

    let length = (out.len() - start) as u32;

    out.extend_from_slice(&length.to_be_bytes());
}

/// Читает эндер-сундук из записи без хвоста длины. None — запись испорчена.
fn read_ender(bytes: &[u8], legacy: bool) -> Option<Vec<Option<crate::inventory::Stack>>> {
    use crate::inventory::Stack;

    let mut slots = empty_ender();
    let mut at = 1;

    for _ in 0..*bytes.first()? {
        let mut take = |count: usize| -> Option<&[u8]> {
            let part = bytes.get(at..at + count)?;

            at += count;

            Some(part)
        };
        let slot = usize::from(take(1)?[0]);
        let item = i32::from_be_bytes(take(4)?.try_into().ok()?);
        let count = i32::from_be_bytes(take(4)?.try_into().ok()?);
        let extras = Stack::read_extras_with_legacy_metadata(item, &mut take, legacy)?;
        let mut stack = Stack::from_stored(item, count);

        if let Some(extras) = extras {
            stack = stack.with_extras(extras);
        }

        if count > 0 && crate::blocks::stack_size(stack.item) > 0 {
            *slots.get_mut(slot)? = Some(stack.with_count(count.min(crate::blocks::stack_size(stack.item))));
        }
    }

    Some(slots)
}

/// Путь к файлу игрока внутри директории.
///
/// Имя — опознаватель игрока, записанный шестнадцатеричными парами. Годится
/// любое имя файла, но такое удобно: его видно в директории и по нему сразу
/// понятно, чей это файл.
pub fn path_for(directory: &Path, uuid: &[u8; 16]) -> PathBuf {
    let mut name = String::with_capacity(32);

    for byte in uuid {
        name.push_str(&format!("{:02x}", byte));
    }

    directory.join(format!("{}.mcrw", name))
}

// Файл мог появиться уже после запуска. Оборванная ссылка не означает,
// что у игрока нет данных, и не разрешает создание файла за пределами мира.
fn ordinary_file(path: &Path, in_place: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            crate::layout::check_world_file(path, &meta, in_place)?;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Копия старого профиля при смене UUID. Существующий профиль важнее
/// копии, включая появившийся между проверкой и созданием.
pub fn adopt_file(old: &Path, new: &Path) -> io::Result<bool> {
    if ordinary_file(new, false)? || !ordinary_file(old, false)? { return Ok(false); }
    let mut previous = fs::File::open(old)?;
    publish_profile(new, |fresh| io::copy(&mut previous, fresh).map(|_| ()))
}

// Прерванная запись не должна выглядеть как готовый профиль при следующем входе.
// Обычный rename мог бы заменить файл, созданный параллельным входом.
fn publish_profile(new: &Path, write: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<bool> {
    let (temp, mut fresh) = create_pending(new)?;
    let written = write(&mut fresh).and_then(|()| fresh.sync_all());
    drop(fresh);
    if let Err(error) = written {
        discard_pending(&temp);
        return Err(error);
    }
    let published = publish_without_replacing(&temp, new);
    if !matches!(published, Ok(true)) { discard_pending(&temp); }
    match published {
        Ok(_) => {
            if let Some(parent) = new.parent() { crate::world::region::sync_directory(parent); }
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && ordinary_file(new, false)? => Ok(false),
        Err(e) => Err(e),
    }
}

// Одновременные сохранения не должны писать в один файл даже после rename.
fn create_pending(path: &Path) -> io::Result<(PathBuf, fs::File)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..16 {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_extension(format!("{}-{id}.tmp", std::process::id()));
        match fs::File::create_new(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "заняты временные имена профиля"))
}

fn discard_pending(temp: &Path) {
    if let Err(error) = fs::remove_file(temp) {
        log_warn!("Не удалось удалить временный файл игрока {}: {}", temp.display(), error);
    }
}

/// true — временное имя уже исчезло при переименовании.
fn publish_without_replacing(temp: &Path, new: &Path) -> io::Result<bool> {
    // На Android жёсткие ссылки могут быть запрещены даже внутри каталога приложения.
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let from = CString::new(temp.as_os_str().as_bytes())?;
        let to = CString::new(new.as_os_str().as_bytes())?;
        // SAFETY: обе строки живы до возврата; флаг RENAME_NOREPLACE = 1.
        let rc = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(),
            libc::AT_FDCWD, to.as_ptr(), 1u32) };
        if rc == 0 { return Ok(true); }
        let error = io::Error::last_os_error();
        if !matches!(error.raw_os_error(), Some(libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP)) {
            return Err(error);
        }
    }
    fs::hard_link(temp, new).map(|()| false)
}

/// Причина отказа, которую нельзя заменить входом с пустыми данными.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError { UnsupportedLayout(u32), InvalidData, ReadFailure(io::ErrorKind), IncompatibleInventory(StackError) }
impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::UnsupportedLayout(version) => write!(f,
            "раскладка файла игрока {version} не поддержана; вход остановлен без изменения сохранения"),
            Self::InvalidData => write!(f, "файл игрока повреждён или не может быть прочитан без потери данных"),
            Self::ReadFailure(kind) => write!(f, "ошибка чтения файла игрока: {kind:?}"),
            Self::IncompatibleInventory(error) => write!(f, "несовместимые предметы игрока: {error}"),
        }
    }
}
impl std::error::Error for LoadError {}

/// Только отсутствие файла допускает создание нового игрока.
#[cfg(test)]
pub fn load_checked(directory: &Path, uuid: &[u8; 16]) -> Result<Option<PlayerData>, LoadError> {
    load_checked_for_catalog(directory, uuid, Catalog::new(Profile::Java26_1_2))
}

/// Только отсутствующий файл означает нового игрока. Любая другая ошибка
/// останавливает вход и не даёт заменить сохранение пустыми данными.
pub fn load_checked_for_catalog(directory: &Path, uuid: &[u8; 16], catalog: Catalog) -> Result<Option<PlayerData>, LoadError> {
    let path = path_for(directory, uuid);
    let result = (|| {
        if !ordinary_file(&path, false).map_err(|e| LoadError::ReadFailure(e.kind()))? { return Ok(None); }
        let bytes = fs::read(&path).map_err(|e| LoadError::ReadFailure(e.kind()))?;
        check_layout(&bytes)?;
        let data = parse_with_catalog(&bytes, Some(Catalog::new(Profile::Preview26_3))).ok_or(LoadError::InvalidData)?;
        validate_player(&data, catalog).map_err(LoadError::IncompatibleInventory)?;
        Ok(Some(data))
    })();
    if let Err(error) = &result {
        log_warn!("Вход запрещён: файл игрока {}: {}; сохранение не изменено", path.display(), error);
    }
    result
}

fn validate_player(data: &PlayerData, catalog: Catalog) -> Result<(), StackError> {
    catalog.validate_inventory(&data.inventory)?;
    if data.ender.len() != ENDER_SLOTS {
        return Err(StackError { path: Vec::new(), problem: StackProblem::MalformedEncoding });
    }
    for (slot, stack) in data.ender.iter().enumerate() {
        if let Some(stack) = stack {
            catalog.validate_stack(stack).map_err(|mut error| { error.path.insert(0, StackLocation::Ender(slot)); error })?;
        }
    }
    // Плечи содержат собственные записи Mob, а не доверенные произвольные bytes.
    // Старые Parrot записи читаются прежним декодером без обратной перезаписи.
    for (slot, stored) in data.shoulders.iter().enumerate() {
        let Some(stored) = stored else { continue; };
        let location = StackLocation::Shoulder(slot);
        let malformed = || StackError { path: vec![location.clone()], problem: StackProblem::MalformedEncoding };
        let mut rest = stored.as_slice();
        let mob = crate::mob::Mob::read(&mut rest).ok_or_else(malformed)?;
        if !rest.is_empty() || mob.kind != crate::mob::Kind::Parrot { return Err(malformed()); }
        mob.validate_item_storage().map_err(|_| malformed())?;
        catalog.validate_mob(&mob).map_err(|mut error| { error.path.insert(0, location); error })?;
    }
    Ok(())
}

fn check_layout(bytes: &[u8]) -> Result<(), LoadError> {
    // Полного известного заголовка достаточно для несовместимости даже
    // при обрезанном теле. Чужая подпись/обрезанный заголовок пока damaged.
    if bytes.get(..4) == Some(MAGIC.as_slice())
        && let Some(version) = take::<4>(bytes, 4).map(u32::from_be_bytes)
        && !(OLD_FORMAT_VERSION..=FORMAT_VERSION).contains(&version) {
        return Err(LoadError::UnsupportedLayout(version));
    }
    Ok(())
}

// Прежний Option helper сохранён только для unit fixtures. Runtime callers
// обязаны обрабатывать LoadError через load_checked.
#[cfg(test)]
pub fn load(directory: &Path, uuid: &[u8; 16]) -> Option<PlayerData> {
    load_checked(directory, uuid).ok().flatten()
}

/// Разбирает содержимое файла. None — файл не наш, другой версии или обрезан.
#[cfg(test)]
fn parse(bytes: &[u8]) -> Option<PlayerData> {
    parse_with_catalog(bytes, None)
}

fn parse_with_catalog(bytes: &[u8], catalog: Option<Catalog>) -> Option<PlayerData> {
    parse_with_catalog_and_legacy_metadata(bytes, catalog, false)
}

fn parse_with_catalog_and_legacy_metadata(bytes: &[u8], catalog: Option<Catalog>, legacy: bool) -> Option<PlayerData> {
    let read_inventory = |bytes: &[u8]| {
        let catalog = catalog.unwrap_or(Catalog::new(Profile::Java26_1_2));
        if legacy { Inventory::from_bytes_for_catalog_with_legacy_metadata(bytes, catalog, true) }
        else { Inventory::from_bytes_for_catalog(bytes, catalog) }.ok()
    };
    if bytes.len() < SIZE || &bytes[..4] != MAGIC {
        return None;
    }

    let version = u32::from_be_bytes(take(bytes, 4)?);

    // Файл первой версии — без инвентаря, и длина у него постоянная;
    // второй — без измерения; в третьей измерение — последний байт.
    let mut ender = empty_ender();
    let mut shoulders = [None,None];
    let mut saved_cursor = None;
    let mut effects = SavedEffects::default();
    let mut abilities = Abilities::for_mode(i32::from_be_bytes(take(bytes, 40)?));
    let (mut inventory, dimension, vitals, respawn) = match version {
        OLD_FORMAT_VERSION if bytes.len() == SIZE => (Inventory::new(), Default::default(), Default::default(), None),
        INVENTORY_VERSION => (read_inventory(bytes.get(SIZE..)?)?, Default::default(), Default::default(), None),
        DIMENSION_VERSION => {
            let (last, inventory) = bytes.get(SIZE..)?.split_last()?;
            let dimension = *crate::dimension::Dimension::ALL.get(*last as usize)?;

            (read_inventory(inventory)?, dimension, Default::default(), None)
        }
        VITALS_VERSION | RESPAWN_VERSION | XP_SEED_VERSION | ENDER_VERSION | SHOULDERS_VERSION | TOTAL_EXPERIENCE_VERSION | CURSOR_VERSION | MOB_STORAGE_VERSION | ABILITIES_VERSION | EFFECTS_VERSION | RESPAWN_PITCH_VERSION => {
            let mut tail = bytes.get(SIZE..)?;
            let respawn_pitch = if version >= RESPAWN_PITCH_VERSION {
                let (rest, stored) = tail.split_at(tail.len().checked_sub(4)?);
                let pitch = f32::from_be_bytes(stored.try_into().ok()?);
                if !pitch.is_finite() { return None; }
                tail = rest;
                pitch
            } else { 0.0 };
            if version >= EFFECTS_VERSION { effects = effects::take(&mut tail)?; }
            if version >= ABILITIES_VERSION {
                let (rest, stored) = tail.split_at(tail.len().checked_sub(ABILITIES_SIZE)?);
                abilities = Abilities::read(stored)?;
                tail = rest;
            }
            if version >= CURSOR_VERSION { saved_cursor = match catalog { Some(catalog) => cursor::take_for_catalog(catalog, &mut tail)?, None => cursor::take(&mut tail)? }; }
            let mut respawn = None;
            let mut seed = 0;

            let total = if version >= TOTAL_EXPERIENCE_VERSION {
                let (rest, bytes) = tail.split_at(tail.len().checked_sub(4)?);
                let total = i32::from_be_bytes(bytes.try_into().ok()?);
                if total < 0 { return None; }
                tail = rest;
                Some(total)
            } else { None };
            if version >= SHOULDERS_VERSION {
                let (rest,length) = tail.split_at(tail.len().checked_sub(4)?);
                let length = u32::from_be_bytes(length.try_into().ok()?) as usize;
                let (rest,stored) = rest.split_at(rest.len().checked_sub(length)?);
                shoulders = serde_json::from_slice(stored).ok()?;
                tail = rest;
            }
            // Эндер-сундук — самый конец файла: длина записи и сама запись.
            if version >= ENDER_VERSION {
                let (rest, length) = tail.split_at(tail.len().checked_sub(4)?);
                let length = u32::from_be_bytes(length.try_into().ok()?) as usize;
                let (rest, stored) = rest.split_at(rest.len().checked_sub(length)?);

                ender = read_ender(stored, legacy)?;
                if let Some(catalog) = catalog {
                    // Старый read_ender ограничивает число; сверяем исходные bytes.
                    let mut roundtrip = Vec::new();
                    write_ender_with_legacy_metadata(&ender, &mut roundtrip, legacy);
                    if roundtrip.get(..roundtrip.len().checked_sub(4)?)? != stored { return None; }
                    for stack in ender.iter_mut().flatten() {
                        if legacy { crate::stackdata::main_import::stack(stack)?; }
                        catalog.validate_stack(stack).ok()?;
                    }
                }
                tail = rest;
            }

            if version >= RESPAWN_VERSION {
                let (rest, point) = tail.split_at(tail.len().checked_sub(crate::bed::RespawnPoint::SIZE)?);

                respawn = crate::bed::RespawnPoint::read(point)?;
                if let Some(point) = &mut respawn {
                    point.pitch = respawn_pitch;
                } else if respawn_pitch != 0.0 {
                    return None;
                }
                tail = rest;
            }

            if version >= XP_SEED_VERSION {
                let (rest, bytes) = tail.split_at(tail.len().checked_sub(XP_SEED_SIZE)?);

                seed = i32::from_be_bytes(bytes.try_into().ok()?);
                tail = rest;
            }

            let (rest, vitals) = tail.split_at(tail.len().checked_sub(VITALS_SIZE)?);
            let (last, inventory) = rest.split_last()?;
            let dimension = *crate::dimension::Dimension::ALL.get(*last as usize)?;
            let mut vitals = SavedVitals { xp_seed: seed, ..SavedVitals::read(vitals)? };
            if let Some(total) = total { vitals.experience_total = total; }

            (read_inventory(inventory)?, dimension, vitals, respawn)
        }
        _ => return None,
    };

    inventory.set_cursor(saved_cursor);
    let (x, y, z) = (f64::from_be_bytes(take(bytes, 8)?), f64::from_be_bytes(take(bytes, 16)?), f64::from_be_bytes(take(bytes, 24)?));
    let (yaw, pitch) = (f32::from_be_bytes(take(bytes, 32)?), f32::from_be_bytes(take(bytes, 36)?));
    let game_mode = i32::from_be_bytes(take(bytes, 40)?);
    if ![x, y, z].into_iter().all(f64::is_finite) || ![yaw, pitch].into_iter().all(f32::is_finite) || !(0..=3).contains(&game_mode) { return None; }
    Some(PlayerData {
        effects,
        abilities,
        shoulders,
        x, y, z, yaw, pitch, game_mode,
        inventory,
        dimension,
        vitals,
        respawn,
        ender,
    })
}

/// Только для явно выбранного импорта main26.1.2 после проверенного снимка.
/// Обычный reader10 остаётся reader курсора; эта функция ничего не пишет.
pub(crate) fn convert_main_playerdata(bytes: &[u8], catalog: Catalog) -> Result<Vec<u8>, LoadError> {
    if catalog.profile() != Profile::Java26_1_2 || bytes.get(..4) != Some(MAGIC.as_slice()) {
        return Err(LoadError::InvalidData);
    }
    let version = take::<4>(bytes, 4).map(u32::from_be_bytes).ok_or(LoadError::InvalidData)?;
    if !(1..=10).contains(&version) { return Err(LoadError::UnsupportedLayout(version)); }
    let mut source = bytes.to_vec();
    let abilities = if version == 10 {
        let start = source.len().checked_sub(ABILITIES_SIZE).filter(|start| *start >= SIZE).ok_or(LoadError::InvalidData)?;
        let abilities = Abilities::read(&source[start..]).ok_or(LoadError::InvalidData)?;
        source.truncate(start);
        source[4..8].copy_from_slice(&TOTAL_EXPERIENCE_VERSION.to_be_bytes());
        Some(abilities)
    } else { None };
    let mut data = parse_with_catalog_and_legacy_metadata(&source, Some(catalog), true).ok_or(LoadError::InvalidData)?;
    if let Some(abilities) = abilities { data.abilities = abilities; }
    for stored in data.shoulders.iter_mut().flatten() {
        let mut rest = stored.as_slice();
        let mut mob = crate::mob::Mob::read_with_legacy_plugin_tail(&mut rest, true).ok_or(LoadError::InvalidData)?;
        if !rest.is_empty() || mob.kind != crate::mob::Kind::Parrot { return Err(LoadError::InvalidData); }
        crate::stackdata::main_import::mob(&mut mob).ok_or(LoadError::InvalidData)?;
        mob.validate_item_storage().map_err(|_| LoadError::InvalidData)?;
        catalog.validate_mob(&mob).map_err(LoadError::IncompatibleInventory)?;
        let mut normalized = Vec::new();
        mob.write(&mut normalized);
        *stored = normalized;
    }
    validate_player(&data, catalog).map_err(LoadError::IncompatibleInventory)?;
    encode_inner(&data, catalog).map_err(|_| LoadError::InvalidData)
}

/// Забирает следующие N байт, начиная со смещения.
fn take<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    bytes.get(offset..offset + N)?.try_into().ok()
}

/// Записывает данные игрока.
///
/// Пишем во временный файл и переименовываем — так же, как сохраняется мир:
/// если сервер упадёт посреди записи, на диске останется прежний целый файл,
/// а не половина нового.
#[cfg(test)]
pub fn save(directory: &Path, uuid: &[u8; 16], data: &PlayerData) -> io::Result<()> {
    let path = path_for(directory, uuid);
    let out = encode(data)?;
    replace_profile(&path, &out)
}

/// Проверяет всё дерево до открытия временного файла.
pub fn save_for_catalog(directory: &Path, uuid: &[u8; 16], data: &PlayerData, catalog: Catalog) -> io::Result<()> {
    let out = encode_for_catalog(data, catalog)?;
    let path = path_for(directory, uuid);
    replace_profile(&path, &out)
}

fn replace_profile(path: &Path, out: &[u8]) -> io::Result<()> {
    use std::io::Write;
    ordinary_file(path, false)?;
    // Сохраняем проверку старого имени из предыдущих версий сервера.
    ordinary_file(&path.with_extension("tmp"), true)?;
    let (temp, mut fresh) = create_pending(path)?;
    let written = fresh.write_all(out);
    drop(fresh);
    let result = written.and_then(|()| fs::rename(&temp, path));
    if result.is_err() { discard_pending(&temp); }
    result
}

fn encode_for_catalog(data: &PlayerData, catalog: Catalog) -> io::Result<Vec<u8>> {
    validate_player(data, catalog).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    encode_inner(data, catalog)
}

#[cfg(test)]
fn encode(data: &PlayerData) -> io::Result<Vec<u8>> {
    encode_inner(data, Catalog::new(Profile::Java26_1_2))
}

fn encode_inner(data: &PlayerData, catalog: Catalog) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(SIZE);

    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_be_bytes());
    out.extend_from_slice(&data.x.to_be_bytes());
    out.extend_from_slice(&data.y.to_be_bytes());
    out.extend_from_slice(&data.z.to_be_bytes());
    out.extend_from_slice(&data.yaw.to_be_bytes());
    out.extend_from_slice(&data.pitch.to_be_bytes());
    out.extend_from_slice(&data.game_mode.to_be_bytes());
    out.extend_from_slice(&data.inventory.to_bytes());
    out.push(data.dimension.index() as u8);
    data.vitals.write(&mut out);
    out.extend_from_slice(&data.vitals.xp_seed.to_be_bytes());
    crate::bed::RespawnPoint::write(data.respawn.as_ref(), &mut out);
    write_ender(&data.ender, &mut out);
    let shoulders = serde_json::to_vec(&data.shoulders)?;
    out.extend_from_slice(&shoulders);
    out.extend_from_slice(&(shoulders.len() as u32).to_be_bytes());
    out.extend_from_slice(&data.vitals.experience_total.to_be_bytes());
    if catalog.profile() == Profile::Java26_1_2 {
        cursor::append(data.inventory.cursor(), &mut out)?;
    } else {
        cursor::append_for_catalog(catalog, data.inventory.cursor(), &mut out)?;
    }

    data.abilities.write(&mut out);
    effects::append(&data.effects, &mut out)?;
    let pitch = data.respawn.map_or(0.0, |point| point.pitch);
    if !pitch.is_finite() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "неверный наклон точки возрождения"));
    }
    out.extend_from_slice(&pitch.to_be_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    /// Отдельная директория на каждый тест: тесты идут вразнобой, и в общей
    /// директории они бы мешали друг другу.
    fn test_directory(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("mc_playerdata_{}", name));

        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("создать директорию для теста");

        directory
    }

    fn sample() -> PlayerData {
        PlayerData {
            effects: Default::default(),
            abilities: Abilities::for_mode(1),
            shoulders: [None,None],
            inventory: Inventory::new(),
            x: 12.5,
            y: 65.0,
            z: -3.25,
            yaw: 90.0,
            pitch: -12.0,
            game_mode: 1,
            dimension: Default::default(),
            vitals: Default::default(),
            respawn: None,
            ender: empty_ender(),
        }
    }

    #[test]
    fn released_fixtures_preserve_inventory_xp_and_position() {
        for (layout, bytes) in [(8, super::incompatible_tests::RELEASED_V8),
            (9, super::incompatible_tests::RELEASED_V9)] {
            let data = parse(bytes).expect("раскладка выпущенного alpha");
            assert_eq!((data.x, data.y, data.z, data.yaw, data.pitch, data.game_mode), (12.5, 65.0, -3.25, 90.0, -12.0, 1));
            assert_eq!(data.inventory.slot(36), Some(crate::inventory::Stack::new(1, 17)));
            assert_eq!(data.inventory.slot(37), Some(crate::inventory::Stack::new(10, 5)));
            assert_eq!(data.ender[4], Some(crate::inventory::Stack::new(1, 7)));
            assert_eq!(data.inventory.cursor(), None);
            assert!(data.inventory.slots().iter().flatten().all(|stack| stack.extras().custom_data.is_none()));
            assert!(data.ender.iter().flatten().all(|stack| stack.extras().custom_data.is_none()));
            assert_eq!((data.vitals.health, data.vitals.food, data.vitals.experience), (18.0, 19, 7));
            assert_eq!(data.vitals.experience_total, if layout == 9 { 42 } else { 7 });
            assert_eq!(data.vitals.xp_seed, 123456);
            assert_eq!(data.abilities, Abilities::for_mode(1));
            let upgraded = encode(&data).unwrap();
            assert_eq!(&upgraded[8..bytes.len()], &bytes[8..]);
            assert_eq!(parse(&upgraded), Some(data));
            for end in 0..bytes.len() { assert!(parse(&bytes[..end]).is_none(), "обрезка {end}"); }
            let mut trailing = bytes.to_vec(); trailing.push(0);
            assert!(parse(&trailing).is_none());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn released_fixtures_upgrade_with_verified_backup_and_restart() {
        use crate::world::{profile, startup};
        for (layout, bytes) in [(8, super::incompatible_tests::RELEASED_V8),
            (9, super::incompatible_tests::RELEASED_V9)] {
            let root = test_directory(&format!("released-upgrade-{layout}"));
            let world = root.join("world");
            let directory = world.join("playerdata");
            fs::create_dir_all(&directory).unwrap();
            let mut manifest = profile::decode(include_bytes!("../testdata/world-profile/26.3-playerdata11.json")).unwrap();
            manifest.save_format.playerdata_layout = layout;
            fs::write(world.join(profile::MANIFEST_NAME), serde_json::to_vec(&manifest).unwrap()).unwrap();
            let uuid = [117; 16];
            let path = path_for(&directory, &uuid);
            fs::write(&path, bytes).unwrap();
            let guard = startup::prepare_for_version(&world, mcsa_protocol::JavaVersion::V26_3).unwrap();
            let updated = profile::read_manifest(&world).unwrap().unwrap();
            assert_eq!(updated.save_format.playerdata_layout, FORMAT_VERSION);
            let backup = root.join("backups/world").join(&updated.snapshot_id);
            crate::world::snapshot::verify_backup(&backup).unwrap();
            assert_eq!(fs::read(backup.join("world/playerdata").join(path.file_name().unwrap())).unwrap(), bytes);
            let catalog = Catalog::new(Profile::Preview26_3);
            let loaded = load_checked_for_catalog(&directory, &uuid, catalog).unwrap().unwrap();
            save_for_catalog(&directory, &uuid, &loaded, catalog).unwrap();
            assert_eq!(&fs::read(&path).unwrap()[4..8], &FORMAT_VERSION.to_be_bytes());
            assert_eq!(load_checked_for_catalog(&directory, &uuid, catalog).unwrap(), Some(loaded));
            drop(guard);
            drop(startup::prepare_for_version(&world, mcsa_protocol::JavaVersion::V26_3).unwrap());
            assert_eq!(fs::read_dir(root.join("backups/world")).unwrap().count(), 1);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn unreleased_main_abilities_layout_ten_is_refused_without_touching_bytes() {
        let root = test_directory("refuse-unreleased-main10");
        let uuid = [118; 16];
        let mut bytes = super::incompatible_tests::RELEASED_V9.to_vec();
        bytes[4..8].copy_from_slice(&10u32.to_be_bytes());
        Abilities::for_mode(1).write(&mut bytes);
        let path = path_for(&root, &uuid);
        fs::write(&path, &bytes).unwrap();
        assert_eq!(load_checked_for_catalog(&root, &uuid, Catalog::new(Profile::Preview26_3)), Err(LoadError::InvalidData));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn identity_copy_failure_leaves_retryable_profile() {
        use std::io::Write;
        let root = test_directory("identity-retry");
        let old = path_for(&root, &[3; 16]);
        let uuid = [4; 16];
        let new = path_for(&root, &uuid);
        let bytes = super::incompatible_tests::RELEASED_V9;
        // Ошибка проверки старого пути не равнозначна отсутствию профиля.
        fs::create_dir(&old).unwrap();
        assert!(adopt_file(&old, &new).is_err());
        assert!(!new.try_exists().unwrap());
        fs::remove_dir(&old).unwrap();
        fs::write(&old, bytes).unwrap();
        let failure = publish_profile(&new, |file| {
            file.write_all(&bytes[..8])?;
            assert!(!new.try_exists()?);
            Err(io::ErrorKind::WriteZero.into())
        });
        assert_eq!(failure.unwrap_err().kind(), io::ErrorKind::WriteZero);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert!(adopt_file(&old, &new).unwrap());
        assert_eq!(fs::read(&old).unwrap(), bytes);
        assert_eq!(fs::read(&new).unwrap(), bytes);
        let loaded = load_checked_for_catalog(&root, &uuid, Catalog::new(Profile::Preview26_3)).unwrap().unwrap();
        assert_eq!(loaded.inventory.slot(36), Some(crate::inventory::Stack::new(1, 17)));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn overlapping_saves_keep_the_published_inventory_intact() {
        use std::io::Write;
        let root = test_directory("overlap");
        let uuid = [7; 16];
        let path = path_for(&root, &uuid);
        let (temp, mut first) = create_pending(&path).unwrap();
        first.write_all(b"partial").unwrap();
        let runtime = Catalog::new(Profile::Preview26_3);
        let current = sample();
        save_for_catalog(&root, &uuid, &current, runtime).unwrap();
        first.write_all(b"still writing").unwrap();
        drop(first);
        assert_eq!(fs::read(&temp).unwrap(), b"partialstill writing");
        assert_eq!(fs::read(&path).unwrap(), encode_for_catalog(&current, runtime).unwrap());
        discard_pending(&temp);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn identity_copy_never_replaces_concurrent_save() {
        use std::io::Write;
        let root = test_directory("identity-concurrent");
        let new = path_for(&root, &[4; 16]);
        let copied = publish_profile(&new, |file| {
            file.write_all(b"old")?;
            fs::write(&new, b"current")
        }).unwrap();
        assert!(!copied);
        assert_eq!(fs::read(&new).unwrap(), b"current");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn identity_change_does_not_follow_links_or_replace_a_player() {
        let root = test_directory("identity-change");
        let old = path_for(&root, &[3; 16]);
        let uuid = [4; 16];
        let new = path_for(&root, &uuid);
        let original = root.join("original");
        let absent = root.join("absent");
        fs::write(&old, b"file-a").unwrap();
        fs::write(&original, b"preserve").unwrap();
        let runtime = Catalog::new(Profile::Preview26_3);
        for target in [&original, &absent] {
            std::os::unix::fs::symlink(target, &new).unwrap();
            assert!(adopt_file(&old, &new).is_err());
            assert!(matches!(load_checked_for_catalog(&root, &uuid, runtime), Err(LoadError::ReadFailure(_))));
            assert!(save_for_catalog(&root, &uuid, &sample(), runtime).is_err());
            assert!(new.is_symlink());
            fs::remove_file(&new).unwrap();
            std::os::unix::fs::symlink(target, new.with_extension("tmp")).unwrap();
            assert!(save_for_catalog(&root, &uuid, &sample(), runtime).is_err());
            fs::remove_file(new.with_extension("tmp")).unwrap();
            assert!(!absent.exists());
            assert_eq!(fs::read(&original).unwrap(), b"preserve");
        }
        assert!(adopt_file(&old, &new).unwrap());
        fs::write(&old, b"file-b").unwrap();
        assert!(!adopt_file(&old, &new).unwrap());
        assert_eq!(fs::read(&new).unwrap(), b"file-a");
        fs::remove_file(&old).unwrap();
        fs::remove_file(&new).unwrap();
        std::os::unix::fs::symlink(&original, &old).unwrap();
        assert!(adopt_file(&old, &new).is_err());
        assert!(!new.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dangling_player_symlink_is_not_a_new_player() {
        let root = test_directory("dangling-player");
        let uuid = [119; 16];
        let path = path_for(&root, &uuid);
        std::os::unix::fs::symlink(root.join("absent"), &path).unwrap();
        assert!(matches!(load_checked_for_catalog(&root, &uuid, Catalog::new(Profile::Preview26_3)), Err(LoadError::ReadFailure(_))));
        assert!(fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn abilities_round_trip_all_seven_fields_for_every_mode() {
        for mode in 0..=3 {
            let mut data = sample();
            data.game_mode = mode;
            data.abilities = Abilities { flying: true, mayfly: true, instabuild: true,
                invulnerable: true, may_build: false, fly_speed: 0.123, walk_speed: 0.234 };
            assert_eq!(parse(&encode(&data).unwrap()), Some(data.clone()));
            data.abilities = Abilities { flying: false, mayfly: false, instabuild: false,
                invulnerable: false, may_build: true, fly_speed: 0.02, walk_speed: 0.03 };
            assert_eq!(parse(&encode(&data).unwrap()), Some(data));
        }
    }

    #[test]
    fn version_nine_restores_mode_abilities_without_flight_and_preserves_total_xp() {
        for mode in 0..=3 {
            let mut data = sample();
            data.game_mode = mode;
            data.vitals.experience_total = 42;
            let mut bytes = encode(&data).unwrap();
            strip_cursor_tail(&mut bytes);
            bytes[4..8].copy_from_slice(&TOTAL_EXPERIENCE_VERSION.to_be_bytes());
            data.abilities = Abilities::for_mode(mode);
            assert_eq!(parse(&bytes), Some(data));
        }
    }

    #[test]
    fn version_eleven_keeps_cursor_and_total_xp_with_default_abilities() {
        let mut data = sample();
        data.inventory.set_cursor(Some(crate::inventory::Stack::new(1, 7)));
        data.vitals.experience_total = 42;
        let mut bytes = encode(&data).unwrap();
        strip_effects_tail(&mut bytes);
        bytes.truncate(bytes.len() - ABILITIES_SIZE);
        bytes[4..8].copy_from_slice(&MOB_STORAGE_VERSION.to_be_bytes());
        assert_eq!(parse(&bytes), Some(data));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn legacy_players_upgrade_through_real_startup_with_inventory_and_mode_preserved() {
        use crate::world::{profile, startup};
        for (version, catalog) in [
            (mcsa_protocol::JavaVersion::V26_1_2, Catalog::new(Profile::Java26_1_2)),
            (mcsa_protocol::JavaVersion::V26_3, Catalog::new(Profile::Preview26_3)),
        ] {
            for layout in [10u32, 11] {
                for mode in 0..=3 {
                    let root = test_directory(&format!("startup-{}-{layout}-{mode}", version.name()));
                    let world = root.join("world");
                    let directory = world.join("playerdata");
                    fs::create_dir_all(&directory).unwrap();
                    // Реальный манифест предыдущей сборки, включая нулевой snapshot_id.
                    let mut manifest = profile::decode(include_bytes!("../testdata/world-profile/26.3-playerdata11.json")).unwrap();
                    if version == mcsa_protocol::JavaVersion::V26_1_2 {
                        let base = profile::current_profile();
                        manifest.gameplay_version = base.gameplay_version;
                        manifest.registry_id = base.registry_id;
                    }
                    manifest.save_format.playerdata_layout = layout;
                    let original_manifest = serde_json::to_vec(&manifest).unwrap();
                    fs::write(world.join(profile::MANIFEST_NAME), &original_manifest).unwrap();
                    let mut expected = sample();
                    expected.game_mode = mode;
                    expected.abilities = Abilities::for_mode(mode);
                    expected.inventory.set(36, Some(crate::inventory::Stack::new(1, 17)));
                    expected.inventory.set_cursor(Some(crate::inventory::Stack::new(1, 7)));
                    expected.vitals.experience_total = 42;
                    let uuid = [123; 16];
                    let path = path_for(&directory, &uuid);
                    let mut legacy = encode_inner(&expected, catalog).unwrap();
                    // Раскладки10/11 отличаются от12 отсутствием способностей.
                    strip_effects_tail(&mut legacy);
                    legacy.truncate(legacy.len() - ABILITIES_SIZE);
                    legacy[4..8].copy_from_slice(&layout.to_be_bytes());
                    fs::write(&path, &legacy).unwrap();
                    let guard = startup::prepare_for_version(&world, version).unwrap();
                    let updated = profile::read_manifest(&world).unwrap().unwrap();
                    assert_eq!(updated.save_format.playerdata_layout, FORMAT_VERSION);
                    assert_eq!(updated.gameplay_version, manifest.gameplay_version);
                    assert_eq!(updated.registry_id, manifest.registry_id);
                    assert_ne!(updated.snapshot_id, manifest.snapshot_id);
                    let snapshot = root.join("backups/world").join(&updated.snapshot_id);
                    assert_eq!(crate::world::snapshot::verify_backup(&snapshot).unwrap().snapshot_id(), updated.snapshot_id);
                    let backup = snapshot.join("world");
                    assert_eq!(fs::read(backup.join(profile::MANIFEST_NAME)).unwrap(), original_manifest);
                    assert_eq!(fs::read(backup.join("playerdata").join(path.file_name().unwrap())).unwrap(), legacy);
                    assert_eq!(fs::read(&path).unwrap(), legacy);
                    let loaded = load_checked_for_catalog(&directory, &uuid, catalog).unwrap().unwrap();
                    assert_eq!(loaded, expected);
                    save_for_catalog(&directory, &uuid, &loaded, catalog).unwrap();
                    assert_eq!(load_checked_for_catalog(&directory, &uuid, catalog).unwrap(), Some(expected));
                    assert_eq!(&fs::read(&path).unwrap()[8..legacy.len()], &legacy[8..]);
                    drop(guard);
                    drop(startup::prepare_for_version(&world, version).unwrap());
                    assert_eq!(fs::read_dir(root.join("backups/world")).unwrap().count(), 1);
                    fs::remove_dir_all(root).unwrap();
                }
            }
        }
    }

    #[test]
    fn respawn_rotation_survives_saves_and_compatible_v13_reads() {
        let mut data = sample();
        data.respawn = Some(crate::bed::RespawnPoint {
            dimension: crate::dimension::Dimension::Overworld, pos: (1, 100, 2),
            yaw: -71.25, pitch: 31.5, forced: true,
        });
        let mut bytes = encode(&data).unwrap();
        assert_eq!(parse(&bytes), Some(data.clone()));
        let start = bytes.len() - 4;
        for len in start..bytes.len() {
            assert!(parse(&bytes[..len]).is_none());
        }
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            bytes[start..].copy_from_slice(&bad.to_be_bytes());
            assert!(parse(&bytes).is_none());
            data.respawn.as_mut().unwrap().pitch = bad;
            assert!(encode(&data).is_err());
        }
        bytes.truncate(start);
        bytes[4..8].copy_from_slice(&13u32.to_be_bytes());
        data.respawn.as_mut().unwrap().pitch = 0.0;
        assert_eq!(parse(&bytes), Some(data));
        let mut orphan = encode(&sample()).unwrap();
        let start = orphan.len() - 4;
        orphan[start..].copy_from_slice(&1f32.to_be_bytes());
        assert!(parse(&orphan).is_none());
    }

    #[test]
    fn corrupt_or_truncated_abilities_are_rejected() {
        let mut bytes = encode(&sample()).unwrap();
        strip_effects_tail(&mut bytes);
        bytes[4..8].copy_from_slice(&ABILITIES_VERSION.to_be_bytes());
        for missing in 1..=ABILITIES_SIZE {
            assert!(parse(&bytes[..bytes.len() - missing]).is_none());
        }
        let start = bytes.len() - ABILITIES_SIZE;
        for flag in 0..5 {
            let mut bad = bytes.clone();
            bad[start + flag] = 2;
            assert!(parse(&bad).is_none());
        }
        for offset in [5, 9] {
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut bad = bytes.clone();
                bad[start + offset..start + offset + 4].copy_from_slice(&value.to_be_bytes());
                assert!(parse(&bad).is_none());
            }
        }
    }

    fn strip_effects_tail(bytes: &mut Vec<u8>) {
        bytes.truncate(bytes.len() - 4); // наклон v14
        let mut tail = bytes.as_slice();
        effects::take(&mut tail).expect("хвост эффектов v13");
        let length = tail.len();
        bytes.truncate(length);
    }

    fn strip_cursor_tail(bytes: &mut Vec<u8>) {
        strip_effects_tail(bytes);
        bytes.truncate(bytes.len() - ABILITIES_SIZE);
        let mut tail = bytes.as_slice();
        cursor::take(&mut tail).expect("хвост курсора v10");
        let length = tail.len();
        bytes.truncate(length);
        bytes[4..8].copy_from_slice(&TOTAL_EXPERIENCE_VERSION.to_be_bytes());
    }

    #[test]
    fn cursor_encoding_failure_preserves_previous_player_file() {
        let directory = test_directory("cursor-write-error");
        let uuid = [234; 16];
        let data = sample();
        save(&directory, &uuid, &data).unwrap();
        let original = fs::read(path_for(&directory, &uuid)).unwrap();
        let invalid = crate::inventory::Stack::new(crate::blocks::item_named("diamond").unwrap(), 65);
        let mut wrong = data.clone();
        wrong.inventory.set_cursor(Some(invalid));
        assert_eq!(save(&directory, &uuid, &wrong).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(path_for(&directory, &uuid)).unwrap(), original);
        let oversized = crate::inventory::Stack::new(crate::blocks::item_named("diamond").unwrap(), 1)
            .with_extras(crate::stackdata::Data { name: Some("a".repeat(65536)), ..Default::default() });
        wrong.inventory.set_cursor(Some(oversized));
        assert_eq!(save(&directory, &uuid, &wrong).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(path_for(&directory, &uuid)).unwrap(), original);
        assert_eq!(load(&directory, &uuid), Some(data));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn cursor_modifier_limit_never_replaces_the_file_with_truncated_components() {
        let directory = test_directory("cursor-modifier-loss");
        let uuid = [235; 16];
        let data = sample();
        save(&directory, &uuid, &data).unwrap();
        let original = fs::read(path_for(&directory, &uuid)).unwrap();
        let modifier_stack = |id: &str| {
            // Этот вход допускает длинный id; cursor writer не должен
            // превращать его в более короткий, даже если весь payload мал.
            let spec = format!("diamond[attribute_modifiers=[{{type:attack_damage,id:\"{id}\",amount:2,operation:add_value,slot:mainhand}}]]");
            let (_, extras) = crate::stackdata::parse_item_spec(&spec).unwrap();
            crate::inventory::Stack::new(crate::blocks::item_named("diamond").unwrap(), 7).with_extras(extras)
        };
        for id in [format!("mcsa:{}", "a".repeat(251)), format!("mcsa:{}я", "a".repeat(249))] {
            assert_eq!(id.len(), 256);
            let mut invalid = data.clone();
            invalid.inventory.set_cursor(Some(modifier_stack(&id)));
            assert_eq!(save(&directory, &uuid, &invalid).unwrap_err().kind(), io::ErrorKind::InvalidData);
            assert_eq!(fs::read(path_for(&directory, &uuid)).unwrap(), original);
            assert_eq!(load(&directory, &uuid), Some(data.clone()));
        }
        for id in [format!("mcsa:{}", "a".repeat(250)), format!("mcsa:{}я", "a".repeat(248))] {
            assert_eq!(id.len(), 255);
            let mut valid = data.clone();
            valid.inventory.set_cursor(Some(modifier_stack(&id)));
            save(&directory, &uuid, &valid).unwrap();
            assert_eq!(load(&directory, &uuid), Some(valid));
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn earned_experience_survives_level_spending_and_version_eight_is_readable() {
        // anvil-rename-repair: опыт шкалы и общий опыт теперь независимы.
        let mut data = sample();
        data.vitals.experience = 1288;
        data.vitals.experience_total = 0;
        let mut bytes = encode(&data).unwrap();
        assert_eq!(parse(&bytes), Some(data.clone()));
        strip_cursor_tail(&mut bytes);
        bytes.truncate(bytes.len() - 4);
        bytes[4..8].copy_from_slice(&SHOULDERS_VERSION.to_be_bytes());
        data.vitals.experience_total = data.vitals.experience;
        assert_eq!(parse(&bytes), Some(data));
    }

    /// Записанное положение читается обратно ровно таким же: иначе игрок
    /// после перезапуска оказывался бы не там, где стоял.
    #[test]
    fn saved_position_is_read_back() {
        let directory = test_directory("round_trip");

        save(&directory, &[1; 16], &sample()).expect("записать");
        assert_eq!(load(&directory, &[1; 16]), Some(sample()));
    }

    /// Эндер-сундук переживает файл: ячейки с довесками читаются такими же,
    /// а файл прежней версии читается с пустым сундуком.
    #[test]
    fn the_ender_chest_is_saved_with_the_player() {
        let directory = test_directory("ender");
        let stone = crate::blocks::item_named("stone").expect("камень");
        let mut data = sample();

        data.ender[0] = Some(crate::inventory::Stack::new(stone, 12));
        data.ender[26] = Some(crate::inventory::Stack::new(stone, 64));
        save(&directory, &[8; 16], &data).expect("записать");
        assert_eq!(load(&directory, &[8; 16]), Some(data));

        // Прежняя версия (6): тот же файл без хвоста эндер-сундука.
        let mut old = fs::read(path_for(&directory, &[8; 16])).expect("прочитать");
        strip_cursor_tail(&mut old);
        old.truncate(old.len() - 4); // общий опыт версии 9
        let tail = u32::from_be_bytes(old[old.len() - 4..].try_into().expect("длина")) as usize;

        old.truncate(old.len() - 4 - tail);
        let tail = u32::from_be_bytes(old[old.len()-4..].try_into().expect("длина сундука")) as usize;
        old.truncate(old.len()-4-tail);
        old[4..8].copy_from_slice(&XP_SEED_VERSION.to_be_bytes());
        fs::write(path_for(&directory, &[9; 16]), &old).expect("записать");
        assert_eq!(load(&directory, &[9; 16]).map(|loaded| loaded.ender), Some(empty_ender()));
    }

    /// Версии 7 и 8 разбираются вместе с переменным хвостом инвентаря.
    #[test]
    fn shoulders_round_trip_and_version_seven_still_loads() {
        let uuid=[9;16];
        let mut data=sample(); let mut parrot=crate::mob::Mob::new(1,crate::mob::Kind::Parrot,(0.0,1.0,0.0));
        parrot.small.variant=4; parrot.tame.owner=Some(uuid);
        let mut stored=Vec::new(); parrot.write(&mut stored); data.shoulders[0]=Some(stored);
        let mut old=encode(&data).unwrap(); assert_eq!(parse(&old),Some(data.clone()));
        strip_cursor_tail(&mut old);
        old.truncate(old.len() - 4);
        let length=u32::from_be_bytes(old[old.len()-4..].try_into().unwrap()) as usize;
        old.truncate(old.len()-4-length); old[4..8].copy_from_slice(&ENDER_VERSION.to_be_bytes());
        data.shoulders=[None,None];
        assert_eq!(parse(&old),Some(data));
    }

    fn shoulder_bytes(kind: crate::mob::Kind, stack: Option<crate::inventory::Stack>) -> Vec<u8> {
        let mut mob = crate::mob::Mob::new(1, kind, (0.0, 1.0, 0.0));
        if let Some(stack) = stack { mob.equipment = Some([Some(stack), None, None, None, None, None]); }
        let mut stored = Vec::new(); mob.write(&mut stored); stored
    }

    #[test]
    fn shoulder_catalog_checks_nested_gear_on_real_load_and_save_without_replacing_bytes() {
        use crate::{inventory::Stack, gameplay_catalog::WHITE_SLAB_ITEM};
        let directory = test_directory("shoulder-catalog"); let uuid = [215; 16];
        let native = Catalog::new(Profile::Java26_1_2); let preview = Catalog::new(Profile::Preview26_3);
        let path = path_for(&directory, &uuid);
        for slot in 0..2 {
            let clean = sample(); save_for_catalog(&directory, &uuid, &clean, native).unwrap();
            let original = fs::read(&path).unwrap();
            let inner = crate::stackdata::Content { slot: 0, item: WHITE_SLAB_ITEM, count: 1, data: None };
            let gear = Stack::new(crate::blocks::item_named("shulker_box").unwrap(), 1).with_extras(crate::stackdata::Data { contents: vec![inner], ..Default::default() });
            let mut data = sample(); data.shoulders[slot] = Some(shoulder_bytes(crate::mob::Kind::Parrot, Some(gear)));
            assert!(save_for_catalog(&directory, &uuid, &data, native).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
            assert!(!path.with_extension("tmp").exists());
            save_for_catalog(&directory, &uuid, &data, preview).unwrap();
            let preview_bytes = fs::read(&path).unwrap();
            assert_eq!(load_checked_for_catalog(&directory, &uuid, preview), Ok(Some(data.clone())));
            let error = load_checked_for_catalog(&directory, &uuid, native).unwrap_err();
            assert!(matches!(error, LoadError::IncompatibleInventory(StackError { path, .. }) if path == [StackLocation::Shoulder(slot), StackLocation::MobEquipment(0), StackLocation::Container(0)]));
            assert_eq!(fs::read(&path).unwrap(), preview_bytes);
            data.shoulders[slot] = Some(shoulder_bytes(crate::mob::Kind::Parrot, Some(Stack::new(999_999, 1))));
            for catalog in [native, preview] { assert!(save_for_catalog(&directory, &uuid, &data, catalog).is_err()); }
            assert_eq!(fs::read(&path).unwrap(), preview_bytes);
            // Подготовка неподходящего файла намеренно обходит production-писатель.
            fs::write(&path, encode_inner(&data, preview).unwrap()).unwrap();
            let invalid_bytes = fs::read(&path).unwrap();
            for catalog in [native, preview] { assert!(load_checked_for_catalog(&directory, &uuid, catalog).is_err()); }
            assert_eq!(fs::read(&path).unwrap(), invalid_bytes);
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn malformed_shoulders_never_become_empty_or_overwrite_previous_player() {
        use crate::{inventory::Stack, mob::{Mob, Kind}};
        let directory = test_directory("shoulder-malformed"); let uuid = [216; 16];
        let native = Catalog::new(Profile::Java26_1_2); let path = path_for(&directory, &uuid);
        let valid = shoulder_bytes(Kind::Parrot, None);
        let mut trailing = valid.clone(); trailing.push(0);
        let mut truncated = valid.clone(); truncated.pop();
        let mut annex_parrot = Mob::new(2, Kind::Parrot, (0.0, 1.0, 0.0));
        annex_parrot.h.trial_gear = Some([Some(Stack::new(1, 2)), None, None]);
        let mut unknown_schema = Vec::new(); annex_parrot.write(&mut unknown_schema);
        // Annex: u32 длина, schema1, mask16, полная стопка и две пустых.
        let annex = [0, 0, 0, 13, 1, 16, 1, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0];
        assert!(unknown_schema.ends_with(&annex));
        let schema = unknown_schema.len() - 13; unknown_schema[schema] = 2;
        let malformed = [Vec::new(), truncated, trailing, shoulder_bytes(Kind::Cow, None), unknown_schema];
        for (case, shoulder) in malformed.into_iter().enumerate() {
            save_for_catalog(&directory, &uuid, &sample(), native).unwrap();
            let original = fs::read(&path).unwrap();
            let mut invalid = sample(); invalid.shoulders[case % 2] = Some(shoulder);
            assert!(save_for_catalog(&directory, &uuid, &invalid, native).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
            fs::write(&path, encode_inner(&invalid, native).unwrap()).unwrap();
            let before = fs::read(&path).unwrap();
            assert!(load_checked_for_catalog(&directory, &uuid, native).is_err());
            assert_eq!(fs::read(&path).unwrap(), before);
        }
        // Текущий простой Parrot использует прежнюю раскладку без annex.
        let mut old = sample(); old.shoulders[0] = Some(valid);
        let mut bytes = encode_inner(&old, native).unwrap();
        strip_effects_tail(&mut bytes);
        bytes.truncate(bytes.len() - ABILITIES_SIZE);
        bytes[4..8].copy_from_slice(&10u32.to_be_bytes());
        fs::write(&path, &bytes).unwrap();
        assert_eq!(load_checked_for_catalog(&directory, &uuid, native), Ok(Some(old)));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_dir_all(directory).unwrap();
    }

    /// Старые раскладки строим напрямую: новый писатель не должен менять
    /// проверку совместимости при добавлении очередного хвоста файла.
    #[test]
    fn explicit_catalog_player_file_preserves_preview_items_and_refuses_downgrade() {
        use crate::gameplay_catalog::slabs;
        use crate::inventory::Stack;
        let directory = test_directory("catalog_preview");
        let uuid = [43; 16];
        let preview = Catalog::new(Profile::Preview26_3);
        let base = Catalog::new(Profile::Java26_1_2);
        for row in slabs() {
            let mut data = sample();
            let slab = Stack::new(row.item, 37).with_extras(crate::stackdata::Data { name: Some(row.name.into()), ..Default::default() });
            data.inventory.set_for_catalog(crate::inventory::FIRST_HOTBAR as usize, Some(slab), preview).unwrap();
            data.inventory.set_cursor(Some(slab.with_count(11)));
            data.ender[26] = Some(slab.with_count(23));
            save_for_catalog(&directory, &uuid, &data, preview).unwrap();
            let original = fs::read(path_for(&directory, &uuid)).unwrap();
            assert_eq!(load_checked_for_catalog(&directory, &uuid, preview), Ok(Some(data.clone())), "{}", row.name);
            assert!(matches!(load_checked_for_catalog(&directory, &uuid, base), Err(LoadError::IncompatibleInventory(_))));
            assert!(save_for_catalog(&directory, &uuid, &data, base).is_err());
            assert_eq!(fs::read(path_for(&directory, &uuid)).unwrap(), original);
            assert!(!path_for(&directory, &uuid).with_extension("tmp").exists());
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn explicit_player_reader_never_turns_existing_corruption_into_new_player() {
        let directory = test_directory("catalog_corrupt");
        let uuid = [44; 16];
        let catalog = Catalog::new(Profile::Java26_1_2);
        assert_eq!(load_checked_for_catalog(&directory, &uuid, catalog), Ok(None));
        fs::write(path_for(&directory, &uuid), b"MCPD").unwrap();
        assert_eq!(load_checked_for_catalog(&directory, &uuid, catalog), Err(LoadError::InvalidData));
        let mut data = sample();
        data.ender[0] = Some(crate::inventory::Stack::new(crate::blocks::item_named("stone").unwrap(), 65));
        let original = fs::read(path_for(&directory, &uuid)).unwrap();
        assert!(save_for_catalog(&directory, &uuid, &data, catalog).is_err());
        assert_eq!(fs::read(path_for(&directory, &uuid)).unwrap(), original);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn frozen_version_ten_cursor_and_empty_cursor_remain_readable_after_version_eleven() {
        // Зафиксированный v10: слот36 stone5, выбран3, курсор stone7,
        // seed77, experience1234/total4321. Не создаётся текущим encode().
        const V10_HEX: &str = "4d4350440000000a40290000000000004050400000000000c00a00000000000042b40000c14000000000000103012400000001000000050041a000000000001440a00000000000000000012c0000000000000000000004d20000004d0000000000000000000000000000000000000000000000015b6e756c6c2c6e756c6c5d0000000b000010e101000000010000000700000009";
        let original: Vec<u8> = V10_HEX.as_bytes().as_chunks::<2>().0.iter().map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()
        }).collect();
        let mut expected = sample();
        expected.inventory.select(3);
        expected.inventory.set(36, Some(crate::inventory::Stack::new(1, 5)));
        expected.vitals.xp_seed = 77;
        expected.vitals.experience = 1234;
        expected.vitals.experience_total = 4321;
        for cursor in [Some(crate::inventory::Stack::new(1, 7)), None] {
            let mut bytes = original.clone();
            if cursor.is_none() { bytes.truncate(bytes.len() - 13); bytes.extend([0, 0, 0, 0, 1]); }
            expected.inventory.set_cursor(cursor);
            assert_eq!(check_layout(&bytes), Ok(()));
            assert_eq!(parse(&bytes), Some(expected.clone()));
            assert_eq!(parse_with_catalog(&bytes, Some(Catalog::new(Profile::Java26_1_2))), Some(expected.clone()));
            let rewritten = encode(&expected).unwrap();
            assert_eq!(u32::from_be_bytes(rewritten[4..8].try_into().unwrap()), FORMAT_VERSION);
            assert_eq!(parse(&rewritten), Some(expected.clone()));
            assert_eq!(parse_with_catalog(&rewritten, Some(Catalog::new(Profile::Java26_1_2))), Some(expected.clone()));
            // Старый курсор обязателен и в10, и в11: обрезка не превращается в None.
            let mut damaged = bytes; damaged.pop();
            assert!(parse(&damaged).is_none());
        }
        let mut future = original;
        future[4..8].copy_from_slice(&(FORMAT_VERSION + 1).to_be_bytes());
        assert_eq!(check_layout(&future), Err(LoadError::UnsupportedLayout(FORMAT_VERSION + 1)));
    }

    #[test]
    fn all_legacy_versions_preserve_their_saved_fields() {
        let mut data = sample();
        let stone = crate::blocks::item_named("stone").expect("камень");

        data.inventory.set(crate::inventory::FIRST_HOTBAR, Some(crate::inventory::Stack::new(stone, 12)));
        data.inventory.select(3);
        data.dimension = crate::dimension::Dimension::Nether;
        data.vitals = SavedVitals { health: 7.5, food: 9, saturation: 0.0, exhaustion: 2.25, air: 120, fire: 60, fall: 4.5, experience: 1234, experience_total: 6543, xp_seed: -77 };
        data.respawn = Some(crate::bed::RespawnPoint { dimension: crate::dimension::Dimension::Nether, pos: (3, 70, -9), yaw: -90.0, pitch: 0.0, forced: false });
        data.ender[26] = Some(crate::inventory::Stack::new(stone, 64));

        for version in OLD_FORMAT_VERSION..=TOTAL_EXPERIENCE_VERSION {
            let mut bytes = Vec::new();
            let mut expected = sample();

            bytes.extend_from_slice(MAGIC);
            bytes.extend_from_slice(&version.to_be_bytes());
            bytes.extend_from_slice(&data.x.to_be_bytes());
            bytes.extend_from_slice(&data.y.to_be_bytes());
            bytes.extend_from_slice(&data.z.to_be_bytes());
            bytes.extend_from_slice(&data.yaw.to_be_bytes());
            bytes.extend_from_slice(&data.pitch.to_be_bytes());
            bytes.extend_from_slice(&data.game_mode.to_be_bytes());

            if version >= INVENTORY_VERSION {
                bytes.extend_from_slice(&data.inventory.to_bytes());
                expected.inventory = data.inventory.clone();
            }
            if version >= DIMENSION_VERSION {
                bytes.push(data.dimension.index() as u8);
                expected.dimension = data.dimension;
            }
            if version >= VITALS_VERSION {
                data.vitals.write(&mut bytes);
                expected.vitals = SavedVitals { xp_seed: 0, experience_total: data.vitals.experience, ..data.vitals };
            }
            if version >= XP_SEED_VERSION {
                bytes.extend_from_slice(&data.vitals.xp_seed.to_be_bytes());
                expected.vitals.xp_seed = data.vitals.xp_seed;
            }
            if version >= RESPAWN_VERSION {
                crate::bed::RespawnPoint::write(data.respawn.as_ref(), &mut bytes);
                expected.respawn = data.respawn;
            }
            if version >= ENDER_VERSION {
                write_ender(&data.ender, &mut bytes);
                expected.ender = data.ender.clone();
            }

            if version >= SHOULDERS_VERSION {
                let shoulders = serde_json::to_vec(&data.shoulders).unwrap();
                bytes.extend_from_slice(&shoulders);
                bytes.extend_from_slice(&(shoulders.len() as u32).to_be_bytes());
                expected.shoulders = data.shoulders.clone();
            }
            if version >= TOTAL_EXPERIENCE_VERSION {
                bytes.extend_from_slice(&data.vitals.experience_total.to_be_bytes());
                expected.vitals.experience_total = data.vitals.experience_total;
            }
            assert_eq!(parse_with_catalog(&bytes, Some(Catalog::new(Profile::Java26_1_2))), Some(expected.clone()), "строгая версия {version}");
            assert_eq!(parse(&bytes), Some(expected), "версия {version}");
        }
    }

    /// Файла нет — игрок заходит впервые, и это не ошибка.
    #[test]
    fn a_missing_file_means_a_new_player() {
        let directory = test_directory("missing");

        assert_eq!(load(&directory, &[2; 16]), None);
    }

    /// У каждого игрока свой файл: чужое положение ему не достаётся.
    #[test]
    fn players_do_not_share_files() {
        let directory = test_directory("separate");

        save(&directory, &[3; 16], &sample()).expect("записать первого");

        let other = PlayerData {
            x: -100.0,
            ..sample()
        };
        save(&directory, &[4; 16], &other).expect("записать второго");

        assert_eq!(load(&directory, &[3; 16]), Some(sample()));
        assert_eq!(load(&directory, &[4; 16]), Some(other));
        assert_eq!(load(&directory, &[5; 16]), None);
    }

    /// Испорченный файл не читается — игрок просто зайдёт как в первый раз.
    /// Важно, что сервер при этом не падает.
    #[test]
    fn a_broken_file_is_not_trusted() {
        let directory = test_directory("broken");

        let path = path_for(&directory, &[6; 16]);

        fs::write(&path, b"this is not a player file at all").expect("записать мусор");
        assert_eq!(load(&directory, &[6; 16]), None);

        // Наш файл, но обрезанный: читать его нельзя.
        let mut truncated = Vec::new();
        truncated.extend_from_slice(MAGIC);
        truncated.extend_from_slice(&FORMAT_VERSION.to_be_bytes());
        truncated.extend_from_slice(&1.0f64.to_be_bytes());

        fs::write(&path, &truncated).expect("записать обрезанный файл");
        assert_eq!(load(&directory, &[6; 16]), None);

        // Наш файл, но другой версии формата.
        let mut other_version = Vec::new();
        other_version.extend_from_slice(MAGIC);
        other_version.extend_from_slice(&(FORMAT_VERSION + 1).to_be_bytes());
        other_version.resize(SIZE, 0);

        fs::write(&path, &other_version).expect("записать файл другой версии");
        assert_eq!(load(&directory, &[6; 16]), None);
    }

    /// Имя файла — опознаватель игрока: два разных игрока не могут попасть
    /// в один файл.
    #[test]
    fn the_file_is_named_after_the_player() {
        let directory = Path::new("world/playerdata");

        let mut uuid = [0u8; 16];
        uuid[0] = 0xab;
        uuid[15] = 0x0f;

        let path = path_for(directory, &uuid);

        assert_eq!(
            path,
            Path::new("world/playerdata/ab00000000000000000000000000000f.mcrw")
        );

        assert_ne!(path, path_for(directory, &[0u8; 16]));
    }

    /// Инвентарь записывается вместе с положением и читается обратно таким же:
    /// иначе игрок терял бы вещи при каждом выходе.
    #[test]
    fn the_inventory_is_saved_with_the_player() {
        use crate::inventory::Stack;

        let directory = test_directory("inventory");

        let mut inventory = Inventory::new();
        inventory.set(crate::inventory::FIRST_HOTBAR, Some(Stack::new(1, 12)));
        inventory.set(crate::inventory::OFFHAND, Some(Stack::new(5, 1)));
        inventory.select(3);

        let data = PlayerData { inventory, ..sample() };

        save(&directory, &[7; 16], &data).expect("записать");
        assert_eq!(load(&directory, &[7; 16]), Some(data));
    }

    /// Файл прежней версии, без инвентаря, читается по-прежнему: игрок встанет
    /// там, где вышел, просто с пустыми руками.
    #[test]
    fn custom_tnt_is_saved_with_the_player() {
        let directory = test_directory("custom-tnt");
        let uuid = [0x5a; 16];
        let mut data = sample();
        let cluster = crate::custom_tnt::by_name("cluster").expect("cluster");
        let stack = crate::custom_tnt::stack(cluster, 7).expect("динамит");

        data.inventory.set(crate::inventory::FIRST_HOTBAR + 2, Some(stack));
        save(&directory, &uuid, &data).expect("записать");

        let read = load(&directory, &uuid).expect("прочитать");
        assert_eq!(read.inventory.slot(crate::inventory::FIRST_HOTBAR + 2), Some(stack));

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_old_file_is_still_read() {
        let directory = test_directory("old_version");
        let path = path_for(&directory, &[8; 16]);

        let data = sample();

        let mut old = Vec::new();
        old.extend_from_slice(MAGIC);
        old.extend_from_slice(&OLD_FORMAT_VERSION.to_be_bytes());
        old.extend_from_slice(&data.x.to_be_bytes());
        old.extend_from_slice(&data.y.to_be_bytes());
        old.extend_from_slice(&data.z.to_be_bytes());
        old.extend_from_slice(&data.yaw.to_be_bytes());
        old.extend_from_slice(&data.pitch.to_be_bytes());
        old.extend_from_slice(&data.game_mode.to_be_bytes());

        fs::write(&path, &old).expect("записать старый файл");

        assert_eq!(load(&directory, &[8; 16]), Some(data));
    }

    /// Здоровье, еда, воздух, огонь и падение переживают перезапуск.
    #[test]
    fn vitals_are_saved_with_the_player() {
        let directory = test_directory("vitals");
        let data = PlayerData {
            vitals: SavedVitals { health: 7.5, food: 9, saturation: 0.0, exhaustion: 2.25, air: 120, fire: 60, fall: 4.5, experience: 1234, experience_total: 1234, xp_seed: -77 },
            ..sample()
        };

        save(&directory, &[9; 16], &data).expect("записать");
        assert_eq!(load(&directory, &[9; 16]), Some(data));
    }

    /// Точка возрождения (кровать в Незере — якорь) переживает перезапуск.
    #[test]
    fn the_respawn_point_is_saved_with_the_player() {
        let directory = test_directory("respawn");
        let data = PlayerData {
            respawn: Some(crate::bed::RespawnPoint { dimension: crate::dimension::Dimension::Nether, pos: (3, 70, -9), yaw: -90.0, pitch: 0.0, forced: false }),
            ..sample()
        };

        save(&directory, &[11; 16], &data).expect("записать");
        assert_eq!(load(&directory, &[11; 16]), Some(data));
    }

    /// Файл четвёртой версии (без точки возрождения) читается: точки нет.
    #[test]
    fn a_version_four_file_has_no_respawn_point() {
        let directory = test_directory("v4");
        let data = sample();

        save(&directory, &[12; 16], &data).expect("записать");

        let path = path_for(&directory, &[12; 16]);
        let mut bytes = fs::read(&path).expect("прочитать");
        strip_cursor_tail(&mut bytes);

        bytes.truncate(bytes.len() - 4); // общий опыт версии 9
        // Сначала убираем попугаев и длину их записи, добавленные в версии 8.
        let shoulders = u32::from_be_bytes(bytes[bytes.len() - 4..].try_into().expect("длина попугаев")) as usize;
        bytes.truncate(bytes.len() - 4 - shoulders);

        // Четвёртая версия — без семени зачарования и точки возрождения:
        // семя читается нулём и заведётся заново.
        // Пустой эндер-сундук — число ячеек и длина записи: пять байт.
        bytes.truncate(bytes.len() - 5 - crate::bed::RespawnPoint::SIZE - XP_SEED_SIZE);
        bytes[4..8].copy_from_slice(&VITALS_VERSION.to_be_bytes());
        fs::write(&path, &bytes).expect("записать");

        let mut expected = data;

        expected.vitals.xp_seed = 0;
        expected.respawn = None;
        assert_eq!(load(&directory, &[12; 16]), Some(expected));
    }

    /// Файл третьей версии (без здоровья) читается: игрок сыт и здоров.
    #[test]
    fn a_version_three_file_gives_a_full_player() {
        let directory = test_directory("v3");
        let data = sample();
        let mut old = Vec::new();

        old.extend_from_slice(MAGIC);
        old.extend_from_slice(&DIMENSION_VERSION.to_be_bytes());
        old.extend_from_slice(&data.x.to_be_bytes());
        old.extend_from_slice(&data.y.to_be_bytes());
        old.extend_from_slice(&data.z.to_be_bytes());
        old.extend_from_slice(&data.yaw.to_be_bytes());
        old.extend_from_slice(&data.pitch.to_be_bytes());
        old.extend_from_slice(&data.game_mode.to_be_bytes());
        old.extend_from_slice(&data.inventory.to_bytes());
        old.push(data.dimension.index() as u8);

        fs::write(path_for(&directory, &[10; 16]), &old).expect("записать");

        let read = load(&directory, &[10; 16]).expect("прочитать");

        assert_eq!(read.vitals, SavedVitals::default());
        assert_eq!(read, data);
    }

    /// Здоровье из невозможных чисел файлу не верится.
    #[test]
    fn nonsense_vitals_are_rejected() {
        let mut bytes = Vec::new();

        SavedVitals { health: f32::NAN, ..Default::default() }.write(&mut bytes);
        assert_eq!(SavedVitals::read(&bytes), None);

        bytes.clear();
        SavedVitals { food: 99, ..Default::default() }.write(&mut bytes);
        assert_eq!(SavedVitals::read(&bytes), None);

        bytes.clear();
        SavedVitals::default().write(&mut bytes);
        assert_eq!(SavedVitals::read(&bytes), Some(SavedVitals::default()));
        assert_eq!(SavedVitals::read(&bytes[1..]), None);
    }
}

#[cfg(test)]
#[path = "playerdata/incompatible_tests.rs"]
mod incompatible_tests;

#[cfg(test)]
mod explicit_main_import_tests {
    use super::*;
    const MAIN10: &[u8] = include_bytes!("../testdata/playerdata/main10-abilities.mcrw");
    const PLUGIN10: &[u8] = include_bytes!("../testdata/playerdata/main10-plugin-shoulder.mcrw");
    fn catalog() -> Catalog { Catalog::new(Profile::Java26_1_2) }

    #[test]
    fn explicit_main10_preserves_common_fields_and_all_abilities() {
        let out = convert_main_playerdata(MAIN10, catalog()).unwrap();
        let mut expected = parse(super::incompatible_tests::RELEASED_V9).unwrap();
        expected.abilities = Abilities { flying: true, mayfly: true, instabuild: true,
            invulnerable: false, may_build: true, fly_speed: 0.125, walk_speed: 0.25 };
        let actual = parse(&out).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(&out[4..8], &FORMAT_VERSION.to_be_bytes());
        assert!(parse(MAIN10).is_none(), "обычный reader10 не угадывает main");
        assert_eq!(MAIN10, include_bytes!("../testdata/playerdata/main10-abilities.mcrw"));
        for bytes in [super::incompatible_tests::RELEASED_V8, super::incompatible_tests::RELEASED_V9] {
            assert_eq!(parse(&convert_main_playerdata(bytes, catalog()).unwrap()), parse(bytes));
        }
    }

    #[test]
    fn explicit_main10_keeps_plugin_metadata_and_normalizes_shoulder_tail() {
        let out = convert_main_playerdata(PLUGIN10, catalog()).unwrap();
        let loaded = parse(&out).unwrap();
        validate_player(&loaded, catalog()).unwrap();
        assert_eq!(loaded.inventory.slot(36).unwrap().count, 17);
        assert_eq!(loaded.inventory.slot(36).unwrap().extras().name.as_deref(), Some("Frozen stone"));
        assert_eq!(loaded.inventory.slot(36).unwrap().extras().plugin_meta.as_deref(), Some(r#"{"pdc":{"fixture":"main"}}"#));
        assert_eq!(loaded.inventory.slot(37), Some(crate::inventory::Stack::new(10,5)));
        assert_eq!(loaded.ender[4], Some(crate::inventory::Stack::new(1,7)));
        assert_eq!(loaded.vitals.experience_total,42);
        assert!(loaded.inventory.cursor().is_none());
        assert_eq!(loaded.effects, SavedEffects::default());
        let mut old = include_bytes!("../testdata/playerdata/main-parrot-plugin.bin").as_slice();
        let expected = crate::mob::Mob::read_with_legacy_plugin_tail(&mut old,true).unwrap();
        assert!(old.is_empty());
        let mut tail = loaded.shoulders[0].as_ref().unwrap().as_slice();
        let mob = crate::mob::Mob::read(&mut tail).unwrap();
        assert!(tail.is_empty());
        assert_eq!(mob.uuid,[71;16]); assert_eq!(mob.name.as_deref(),Some("Frozen Parrot"));
        assert_eq!(mob.tame.owner,Some([72;16])); assert!(mob.tame.ordered_sit);
        assert_eq!(mob.small.variant,3); assert!(mob.silent);
        assert_eq!(mob.plugin_attributes,expected.plugin_attributes);
        assert_eq!(mob.vitals.max_health,40.0);
        assert_eq!(mob.age,-123);
    }

    #[test]
    fn explicit_main_player_hives_in_inventory_and_ender_normalize_before_validation() {
        use crate::stackdata::main_import::tests::{raw_stack, assert_stack};
        let hive = raw_stack();
        let mut inventory = Inventory::new(); inventory.set(36,Some(hive));
        let mut source = MAIN10[..44].to_vec();
        source.extend(inventory.to_bytes_with_legacy_metadata(true));
        // Frozen main10: исходный inventory44..64; измерение начинается в64.
        let tail = &MAIN10[64..MAIN10.len()-13-4];
        let (before_shoulders, shoulder_len) = tail.split_at(tail.len()-4);
        let shoulder_len = u32::from_be_bytes(shoulder_len.try_into().unwrap()) as usize;
        let (before_shoulders, shoulders) = before_shoulders.split_at(before_shoulders.len()-shoulder_len);
        let (before_ender, ender_len) = before_shoulders.split_at(before_shoulders.len()-4);
        let ender_len = u32::from_be_bytes(ender_len.try_into().unwrap()) as usize;
        source.extend(&before_ender[..before_ender.len()-ender_len]);
        let mut ender = empty_ender(); ender[4]=Some(hive);
        write_ender_with_legacy_metadata(&ender,&mut source,true);
        source.extend(shoulders); source.extend((shoulder_len as u32).to_be_bytes());
        source.extend(&MAIN10[MAIN10.len()-13-4..]);
        let converted = convert_main_playerdata(&source,catalog()).unwrap();
        let actual = parse_with_catalog(&converted,Some(catalog())).unwrap();
        assert_stack(actual.inventory.slot(36).unwrap()); assert_stack(actual.ender[4].unwrap());
        validate_player(&actual,catalog()).unwrap();
        let mut damaged=source.clone();
        let at=damaged.windows(crate::stackdata::main_import::tests::STACK.len()).position(|w|w==crate::stackdata::main_import::tests::STACK).unwrap();
        damaged[at+17]=b'!';
        assert!(convert_main_playerdata(&damaged,catalog()).is_err());
    }

    #[test]
    fn actual_main_plugin_only_writer_bug_is_rejected_without_guessing_payload() {
        let bytes=include_bytes!("../testdata/playerdata/main10-plugin-only-writer-bug.mcrw");
        assert_eq!(convert_main_playerdata(bytes,catalog()),Err(LoadError::InvalidData));
    }

    #[test]
    fn explicit_main_import_rejects_wrong_context_truncation_and_corruption() {
        assert!(convert_main_playerdata(MAIN10,Catalog::new(Profile::Preview26_3)).is_err());
        for fixture in [MAIN10,PLUGIN10] {
            for end in 0..fixture.len() { assert!(convert_main_playerdata(&fixture[..end],catalog()).is_err(), "обрезка{end}"); }
            let mut trailing=fixture.to_vec();trailing.push(0);assert!(convert_main_playerdata(&trailing,catalog()).is_err());
            let mut invalid=fixture.to_vec();invalid[4..8].copy_from_slice(&13u32.to_be_bytes());
            assert_eq!(convert_main_playerdata(&invalid,catalog()),Err(LoadError::UnsupportedLayout(13)));
        }
        let mut invalid=MAIN10.to_vec();let at=invalid.len()-13;invalid[at]=2;
        assert!(convert_main_playerdata(&invalid,catalog()).is_err());
        let ours=encode(&parse(super::incompatible_tests::RELEASED_V9).unwrap()).unwrap();
        assert!(convert_main_playerdata(&ours,catalog()).is_err());
    }
}
