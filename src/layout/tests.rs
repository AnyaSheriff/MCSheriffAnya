use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("mcsa-layout-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn fresh_server_creates_one_properties_file_next_to_the_binary() {
    let dir = Scratch::new();
    let fresh = Server::detect(&dir.0).unwrap();
    assert_eq!(fresh.properties, "server.properties");
    assert_eq!(fresh.preferred, Directories::Dimensions);
    assert_eq!(fresh.world, Path::new("world"));
    assert!(fs::read_dir(&dir.0).unwrap().next().is_none());
    let path = dir.0.join(fresh.properties);
    crate::config::server_properties::load_server_properties(path.to_str().unwrap()).unwrap();
    assert!(fs::read_to_string(path).unwrap().lines().any(|line| line == "level-name=world"));
    assert!(!dir.0.join(LEGACY_PROPERTIES).exists());
    assert_eq!(Server::detect(&dir.0).unwrap().world, fresh.world);
}

#[test]
fn legacy_config_keeps_previous_world_even_with_a_panel_template() {
    let dir = Scratch::new();
    fs::create_dir(dir.0.join("config")).unwrap();
    let old = dir.0.join(LEGACY_PROPERTIES);
    fs::write(&old, "level-name=Ignored\n").unwrap();
    let server = Server::detect(&dir.0).unwrap();
    assert_eq!(server.properties, LEGACY_PROPERTIES);
    assert_eq!(server.world, Path::new("world"));
    assert_eq!(server.preferred, Directories::Legacy);
    fs::write(dir.0.join(PROPERTIES), "level-name=Новый мир\n").unwrap();
    let panel = Server::detect(&dir.0).unwrap();
    assert_eq!(panel.properties, LEGACY_PROPERTIES);
    assert_eq!(panel.world, Path::new("world"));
    assert_eq!(fs::read_to_string(dir.0.join(PROPERTIES)).unwrap(), "level-name=Новый мир\n");
    assert_eq!(fs::read_to_string(old).unwrap(), "level-name=Ignored\n");
}

#[test]
fn standalone_names_are_single_portable_components() {
    let dir = Scratch::new();
    let props = dir.0.join(PROPERTIES);
    fs::write(&props, "level-name = Измерение №1\n").unwrap();
    assert_eq!(Server::detect(&dir.0).unwrap().world, Path::new("Измерение №1"));
    for name in ["/var", "..", "a/b", r"a\b", "C:test", "COM2", "con.txt", "Nul", "server.jar",
                 "admin.", "a*b", "logs", "Ops.json", ".mcsa-world.lock", "PLUGINS", "config",
                 "mcsa-guard", "ViaProxy", "auth.db.tmp", "ops.json.tmp", "ops.json.broken",
                 "usercache.json.new", "whitelist.json.tmp", "banned-ips.json.tmp", "banned-players.json.tmp"] {
        fs::write(&props, format!("level-name={name}\n")).unwrap();
        assert!(Server::detect(&dir.0).is_err(), "{name}");
    }
}

#[test]
fn alternate_entity_tick_player_score_and_region_data_all_stop_startup() {
    for (layout, samples) in [
        (Directories::Dimensions, ["playerdata/test.mcrw", "ticks.dat", "region/r.0.0.mcs", "maps.json",
            "data/scoreboard.dat", "dropped-items.mcri", "dimensions/minecraft/the_nether/level.dat"]),
        (Directories::Legacy, ["players/data/test.mcrw", "dimensions/minecraft/the_end/data/minecraft/ticks.dat",
            "dimensions/minecraft/overworld/region/r.0.0.mcs", "data/minecraft/maps.json",
            "data/minecraft/scoreboard.dat", "dimensions/minecraft/the_nether/entities/dropped-items.mcri",
            "dimensions/minecraft/the_end/data/minecraft/level.dat"]),
    ] {
        let dir = Scratch::new();
        for sample in samples {
            let path = dir.0.join(sample);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "original").unwrap();
            let error = layout.check(&dir.0, &Dimension::ALL).unwrap_err();
            assert!(error.to_string().contains("другой раскладки"), "{sample} {error}");
            assert_eq!(fs::read_to_string(&path).unwrap(), "original");
            fs::remove_file(path).unwrap();
            layout.check(&dir.0, &Dimension::ALL).unwrap();
        }
    }
}

#[cfg(unix)]
#[test]
fn dangling_configuration_and_redirected_storage_are_not_followed() {
    use std::os::unix::fs::symlink;
    let dir = Scratch::new();
    let target = Scratch::new();
    let props = dir.0.join(PROPERTIES);
    symlink(target.0.join("missing"), &props).unwrap();
    assert!(Server::detect(&dir.0).is_err());
    fs::remove_file(props).unwrap();
    for sample in ["players", "dimensions/minecraft", "datapacks", "data/minecraft",
                   "dimensions/minecraft/the_end/entities", "dimensions/minecraft/the_nether/data/minecraft/level.dat"] {
        let path = dir.0.join(sample);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(&target.0, &path).unwrap();
        assert!(Directories::Dimensions.check(&dir.0, &Dimension::ALL).is_err(), "{sample}");
        fs::remove_file(path).unwrap();
    }
    assert!(fs::read_dir(&target.0).unwrap().next().is_none());
}

#[test]
fn pending_files_must_be_regular_but_stale_files_are_allowed() {
    for layout in [Directories::Legacy, Directories::Dimensions] {
        let dir = Scratch::new();
        let storage = layout.storage(&dir.0, Dimension::Nether);
        let fresh = storage.data.join("ticks.dat_new");
        fs::create_dir_all(&fresh).unwrap();
        // Отключённый Незер не открывается и не меняется.
        layout.check(&dir.0, &[Dimension::Overworld]).unwrap();
        assert!(layout.check(&dir.0, &Dimension::ALL).is_err());
        fs::remove_dir(&fresh).unwrap();
        fs::write(&fresh, "partial").unwrap();
        layout.check(&dir.0, &Dimension::ALL).unwrap();
        assert_eq!(fs::read(&fresh).unwrap(), b"partial");
    }
}

#[cfg(unix)]
#[test]
fn player_files_cannot_follow_valid_or_dangling_links_in_either_layout() {
    use std::os::unix::fs::symlink;
    let outside = Scratch::new();
    let preserved = outside.0.join("keep");
    let absent = outside.0.join("absent");
    fs::write(&preserved, b"preserve").unwrap();
    for layout in [Directories::Legacy, Directories::Dimensions] {
        let dir = Scratch::new();
        for path in [
            layout.players(&dir.0).join("00000000000000000000000000000000.mcrw"),
            dir.0.join("players/advancements/00000000-0000-0000-0000-000000000000.json"),
            dir.0.join("players/stats/00000000-0000-0000-0000-000000000000.json"),
            dir.0.join("players/recipes/00000000-0000-0000-0000-000000000000.json"),
        ] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            for target in [&preserved, &absent] {
                symlink(target, &path).unwrap();
                let error = layout.check(&dir.0, &Dimension::ALL).unwrap_err();
                assert!(error.to_string().contains(&path.display().to_string()), "{error}");
                fs::remove_file(&path).unwrap();
            }
            assert!(!absent.exists());
            assert_eq!(fs::read(&preserved).unwrap(), b"preserve");
            layout.check(&dir.0, &Dimension::ALL).unwrap();
        }
    }
}

#[cfg(any(unix, windows))]
#[test]
fn redirected_writes_are_rejected_before_startup_in_both_layouts() {
    let outside = Scratch::new();
    let target = outside.0.join("keep");
    fs::write(&target, b"preserve").unwrap();
    for layout in [Directories::Legacy, Directories::Dimensions] {
        let dir = Scratch::new();
        let mut files = vec![
            layout.maps(&dir.0).join("maps.json.new"),
            layout.scoreboard(&dir.0).join("scoreboard.dat_new"),
            dir.0.join("data/datapacks.json"),
            layout.players(&dir.0).join("00000000000000000000000000000000.tmp"),
            dir.0.join("players/advancements/00000000-0000-0000-0000-000000000000.json.tmp"),
            dir.0.join("players/stats/00000000-0000-0000-0000-000000000000.json.tmp"),
            dir.0.join("players/recipes/00000000-0000-0000-0000-000000000000.json.tmp"),
        ];
        for dimension in Dimension::ALL {
            let storage = layout.storage(&dir.0, dimension);
            files.extend([
                storage.session.join("session.lock"),
                storage.level.join("level.dat_new"),
                storage.data.join("ticks.dat_new"),
                storage.data.join("portals.dat_new"),
                storage.terrain.join("region/r.0.0.mcs"),
                storage.terrain.join("region/r.-1.2.mcs.tmp"),
            ]);
        }
        for path in files {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let rejected = |prefix: &str, suffix: &str| {
                let err = layout.check(&dir.0, &Dimension::ALL).unwrap_err();
                assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
                // На Windows read_dir добавляет обратную косую черту перед именем
                // файла, даже если исходный путь содержал прямые разделители.
                let message = err.to_string();
                let reported = message.strip_prefix(prefix).and_then(|s| s.strip_suffix(suffix))
                    .unwrap_or_else(|| panic!("{err}"));
                assert_eq!(Path::new(reported), path.as_path(), "{err}");
                assert_eq!(fs::read(&target).unwrap(), b"preserve");
                fs::remove_file(&path).unwrap();
            };
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&target, &path).unwrap();
                rejected("ожидался обычный файл ", "");
            }
            fs::hard_link(&target, &path).unwrap();
            rejected("у файла ", " несколько жёстких ссылок");
        }
        layout.check(&dir.0, &Dimension::ALL).unwrap();
    }
}
