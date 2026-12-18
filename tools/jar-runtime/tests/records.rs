//! Потребитель использует запись из отдельного JAR. Эталон выводит на Java
//! тот же класс с той же библиотекой. Нужна сборка Gradle для Java 16–25.
use std::path::PathBuf;
use mcsa_jar::{Action, FabricStartup, Kind, Libraries, Plugin};

fn input() -> (PathBuf, Libraries) {
    let dir = PathBuf::from(std::env::var_os("MCSA_LIBRARY_PROBES").expect("задайте MCSA_LIBRARY_PROBES"));
    let mut libs = Libraries::default();
    let info = libs.register(std::fs::read(dir.join("library.jar")).unwrap()).unwrap().unwrap();
    assert_eq!(info.id(), "score_library");
    (dir.with_file_name("record-probes"), libs)
}

#[test]
#[ignore = "Gradle libraryProbes, Java 16+"]
fn record_uses_the_canonical_constructor_and_real_accessors() {
    let (dir, libs) = input();
    let expected = std::fs::read_to_string(dir.join("expected.txt")).unwrap();
    assert_eq!(expected.trim_end(), "record/Мира!/4294967299/7/?/-9/1/Мира!/13/5/12");
    let bytes = std::fs::read(dir.join("consumer.jar")).unwrap();
    assert!(FabricStartup::translate(&bytes).is_err());
    // Второй потребитель должен получить собственный статический счётчик.
    for _ in 0..2 {
        let (mut plugin, out) = Plugin::load_with_libraries(Kind::Fabric, &bytes, 0, 0, &[], &libs).unwrap();
        assert_eq!(out.actions, [Action::Log(expected.trim_end().into())]);
        plugin.stop().unwrap();
    }
}

#[test]
#[ignore = "Gradle libraryProbes, Java 16+"]
fn generated_record_to_string_is_rejected_if_reachable() {
    let (dir, libs) = input();
    let bytes = std::fs::read(dir.join("generated.jar")).unwrap();
    let reason = FabricStartup::translate_with_libraries(&bytes, &libs).err().unwrap();
    assert!(reason.contains("ScorePoint.toString") && reason.contains("ObjectMethods"), "{reason}");
}
