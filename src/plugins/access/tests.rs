use super::Access;
use crate::config::mcsheriffanya::Settings;
use mcsa_jar::GuestIo;
use std::fs;
use std::path::PathBuf;

struct Server(PathBuf);

impl Server {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let base = std::env::temp_dir().join(format!("mcsa-access-{}-{nonce}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let result = Self(base);
        for name in ["shared", "private", "shared-old", "other"] {
            fs::create_dir(result.0.join(name)).unwrap();
            fs::write(result.0.join(name).join("seed.txt"), name).unwrap();
        }
        result
    }

    fn settings(&self, content: &str) -> Settings {
        let config = self.0.join("mcsa.properties");
        fs::write(&config, content).unwrap();
        Settings::load(&config)
    }

    fn access(&self) -> Access {
        let settings = self.settings("plugin-folders-full=probe:shared|alias=other\n");
        Access::open(&self.0, &settings.plugin_access, "fabric", "probe").unwrap()
    }
}
impl Drop for Server {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

#[test]
fn old_storage_keeps_its_names_and_network_is_independent() {
    let closed = Access::default();
    assert_eq!(closed.shared("@shared/seed.txt"), None);
    assert!(closed.read_text("shared/seed.txt").is_err());
    let server = Server::new();
    let access = server.access();
    assert!(access.request("GET", "http://127.0.0.1/", "").is_err());
    assert_eq!(access.shared("seed.txt"), None);
    assert_eq!(access.shared("@shared/seed.txt"), Some("shared/seed.txt"));
    assert_eq!(access.read_text("alias/seed.txt").unwrap(), "other");
    assert!(access.read_text("other/seed.txt").is_err());
    assert!(access.wasi().is_ok());
}

#[test]
fn grant_allows_file_lifecycle_but_never_the_root_or_a_neighbour() {
    let server = Server::new();
    let access = server.access();
    assert!(access.is_directory("shared").unwrap());
    assert!(access.exists("shared").unwrap());
    assert!(!access.exists("shared/missing").unwrap());
    access.create_dirs("shared/путь/.cache").unwrap();
    let file = "shared/путь/.cache/имя";
    access.write_text(file, "проверка").unwrap();
    assert_eq!(access.read_text(file).unwrap(), "проверка");
    assert!(!access.is_directory(file).unwrap());
    assert!(access.storage_write(file, b"overwrite", false).is_err());
    assert_eq!(access.read_text(file).unwrap(), "проверка");
    access.storage_move(&format!("@{file}"), "@alias/sub/data", &server.0).unwrap();
    assert!(!access.exists(file).unwrap());
    assert_eq!(access.storage_read("alias/sub/data").unwrap().unwrap(), "проверка".as_bytes());
    assert!(access.storage_delete("alias/sub/data").unwrap());
    assert!(!access.storage_delete("alias/sub/data").unwrap());
    assert!(access.delete("shared/путь/.cache").unwrap());
    assert!(access.delete("shared/путь").unwrap());
    for name in ["", ".", "shared", "shared/.", "shared-old/seed.txt", "shared/../private/seed.txt",
                 "private/seed.txt", "/private/seed.txt", "../shared/seed.txt", "shared/more/../../private",
                 "shared/seed.txt:stream", "shared/seed.txt\0", "//shared/seed.txt"] {
        assert!(access.write_text(name, "fail").is_err(), "{name}");
        assert!(access.delete(name).is_err(), "{name}");
    }
    assert!(server.0.join("shared").is_dir());
    assert_eq!(fs::read_to_string(server.0.join("private/seed.txt")).unwrap(), "private");
}

#[test]
fn moving_between_storage_names_never_deletes_the_same_file() {
    let server = Server::new();
    let access = server.access();
    let data = server.0.join("shared");
    for (from, to) in [("@shared/seed.txt", "seed.txt"), ("seed.txt", "@shared/seed.txt")] {
        // Некоторые ОС отклоняют переименование файла в себя.
        let _ = access.storage_move(from, to, &data);
        assert_eq!(fs::read(data.join("seed.txt")).unwrap(), b"shared");
    }
    access.storage_move("seed.txt", "@alias/dir/name", &data).unwrap();
    assert!(!data.join("seed.txt").exists());
    access.storage_move("@alias/dir/name", "updated/value", &data).unwrap();
    assert_eq!(fs::read(data.join("updated/value")).unwrap(), b"shared");
    assert!(access.storage_move("updated", "@alias/moved", &data).is_err());
    assert!(access.storage_move("updated/value", "@alias/../bad", &data).is_err());
    assert!(access.storage_move("@alias/seed.txt", "../bad", &data).is_err());
}

#[test]
fn missing_roots_are_not_created_and_io_limits_are_independent() {
    let server = Server::new();
    let settings = server.settings("plugin-folders-full=*:unknown\n");
    assert!(Access::open(&server.0, &settings.plugin_access, "bukkit", "test").is_err());
    assert!(!server.0.join("unknown").exists());
    let access = server.access();
    let name = "shared/subdir/blob";
    assert!(access.write_text(name,"missing parent").is_err());
    access.storage_write(name,&[b'x';4097],true).unwrap();
    assert!(access.read_text(name).is_err());
    assert_eq!(access.storage_read(name).unwrap().unwrap().len(),4097);
    assert_eq!(access.storage_read("shared/nothing").unwrap(),None);
}

#[cfg(unix)]
#[test]
fn directory_handles_and_links_do_not_expand_grants() {
    use std::os::unix::fs::symlink;
    let server = Server::new();
    let root = &server.0;
    let access = server.access();
    symlink("../private", root.join("shared/outside")).unwrap();
    symlink("../private/seed.txt", root.join("shared/link.txt")).unwrap();
    for path in ["shared/outside/seed.txt", "shared/link.txt"] {
        assert!(access.read_text(path).is_err());
        assert!(access.write_text(path, "fail").is_err());
    }
    assert!(access.storage_move("@shared/seed.txt", "@shared/outside/bad", &server.0).is_err());
    assert!(access.delete("shared/outside/seed.txt").is_err());
    assert!(access.create_dirs("shared/outside/dir").is_err());
    fs::rename(root.join("shared"),root.join("renamed")).unwrap();
    symlink("private",root.join("shared")).unwrap();
    assert_eq!(access.read_text("shared/seed.txt").unwrap(),"shared");
    let original = access.roots["shared"].wasi_path();
    assert_eq!(fs::read_to_string(original.join("seed.txt")).unwrap(), "shared");
    assert!(access.wasi().is_ok());
    assert_eq!(fs::read_to_string(root.join("private/seed.txt")).unwrap(),"private");
    let settings = server.settings("plugin-folders-full=*:shared\n");
    assert!(Access::open(root,&settings.plugin_access,"plugin","test").is_err());
}
