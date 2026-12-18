//! Выход одного тестового JAR сравниваем построчно с запуском на Java.
//! Вычисления выполняет сам мод, а не функции тестовой обвязки.
use std::path::PathBuf;
use mcsa_jar::{Action, FabricStartup, Kind, Plugin};

#[test]
#[ignore = "Gradle libraryProbes"]
fn decimal_concatenation_fails_before_initialization() {
    let dir = PathBuf::from(std::env::var_os("MCSA_LIBRARY_PROBES").expect("задайте MCSA_LIBRARY_PROBES"))
        .with_file_name("number-probes");
    let bytes = std::fs::read(dir.join("decimal.jar")).unwrap();
    let reason = FabricStartup::translate(&bytes).err().unwrap();
    assert!(reason.contains("StringBuilder.append(D)") || reason.contains("float/double"), "{reason}");
}

#[test]
#[ignore = "Gradle libraryProbes"]
fn floating_point_matches_java_for_rounding_infinities_nan_and_signed_zero() {
    let dir = PathBuf::from(std::env::var_os("MCSA_LIBRARY_PROBES").expect("задайте MCSA_LIBRARY_PROBES"))
        .with_file_name("number-probes");
    let bytes = std::fs::read(dir.join("consumer.jar")).unwrap();
    let expected = std::fs::read_to_string(dir.join("expected.txt")).unwrap();
    let lines: Vec<_> = expected.lines().collect();
    for (prefix, count) in [("f/",8), ("d/",8), ("c/",3)] {
        assert_eq!(lines.iter().filter(|s| s.starts_with(prefix)).count(), count, "{prefix}");
    }
    assert_eq!(lines.len(),19);
    for _ in 0..2 {
        let (mut plugin, out) = Plugin::load(Kind::Fabric, &bytes, 0, 0).unwrap();
        assert_eq!(out.actions.len(),lines.len());
        for (i,(got,line)) in out.actions.iter().zip(&lines).enumerate() {
            assert_eq!(got, &Action::Log((*line).into()), "строка {}",i+1);
        }
        plugin.stop().unwrap();
    }
}
