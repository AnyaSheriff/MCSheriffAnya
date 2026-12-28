//! Только тестовая сборка. Считаем успешные обращения гостя к API отдельно
//! от проверки сигнатур. Аргументы и данные игроков в отчёт не попадают.
use std::collections::BTreeSet;
use std::cell::RefCell;
use crate::{Action, Kind, Plugin, api, class::Member, translate::Mode};
use serde_json::{Value, json};

thread_local! {
    static HITS: RefCell<Option<BTreeSet<Member>>> = const { RefCell::new(None) };
}

pub(super) fn hit(key: &Member) {
    HITS.with_borrow_mut(|hits| {
        if let Some(keys) = hits { keys.insert(key.clone()); }
    });
}

#[test]
#[ignore = "нужен собственный mcsa-diagnostic-full.jar и новая папка для отчёта"]
fn diagnostic_contracts() {
    let path = std::path::PathBuf::from(std::env::var_os("MCSA_DIAGNOSTIC").expect("папка пробы"));
    let bytes = std::fs::read(path.join("mcsa-diagnostic-full.jar")).unwrap();
    HITS.set(Some(BTreeSet::new()));
    let (mut plugin, _) = Plugin::load(Kind::Fabric, &bytes, 0, 0).unwrap();
    let mut done = 0;
    for now in 1..=64 {
        for action in plugin.tick(now).unwrap().actions {
            if let Action::Log(line) = action {
                assert!(!line.ends_with(" FAIL"), "{line}");
                if line == "MCSA-CHECK DONE failed=0 skipped=0" { done += 1; }
            }
        }
    }
    assert_eq!(done, 1);
    let player = || crate::Actor { name: "Player1".into(), kind: crate::ActorKind::Player("example".into()), level: 0 };
    let block = || crate::Block { pos:[1, 2, 3], material:"STONE".into(), has_entity:false };
    let log = |name: &str| Action::Log(format!("MCSA-EVENT {name}"));
    assert_eq!(plugin.join(player()).unwrap().actions, [log("play-join"), log("player-join")]);
    assert_eq!(plugin.block_break(player(), block(), false).unwrap().actions, [log("before-break")]);
    assert_eq!(plugin.after_break(player(), block()).unwrap().actions, [log("after-break")]);
    assert_eq!(plugin.block_break(player(), block(), true).unwrap().actions, [log("canceled-break")]);
    assert_eq!(plugin.quit(player()).unwrap().actions, [log("play-leave"), log("player-leave")]);
    assert_eq!(plugin.stop().unwrap().actions, [log("stopping"), log("stopped")]);
    let hits = HITS.replace(Some(BTreeSet::new())).unwrap();
    let bukkit = std::fs::read(path.join("mcsa-diagnostic-bukkit.jar")).unwrap();
    let (mut companion, start) = Plugin::load(Kind::Bukkit, &bukkit, 0, 0).unwrap();
    assert!(start.actions.contains(&Action::Log("MCSA-BUKKIT ready".into())));
    let uuid = "00000000-0000-4000-8000-000000000123";
    let actor = crate::Actor { name: "Player1".into(), kind: crate::ActorKind::Player(uuid.into()), level: 0 };
    let joined = companion.join(actor).unwrap();
    assert!(joined.actions.contains(&Action::Log(format!("MCSA-UUID {uuid}"))));
    assert!(companion.stop().unwrap().actions.contains(&Action::Log("MCSA-BUKKIT stopped".into())));
    let extra = HITS.take().unwrap();
    let mut rows = vec![];
    let mut report = String::from("# Диагностика API\n\nУчитываются успешные обращения полного мода и отдельного плагина Bukkit в тесте переводчика. У каждого вызова в coverage.json указан источник. Это счётчик перегрузок, а не процент совместимости модов. Сетевые пробы и обратные вызовы ядра в числа не входят.\n\n| Группа | Вызвано | Только сигнатура | Не проверено | Всего |\n|---|---:|---:|---:|---:|\n");
    for (group, raw) in [
        ("fabric", include_str!("../../contracts/fabric.json")),
        ("java", include_str!("../../contracts/java.json")),
        ("arrays", include_str!("../../contracts/arrays.json")),
        ("collections", include_str!("../../contracts/collections.json")),
        ("optional", include_str!("../../contracts/optional.json")),
        ("bukkit", include_str!("../../contracts/bukkit.json")),
    ] {
        let data: Value = serde_json::from_str(raw).unwrap();
        let mut counts = [0; 3];
        for kind in ["methods", "fields"] {
            for entry in data[kind].as_array().into_iter().flatten() {
                let key = Member { owner: entry["owner"].as_str().unwrap().into(),
                    name: entry["name"].as_str().unwrap().into(), desc: entry["descriptor"].as_str().unwrap().into() };
                let mode = if entry["static"].as_bool().unwrap() { Mode::Static }
                    else if key.name.as_ref() == "<init>" { Mode::Special } else { Mode::Virtual };
                let recognized = if kind == "fields" { api::constant(&key).is_some() }
                    else { api::resolve(&key, false, mode).is_some() };
                let i = if hits.contains(&key) || extra.contains(&key) { 0 } else if recognized { 1 } else { 2 };
                counts[i] += 1;
                let status = ["вызвано", "только сигнатура", "не проверено"][i];
                rows.push(json!({"group":group,"kind":kind,"member":key.to_string(),"status":status,
                    "mod":hits.contains(&key),"plugin":extra.contains(&key)}));
            }
        }
        let [called, known, rest] = counts;
        if matches!(group, "java" | "arrays" | "collections" | "optional") {
            assert_eq!(known + rest, 0, "не все сигнатуры {group} вызваны");
        }
        report.push_str(&format!("| {group} | {called} | {known} | {rest} | {} |\n", called+known+rest));
    }
    let events: Vec<[String;4]> = serde_json::from_str(include_str!("../../contracts/fabric-events.json")).unwrap();
    assert_eq!(events.len(), 14, "добавьте проверку нового события Fabric");
    for [owner, field, _, _] in events {
        let key = Member { owner: format!("net/fabricmc/fabric/api/{}", owner.replace('.', "/")).into(),
            name: field.into(), desc: "Lnet/fabricmc/fabric/api/event/Event;".into() };
        assert!(hits.contains(&key), "не запрошено событие {key}");
    }
    report.push_str("\nПроверены 14 событий Fabric, включая отмену разрушения блока в тесте переводчика. Проверки HEAD и RETURN выполнены отдельно от подсчёта сигнатур.\n");
    assert!(rows.iter().any(|r| r["status"] == "вызвано" && r["group"] == "fabric"));
    let out = std::fs::File::create_new(path.join("coverage.json")).unwrap();
    serde_json::to_writer_pretty(out, &rows).unwrap();
    use std::io::Write;
    std::fs::File::create_new(path.join("coverage.md")).unwrap().write_all(report.as_bytes()).unwrap();
}
