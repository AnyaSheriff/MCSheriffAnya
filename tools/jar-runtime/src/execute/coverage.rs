//! Только тестовая сборка. Считаем успешные обращения гостя к API отдельно
//! от проверки сигнатур. Аргументы и данные игроков в отчёт не попадают.
use std::collections::{BTreeMap, BTreeSet};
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

// В Diagnostics startup-order проверяет пять последовательных стадий:
// обе точки входа, регистрацию команд, начало и завершение запуска.
fn fabric_callbacks(hits: &BTreeSet<Member>) -> BTreeMap<Member, &'static str> {
    let server = "(Lnet/minecraft/server/MinecraftServer;)V";
    let player = "(Lnet/minecraft/server/level/ServerPlayer;)V";
    let block = "(Lnet/minecraft/world/level/Level;Lnet/minecraft/world/entity/player/Player;Lnet/minecraft/core/BlockPos;Lnet/minecraft/world/level/block/state/BlockState;Lnet/minecraft/world/level/block/entity/BlockEntity;)";
    let mut callbacks = BTreeMap::new();
    let mut add = |owner: String, name: &str, desc: &str, proof: &'static str| {
        let key = Member { owner: owner.into(), name: name.into(), desc: desc.into() };
        assert!(callbacks.insert(key, proof).is_none());
    };
    add("net/fabricmc/api/ModInitializer".into(), "onInitialize", "()V", "startup-order");
    add("net/fabricmc/api/DedicatedServerModInitializer".into(), "onInitializeServer", "()V", "startup-order");
    let events: Vec<[String;4]> = serde_json::from_str(include_str!("../../contracts/fabric-events.json")).unwrap();
    let before = format!("{block}Z");
    let after = format!("{block}V");
    for [owner, field, nested, event] in events {
        let mut class = format!("net/fabricmc/fabric/api/{}", owner.replace('.', "/"));
        let key = Member { owner: class.as_str().into(), name: field.into(),
            desc: "Lnet/fabricmc/fabric/api/event/Event;".into() };
        assert!(hits.contains(&key), "не запрошено событие {key}");
        if !nested.is_empty() { class.push('$'); class.push_str(&nested); }
        let (name, desc, proof) = match event.as_str() {
            "Starting" => ("onServerStarting", server, "startup-order"),
            "Started" => ("onServerStarted", server, "startup-order"),
            "Stopping" => ("onServerStopping", server, "stopping"),
            "Stopped" => ("onServerStopped", server, "stopped"),
            "TickStart" => ("onStartTick", server, "tick-start"),
            "TickEnd" => ("onEndTick", server, "tick-end"),
            "Connect" => ("onPlayReady", "(Lnet/minecraft/server/network/ServerGamePacketListenerImpl;Lnet/fabricmc/fabric/api/networking/v1/PacketSender;Lnet/minecraft/server/MinecraftServer;)V", "play-join"),
            "Disconnect" => ("onPlayDisconnect", "(Lnet/minecraft/server/network/ServerGamePacketListenerImpl;Lnet/minecraft/server/MinecraftServer;)V", "play-leave"),
            "PlayerJoin" => ("onJoin", player, "player-join"),
            "PlayerLeave" => ("onLeave", player, "player-leave"),
            "BeforeBreak" => ("beforeBlockBreak", before.as_str(), "before-break"),
            "AfterBreak" => ("afterBlockBreak", after.as_str(), "after-break"),
            "BreakCancelled" => ("onBlockBreakCanceled", after.as_str(), "canceled-break"),
            "Commands" => ("register", "(Lcom/mojang/brigadier/CommandDispatcher;Lnet/minecraft/commands/CommandBuildContext;Lnet/minecraft/commands/Commands$CommandSelection;)V", "startup-order"),
            _ => panic!("добавьте проверку события Fabric {event}"),
        };
        add(class, name, desc, proof);
    }
    assert_eq!(callbacks.len(), 16);
    callbacks
}

#[test]
#[ignore = "нужен собственный mcsa-diagnostic-full.jar и новая папка для отчёта"]
fn diagnostic_contracts() {
    let path = std::path::PathBuf::from(std::env::var_os("MCSA_DIAGNOSTIC").expect("папка пробы"));
    let bytes = std::fs::read(path.join("mcsa-diagnostic-full.jar")).unwrap();
    HITS.set(Some(BTreeSet::new()));
    let (mut plugin, _) = Plugin::load(Kind::Fabric, &bytes, 0, 0).unwrap();
    let mut done = 0;
    let mut checks = BTreeSet::new();
    for now in 1..=64 {
        for action in plugin.tick(now).unwrap().actions {
            if let Action::Log(line) = action {
                assert!(!line.ends_with(" FAIL"), "{line}");
                if let Some(check) = line.strip_prefix("MCSA-CHECK ").and_then(|s| s.strip_suffix(" PASS")) {
                    checks.insert(check.to_owned());
                }
                if line == "MCSA-CHECK DONE failed=0 skipped=0" { done += 1; }
            }
        }
    }
    assert_eq!(done, 1);
    for check in ["1 startup-order", "13 tick-start", "14 tick-end"] {
        assert!(checks.contains(check), "нет подтверждения: {check}");
    }
    let player = || crate::Actor { name: "Player1".into(), kind: crate::ActorKind::Player("example".into()), level: 0 };
    let block = || crate::Block { pos:[1, 2, 3], material:"STONE".into(), has_entity:false };
    let log = |name: &str| Action::Log(format!("MCSA-EVENT {name}"));
    assert_eq!(plugin.join(player()).unwrap().actions, [log("play-join"), log("player-join")]);
    assert_eq!(plugin.block_break(player(), block(), false).unwrap().actions, [log("before-break")]);
    assert_eq!(plugin.after_break(player(), block()).unwrap().actions, [log("after-break")]);
    assert_eq!(plugin.block_break(player(), block(), true).unwrap().actions, [log("canceled-break")]);
    assert_eq!(plugin.quit(player()).unwrap().actions, [log("play-leave"), log("player-leave")]);
    assert_eq!(plugin.stop().unwrap().actions, [log("stopping"), log("stopped")]);
    // Только после проверки порядка запуска, счётчиков тактов и точных ответов мода.
    let hits = HITS.replace(Some(BTreeSet::new())).unwrap();
    let mut callbacks = fabric_callbacks(&hits);
    let mut inbound = 0;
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
    let mut report = String::from("# Диагностика API\n\nУчитываются успешные обращения полного мода и отдельного плагина Bukkit в тесте переводчика. У каждого вызова в coverage.json указан источник. Это счётчик перегрузок, а не процент совместимости модов. Сетевые пробы в числа не входят.\n\n| Группа | Прямые обращения | Обратные вызовы | Только сигнатура | Не проверено | Всего |\n|---|---:|---:|---:|---:|---:|\n");
    for (group, raw) in [
        ("fabric", include_str!("../../contracts/fabric.json")),
        ("java", include_str!("../../contracts/java.json")),
        ("arrays", include_str!("../../contracts/arrays.json")),
        ("collections", include_str!("../../contracts/collections.json")),
        ("optional", include_str!("../../contracts/optional.json")),
        ("bukkit", include_str!("../../contracts/bukkit.json")),
    ] {
        let data: Value = serde_json::from_str(raw).unwrap();
        let mut counts = [0; 4];
        for kind in ["methods", "fields"] {
            for entry in data[kind].as_array().into_iter().flatten() {
                let key = Member { owner: entry["owner"].as_str().unwrap().into(),
                    name: entry["name"].as_str().unwrap().into(), desc: entry["descriptor"].as_str().unwrap().into() };
                let mode = if entry["static"].as_bool().unwrap() { Mode::Static }
                    else if key.name.as_ref() == "<init>" { Mode::Special } else { Mode::Virtual };
                let recognized = if kind == "fields" { api::constant(&key).is_some() }
                    else { api::resolve(&key, false, mode).is_some() };
                let callback = if group == "fabric" && kind == "methods" && !entry["static"].as_bool().unwrap() {
                    callbacks.remove(&key)
                } else { None };
                if callback.is_some() { inbound += 1; }
                let i = if hits.contains(&key) || extra.contains(&key) { 0 } else if callback.is_some() { 1 }
                    else if recognized { 2 } else { 3 };
                counts[i] += 1;
                let status = ["вызвано", "обратный вызов", "только сигнатура", "не проверено"][i];
                rows.push(json!({"group":group,"kind":kind,"member":key.to_string(),"status":status,
                    "mod":hits.contains(&key),"plugin":extra.contains(&key),"callback":callback.is_some(),
                    "callback_evidence":callback}));
            }
        }
        let [called, returned, known, rest] = counts;
        if group == "fabric" { assert_eq!(returned, 16); assert!(called >= 42); }
        if matches!(group, "java" | "arrays" | "collections" | "optional") {
            assert_eq!(known + rest, 0, "не все сигнатуры {group} вызваны");
        }
        report.push_str(&format!("| {group} | {called} | {returned} | {known} | {rest} | {} |\n", called+returned+known+rest));
    }
    assert!(callbacks.is_empty(), "в fabric.json нет точных сигнатур: {callbacks:?}");
    assert_eq!(rows.len(), 765);
    report.push_str(&format!("\n## Обратные вызовы Fabric\n\nЯдро вызвало {inbound} разных методов мода: 2 точки входа и 14 обработчиков событий. Проверены порядок запуска, счётчики тактов и сообщения мода, включая отмену разрушения блока. В coverage.json эти строки отмечены `callback: true`, а `callback_evidence` указывает проверку или сообщение. HEAD и RETURN проверены отдельно.\n"));
    assert!(rows.iter().any(|r| r["status"] == "вызвано" && r["group"] == "fabric"));
    let out = std::fs::File::create_new(path.join("coverage.json")).unwrap();
    serde_json::to_writer_pretty(out, &rows).unwrap();
    use std::io::Write;
    std::fs::File::create_new(path.join("coverage.md")).unwrap().write_all(report.as_bytes()).unwrap();
}
