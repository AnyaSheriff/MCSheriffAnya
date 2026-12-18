//! Локальный журнал не зависит от настройки отправки отчётов.
use std::fs::{self, File};
use std::io::{self, Write};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

static LOG: OnceLock<Mutex<Option<File>>> = OnceLock::new();

pub(crate) fn start(dir: &Path) -> io::Result<()> {
    LOG.set(Mutex::new(Some(open(dir)?))).map_err(|_| io::Error::other("журнал уже открыт"))
}

fn private_file(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // В Windows LockFileEx запретил бы читать работающий журнал. Разрешаем
    // читателей, но не вторую запись, удаление или замену открытого файла.
    #[cfg(windows)]
    options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    options.open(path)
}

fn open(dir: &Path) -> io::Result<File> {
    fs::create_dir_all(dir)?;
    let info = dir.symlink_metadata()?;
    if !info.is_dir() || crate::world::startup::is_reparse_point(&info) {
        return Err(io::Error::other("ожидалась обычная папка logs"));
    }
    let path = dir.join("latest.log");
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && !crate::world::startup::is_reparse_point(&meta) => {
            let mut options = File::options();
            options.read(true);
            // На время архивации нужен исключительный доступ. Занятый журнал
            // не откроется даже до первой записи другого процесса.
            #[cfg(windows)]
            options.share_mode(0).custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
            let mut old = options.open(&path)?;
            #[cfg(not(windows))]
            old.try_lock().map_err(io::Error::other)?;
            let meta = old.metadata()?;
            if !meta.is_file() || crate::world::startup::is_reparse_point(&meta) {
                return Err(io::Error::other("ожидался обычный файл latest.log"));
            }
            if meta.len() != 0 {
                let stamp = crate::commands_admin::utc_stamp(meta.modified().unwrap_or_else(|_| SystemTime::now()));
                archive(dir, &stamp[..10], &mut old, meta.len())?;
            }
            drop(old);
            fs::remove_file(&path)?;
        }
        Ok(_) => return Err(io::Error::other("ожидался обычный файл latest.log")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    let file = private_file(&path)?;
    #[cfg(not(windows))]
    file.try_lock().map_err(io::Error::other)?;
    Ok(file)
}

fn archive(dir: &Path, date: &str, old: &mut File, size: u64) -> io::Result<()> {
    for number in 1..=10000 {
        let path = dir.join(format!("{date}-{number}.log.gz"));
        let target = match private_file(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let result = (|| {
            let mut encoder = flate2::write::GzEncoder::new(target, flate2::Compression::fast());
            if io::copy(old, &mut encoder)? != size {
                return Err(io::Error::other("предыдущий журнал изменился при архивации"));
            }
            encoder.finish()?.sync_all()
        })();
        if result.is_err() { let _ = fs::remove_file(path); }
        return result;
    }
    Err(io::Error::other("слишком много архивов журнала за один день"))
}

fn safe_text(text: &str) -> String {
    if text.split_whitespace().any(|token|
        crate::auth::sensitive_command(token.trim_start_matches(['"', '\'', '«', '[', '(', '<']))) {
        return "[команда авторизации скрыта]".into();
    }
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n'|'\t')).collect()
}

pub(super) fn record(level: &str, time: &str, plain: &str) {
    let Some(log) = LOG.get() else { return };
    let Ok(mut log) = log.lock() else { return };
    let Some(file) = log.as_mut() else { return };
    // process::exit после stop не вызывает деструкторы. Пишем без BufWriter.
    let line = format!("[{time}] [Server thread/{level}]: {}\n", safe_text(plain));
    if let Err(e) = file.write_all(line.as_bytes()) {
        *log = None;
        eprintln!("Не удалось записать logs/latest.log ({e})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::Scratch;
    use std::io::Read;

    #[test]
    fn rotation_preserves_previous_bytes_and_respects_the_writer() {
        let dir = Scratch::new();
        let logs = dir.0.join("logs");
        let path = logs.join("latest.log");
        let mut writer = open(&logs).unwrap();
        assert!(open(&logs).is_err());
        assert!(fs::read(&path).unwrap().is_empty());
        #[cfg(windows)]
        {
            assert!(File::options().write(true).open(&path).is_err());
            assert!(fs::rename(&path, logs.join("displaced.log")).is_err());
        }
        let bytes = "старое сообщение\n".as_bytes();
        writer.write_all(&bytes[..4]).unwrap();
        assert!(open(&logs).is_err());
        assert_eq!(fs::read(&path).unwrap(), &bytes[..4]);
        writer.write_all(&bytes[4..]).unwrap();
        writer.sync_all().unwrap();
        assert!(open(&logs).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read_dir(&logs).unwrap().count(), 1);
        drop(writer);
        let stamp = crate::commands_admin::utc_stamp(fs::metadata(&path).unwrap().modified().unwrap());
        let first = logs.join(format!("{}-1.log.gz", &stamp[..10]));
        fs::write(&first, b"old").unwrap();
        drop(open(&logs).unwrap());
        assert!(fs::read(&path).unwrap().is_empty());
        assert_eq!(fs::read(first).unwrap(), b"old");
        let second = logs.join(format!("{}-2.log.gz", &stamp[..10]));
        let mut restored = Vec::new();
        flate2::read::GzDecoder::new(File::open(second).unwrap()).read_to_end(&mut restored).unwrap();
        assert_eq!(restored, bytes);
        drop(open(&logs).unwrap());
        assert_eq!(fs::read_dir(&logs).unwrap().count(), 3);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn login_commands_are_hidden_and_control_codes_are_not_written() {
        for line in ["Tester /login value", "(/register value)", "«/AUTH value»", "changePassword value"] {
            assert_eq!(safe_text(line), "[команда авторизации скрыта]");
        }
        assert_eq!(safe_text("Test\0\tOK\r\n"), "Test\tOK\n");
    }

    #[cfg(unix)]
    #[test]
    fn latest_log_never_follows_a_redirection() {
        let dir = Scratch::new();
        let target = dir.0.join("original");
        fs::write(&target, b"other").unwrap();
        std::os::unix::fs::symlink(&target, dir.0.join("latest.log")).unwrap();
        assert!(open(&dir.0).is_err());
        assert_eq!(fs::read(target).unwrap(), b"other");
    }
}
