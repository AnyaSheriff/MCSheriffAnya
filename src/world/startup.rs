//! Проверка профиля до создания мира и сетевых слушателей.
//!
//! Внешний замок не заменяет session.lock измерений и не разрешает снимок
//! работающего мира: прежние сборки об этом замке не знают.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use super::profile::{self, StartupCheck};

pub(super) mod storage_receipt;

/// Живёт до завершения runtime. Файл замка намеренно не удаляется при Drop:
/// удаление занятого inode позволило бы другому процессу создать новый замок.
pub(crate) struct StartupGuard {
    pub(crate) directories: crate::layout::Directories,
    lock: Option<File>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    world: PathBuf,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    identity: Option<(u64, u64)>,
    pub(crate) check: StartupCheck,
}

impl StartupGuard {
    pub(crate) fn has_exclusive_lock(&self) -> bool { self.lock.is_some() }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(crate) fn world_path(&self) -> &Path { &self.world }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(crate) fn world_identity(&self) -> Option<(u64, u64)> { self.identity }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(crate) fn snapshot_lock(&self) -> Option<&File> { self.lock.as_ref() }
}

impl Drop for StartupGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(lock) = &self.lock {
            let _ = lock.unlock();
        }
        #[cfg(unix)]
        if let Some(lock) = &self.lock {
            use std::os::fd::AsRawFd;
            // Потомок между fork и exec может ещё держать тот же open description.
            // Освобождаем замок при завершении guard, не дожидаясь закрытия копии.
            // SAFETY: guard по-прежнему владеет действующим дескриптором.
            unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_UN); }
        }
    }
}

pub(crate) fn world_path(world: &Path) -> io::Result<PathBuf> {
    let name = world.file_name().ok_or_else(|| io::Error::new(
        io::ErrorKind::InvalidInput, "путь мира должен содержать имя каталога",
    ))?;
    let parent = world.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let path = parent.canonicalize()?.join(name);
    // У одного каталога Windows могут быть длинное имя и короткое 8.3.
    // Проверяем сам каталог до раскрытия имени, чтобы не пройти по junction.
    // У нового мира до создания есть только имя, переданное при запуске.
    #[cfg(windows)]
    if check_directory(&path)? {
        let long = path.canonicalize()?;
        if long.parent() != path.parent() || !check_directory(&path)? {
            return Err(io::Error::other("путь мира изменился при проверке"));
        }
        return Ok(long);
    }
    Ok(path)
}

fn check_directory(world: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(world) {
        Ok(metadata) if metadata.file_type().is_dir() && !is_reparse_point(&metadata) => Ok(true),
        Ok(_) => Err(io::Error::new(io::ErrorKind::InvalidInput,
            format!("мир {} должен быть обычным каталогом, не ссылкой", world.display()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn check_locked_directory(_requested: &Path, world: &Path) -> io::Result<()> {
    check_directory(world)?;
    // Пока брали замок или создавали мир, исходное имя могло стать
    // коротким именем другого каталога или самого файла замка.
    #[cfg(windows)]
    if world_path(_requested)? != world {
        return Err(io::Error::other("имя папки мира изменилось во время запуска"));
    }
    Ok(())
}

#[cfg(unix)]
fn lock_world(world: &Path) -> io::Result<Option<File>> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;

    let mut name = std::ffi::OsString::from(".mcsa-");
    name.push(world.file_name().expect("проверенное имя мира"));
    name.push(".lock");
    let path = world.with_file_name(name);
    let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput,
            format!("замок мира {} должен быть обычным файлом", path.display())));
    }
    // SAFETY: file владеет действующим дескриптором и хранится в StartupGuard.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::WouldBlock {
            return Err(io::Error::new(io::ErrorKind::WouldBlock,
                format!("папка мира {} уже занята другим процессом", world.display())));
        }
        return Err(error);
    }
    Ok(Some(file))
}

// Windows junction и другие reparse points тоже не являются обычным путём мира.
pub(crate) fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[cfg(not(windows))]
    { let _ = metadata; false }
}

#[cfg(windows)]
fn lock_world(world: &Path) -> io::Result<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;

    let mut name = std::ffi::OsString::from(".mcsa-");
    name.push(world.file_name().expect("проверенное имя мира"));
    name.push(".lock");
    let path = world.with_file_name(name);
    // OPEN_REPARSE_POINT: проверяем сам объект, а не цель ссылки.
    // Без FILE_SHARE_DELETE занятый файл нельзя удалить/переименовать и подменить.
    let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .share_mode(0x1 | 0x2).custom_flags(0x0020_0000).open(&path)?;
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() || is_reparse_point(&metadata) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput,
            format!("замок мира {} должен быть обычным файлом", path.display())));
    }
    // std использует исключительный LockFileEx без ожидания, не просто открытый файл.
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(io::Error::new(io::ErrorKind::WouldBlock,
            format!("папка мира {} уже занята другим процессом", world.display()))),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(not(any(unix, windows)))]
fn lock_world(_world: &Path) -> io::Result<Option<File>> { Ok(None) }

fn sync_created_world_directory(world: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    { File::open(world)?.sync_all() }
    #[cfg(windows)]
    {
        // Windows File::open не открывает каталоги. sync_all файла манифеста выше
        // обязателен; Unix-гарантию fsync каталога здесь не обещаем. Переносы и
        // снимки по-прежнему доступны только на Linux.
        let _ = world;
        Ok(())
    }
}

/// Не создаёт world и не маркирует неизвестные сохранения. Единственное
/// изменение до World::open — допуск новых раскладок после полной копии.
/// Неопознанный непустой мир получает только storage receipt, не игровой профиль.
/// На остальных платформах этот перенос явно не поддержан.
pub(crate) fn prepare(world: &Path) -> io::Result<StartupGuard> {
    prepare_with_upgrade(world, |guard, manifest| {
        super::snapshot::create_storage_upgrade(guard, manifest).map(|_| ()).map_err(io::Error::other)
    })
}

/// Новый профиль допускается только для пустого мира или совпавшего манифеста.
/// Неопознанный мир и переходы не перемаркируются настройкой сервера.
pub(crate) fn prepare_for_version(world: &Path, version: mcsa_protocol::JavaVersion) -> io::Result<StartupGuard> {
    prepare_with_directories(world, version, crate::layout::Directories::Dimensions)
}

pub(crate) fn prepare_with_directories(requested: &Path, version: mcsa_protocol::JavaVersion,
    preferred: crate::layout::Directories) -> io::Result<StartupGuard> {
    if version == mcsa_protocol::JavaVersion::V26_1_2 { return prepare(requested); }
    if version != mcsa_protocol::JavaVersion::V26_3 {
        return Err(profile_error(profile::Error::UnsupportedProfile(version.name().into())));
    }
    let world = world_path(requested)?;
    check_directory(&world)?;
    let lock = lock_world(&world)?;
    if lock.is_none() { return Err(io::Error::new(io::ErrorKind::Unsupported, "профиль26.3 требует исключительного замка мира")); }
    check_locked_directory(requested, &world)?;
    #[cfg(target_os = "linux")]
    super::migration::recover(&world)?;
    let target = profile::storage_profile(version.name()).map_err(profile_error)?;
    let mut pending = false;
    let manifest = match profile::read_manifest(&world).map_err(profile_error)? {
        Some(manifest) => {
            let plan = profile::plan_transition(Some(&manifest), version.name(), std::slice::from_ref(&target)).map_err(profile_error)?;
            pending = match plan.kind {
                profile::TransitionKind::NoChange => false,
                profile::TransitionKind::StorageUpgrade => true,
                _ => return Err(profile_error(profile::Error::TransitionRequired)),
            };
            manifest
        }
        None => {
            if nonempty_world(&world)? { return Err(profile_error(profile::Error::UnknownSource)); }
            fs::create_dir_all(&world)?;
            #[cfg(windows)]
            check_locked_directory(requested, &world)?;
            let manifest = profile::Manifest {
                directories: preferred,
                schema: profile::MANIFEST_SCHEMA, save_format: target.save_format,
                registry_id: target.registry_id.clone(), gameplay_version: target.gameplay_version.clone(),
                // Нули обозначают новый мир, исходного снимка для него нет.
                snapshot_id: "00000000000000000000000000000000".into(),
            };
            use std::io::Write;
            let mut file = fs::OpenOptions::new().write(true).create_new(true).open(world.join(profile::MANIFEST_NAME))?;
            file.write_all(&serde_json::to_vec(&manifest).map_err(io::Error::other)?)?;
            file.sync_all()?;
            sync_created_world_directory(&world)?;
            manifest
        }
    };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let identity = {
        use std::os::unix::fs::MetadataExt;
        let metadata = fs::metadata(&world)?;
        Some((metadata.dev(), metadata.ino()))
    };
    let mut guard = StartupGuard { lock, directories: manifest.directories,
        #[cfg(any(target_os = "linux", target_os = "android"))] world: world.clone(),
        #[cfg(any(target_os = "linux", target_os = "android"))] identity,
        check: if pending {
            StartupCheck::StorageUpgradePending { snapshot_id: manifest.snapshot_id.clone() }
        } else { StartupCheck::ManifestMatches { snapshot_id: manifest.snapshot_id.clone() } } };
    if pending {
        // Прежние версии сохраняли игроков только в playerdata. Не допускаем
        // миграцию с противоречивым описанием мира или двумя наборами данных.
        if !guard.directories.is_legacy() {
            return Err(profile_error(profile::Error::InvalidField("directories")));
        }
        guard.directories.check(&world, &crate::dimension::Dimension::ALL)?;
        super::snapshot::create_storage_upgrade(&guard, &manifest).map_err(io::Error::other)?;
        let updated = profile::read_manifest(&world).map_err(profile_error)?.ok_or_else(|| profile_error(profile::Error::UnknownSource))?;
        let plan = profile::plan_transition(Some(&updated), version.name(), &[target]).map_err(profile_error)?;
        if plan.requires_migration() { return Err(profile_error(profile::Error::TransitionRequired)); }
        guard.check = StartupCheck::ManifestMatches { snapshot_id: updated.snapshot_id };
    }
    Ok(guard)
}

fn prepare_with_upgrade(requested: &Path,
    upgrade: impl FnOnce(&StartupGuard, &profile::Manifest) -> io::Result<()>,
) -> io::Result<StartupGuard> {
    let world = world_path(requested)?;
    check_directory(&world)?;
    let lock = lock_world(&world)?;
    #[cfg(target_os = "linux")]
    super::migration::recover(&world)?;
    check_locked_directory(requested, &world)?;
    let manifest = profile::read_manifest(&world).map_err(profile_error)?;
    let receipt = storage_receipt::read(&world)?;
    let unidentified_backup = manifest.is_none() && receipt.is_none() && nonempty_world(&world)?;
    let current = profile::current_profile();
    let pending = if let Some(manifest) = &manifest {
        let plan = profile::plan_transition(Some(manifest), &current.gameplay_version, std::slice::from_ref(&current))
            .map_err(profile_error)?;
        match plan.kind {
            profile::TransitionKind::NoChange => false,
            profile::TransitionKind::StorageUpgrade => true,
            _ => return Err(profile_error(profile::Error::TransitionRequired)),
        }
    } else { false };
    let check = if pending {
        StartupCheck::StorageUpgradePending { snapshot_id: manifest.as_ref().expect("известный исходный профиль").snapshot_id.clone() }
    } else { profile::check_current_world(&world).map_err(profile_error)? };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let identity = {
        use std::os::unix::fs::MetadataExt;
        match fs::symlink_metadata(&world) {
            Ok(metadata) if metadata.is_dir() => Some((metadata.dev(), metadata.ino())),
            Ok(_) => return Err(io::Error::new(io::ErrorKind::InvalidInput, "путь мира изменился во время запуска")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        }
    };
    let mut guard = StartupGuard { lock, directories: Default::default(),
        #[cfg(any(target_os = "linux", target_os = "android"))] world: world.clone(),
        #[cfg(any(target_os = "linux", target_os = "android"))] identity,
        check };
    if pending {
        upgrade(&guard, manifest.as_ref().expect("известный исходный профиль"))?;
        guard.check = profile::check_current_world(&world).map_err(profile_error)?;
    } else if manifest.is_none() && receipt.as_ref().is_some_and(storage_receipt::Receipt::needs_upgrade) {
        super::snapshot::upgrade_unidentified_storage_receipt(&guard, receipt.as_ref().expect("проверенный receipt"))
            .map_err(io::Error::other)?;
    } else if unidentified_backup {
        super::snapshot::create_unidentified_storage_receipt(&guard).map_err(io::Error::other)?;
        // Раскладка записи известна, игровой профиль по-прежнему НЕ установлен.
        guard.check = profile::check_current_world(&world).map_err(profile_error)?;
    }
    Ok(guard)
}

fn nonempty_world(world: &Path) -> io::Result<bool> {
    match fs::read_dir(world) {
        Ok(mut entries) => entries.next().transpose().map(|entry| entry.is_some()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn profile_error(error: profile::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("запуск мира остановлен: {error}"))
}

#[cfg(test)]
mod tests;

#[cfg(target_os = "linux")]
pub(super) fn lock_for_upgrade(path: &Path) -> io::Result<StartupGuard> {
    use std::os::unix::fs::MetadataExt;
    let world=world_path(path)?;check_directory(&world)?;
    let lock=lock_world(&world)?;
    if lock.is_none(){return Err(io::Error::other("нет исключительного замка"));}
    super::migration::recover(&world)?;
    let meta=fs::metadata(&world)?;
    Ok(StartupGuard{lock,directories:Default::default(),identity:Some((meta.dev(),meta.ino())),world,check:StartupCheck::LegacyUnidentified})
}
