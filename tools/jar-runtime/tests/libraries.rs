//! Отдельная библиотека в mods/. Пробы сами собраны Gradle, без сторонних JAR.
use std::path::PathBuf;
use std::sync::Arc;

use mcsa_jar::{Action, FabricPhase, FabricStartup, Kind, Libraries, Plugin, inspect_with_libraries};

const EXPECTED: &str = "library proof/score_library/true/152489351/Mira-de7cf1da";

fn bytes(name: &str) -> Vec<u8> {
    let dir = std::env::var_os("MCSA_LIBRARY_PROBES").expect("задайте MCSA_LIBRARY_PROBES");
    std::fs::read(PathBuf::from(dir).join(format!("{name}.jar"))).unwrap()
}

fn catalog() -> Libraries {
    let mut libs = Libraries::default();
    let item = libs.register(bytes("library")).unwrap().unwrap();
    assert_eq!(item.ids().collect::<Vec<_>>(), ["score_library", "legacy_score"]);
    assert_eq!(item.version(), "1.2.3");
    assert!(libs.register(bytes("library")).is_err());
    assert_eq!(libs.containers().count(), 1);
    libs
}

#[test]
#[ignore = "Gradle libraryProbes"]
fn declared_library_only_translates_reachable_methods_before_starting() {
    let mut libs = catalog();
    let consumer = bytes("consumer");
    assert!(libs.register(consumer.clone()).unwrap().is_none());
    assert!(FabricStartup::translate(&consumer).err().unwrap().contains("score_library"));
    assert!(FabricStartup::translate_with_libraries(&bytes("library"), &libs).is_err());
    let info = inspect_with_libraries(Kind::Fabric, &consumer, &libs).unwrap();
    assert_eq!(info.name, "score_consumer");
    let mut translated = FabricStartup::translate_with_libraries(&consumer, &libs).unwrap();
    let peers: Arc<[_]> = [translated.container().clone()].into();
    drop(libs);
    drop(consumer);
    for phase in FabricPhase::BEFORE_WORLD {
        let messages = translated.advance(phase, peers.clone()).unwrap();
        if phase == FabricPhase::Server { assert_eq!(messages, [EXPECTED]); }
        else { assert!(messages.is_empty()); }
    }
    let (mut plugin, out) = translated.finish(peers.clone()).unwrap();
    assert!(out.actions.is_empty());
    plugin.update_mods(peers).unwrap();
    // В моде нет прямого вызова этого метода. Его вызывает сервер через интерфейс.
    assert_eq!(plugin.tick(1).unwrap().actions,
               [Action::Log("library tick".into())]);
    assert!(plugin.tick(2).unwrap().actions.is_empty());
    plugin.stop().unwrap();
}

#[test]
#[ignore = "Gradle libraryProbes"]
fn unsupported_library_call_fails_before_initialization() {
    let libs = catalog();
    let bad = bytes("negative/consumer");
    let reason = FabricStartup::translate_with_libraries(&bad, &libs).err().unwrap();
    assert!(reason.contains("System.currentTimeMillis"), "{reason}");
    assert!(Plugin::load_with_libraries(Kind::Fabric, &bad, 0, 0, &[], &libs).is_err());
    let (mut original, first) = Plugin::load_with_libraries(Kind::Fabric, &bytes("consumer"), 0, 0, &[], &libs).unwrap();
    let (mut other, second) = Plugin::load_with_libraries(Kind::Fabric, &bytes("consumer"), 0, 0, &[], &libs).unwrap();
    assert_eq!(first.actions, [Action::Log(EXPECTED.into())]);
    assert_eq!(first.actions, second.actions);
    // Вторая копия библиотеки должна иметь собственный статический флаг.
    for instance in [&mut original, &mut other] {
        assert_eq!(instance.tick(1).unwrap().actions, [Action::Log("library tick".into())]);
        assert!(instance.tick(2).unwrap().actions.is_empty());
    }
}
