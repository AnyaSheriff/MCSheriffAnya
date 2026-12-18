//! Проверяем небольшой воспроизводимый срез публичных API. Сигнатура может
//! разрешаться, даже если поведение ещё ограничено. Для поведения есть JAR-пробы.
use std::collections::BTreeSet;

use crate::api;
use crate::class::Member;
use crate::runtime::{JAVA_PLUGIN, ON_COMMAND};
use crate::translate::Mode;

fn callback(key: &Member) -> bool {
    matches!((key.owner.as_ref(), key.name.as_ref(), key.desc.as_ref()),
        (JAVA_PLUGIN, "onLoad" | "onEnable" | "onDisable", "()V")
        | (JAVA_PLUGIN | "org/bukkit/command/CommandExecutor", "onCommand", ON_COMMAND)
        | (JAVA_PLUGIN | "org/bukkit/command/TabCompleter", "onTabComplete",
           "(Lorg/bukkit/command/CommandSender;Lorg/bukkit/command/Command;Ljava/lang/String;[Ljava/lang/String;)Ljava/util/List;")
        | ("net/fabricmc/api/ModInitializer", "onInitialize", "()V")
        | ("net/fabricmc/api/DedicatedServerModInitializer", "onInitializeServer", "()V"))
        || api::fabric::supports_callback(key)
}

fn count(file: &str, data: &str, fields: bool) -> (usize, usize, usize) {
    let contract: serde_json::Value = serde_json::from_str(data).unwrap();
    let sources = contract["sources"].as_array().unwrap();
    let rows = contract[if fields { "fields" } else { "methods" }].as_array().unwrap();
    let mut keys = BTreeSet::new();
    let (mut direct, mut callbacks) = (0, 0);
    for row in rows {
        let url = sources[row["source"].as_u64().unwrap() as usize].as_str().unwrap();
        assert!(url.starts_with("https://"));
        let key = Member {
            owner: row["owner"].as_str().unwrap().into(),
            name: row["name"].as_str().unwrap().into(),
            desc: row["descriptor"].as_str().unwrap().into(),
        };
        let is_static = row["static"].as_bool().unwrap();
        assert!(keys.insert(key.clone()), "повтор в {file} {key}");
        let supported = if fields {
            is_static && api::constant(&key).is_some()
        } else {
            let mode = if is_static { Mode::Static }
                else if key.name.as_ref() == "<init>" { Mode::Special } else { Mode::Virtual };
            let wrong_mode = if is_static { Mode::Virtual } else { Mode::Static };
            assert!(api::resolve(&key, false, wrong_mode).is_none(), "неверный тип вызова {key}");
            api::resolve(&key, false, mode).is_some()
        };
        if supported {
            direct += 1;
        } else if !fields && !is_static && callback(&key) {
            callbacks += 1;
        }
    }
    println!("{file} прямых {direct}, обратных вызовов {callbacks}, в списке {}", rows.len());
    (direct, callbacks, rows.len())
}

#[test]
fn public_api_sample() {
    let bukkit = count("Bukkit", include_str!("../contracts/bukkit.json"), false);
    let fabric = count("Fabric", include_str!("../contracts/fabric.json"), false);
    let fields = count("Fabric fields", include_str!("../contracts/fabric.json"), true);
    let java = count("Java", include_str!("../contracts/java.json"), false);
    let arrays = count("Java arrays", include_str!("../contracts/arrays.json"), false);
    let collections = count("java.util", include_str!("../contracts/collections.json"), false);
    let optional = count("java.util.Optional", include_str!("../contracts/optional.json"), false);
    assert_eq!(bukkit, (111, 7, 272));
    assert_eq!(fabric, (18, 16, 107));
    assert_eq!(fields, (15, 0, 61));
    assert_eq!(java, (160, 0, 160));
    assert_eq!(arrays, (51, 0, 51));
    assert_eq!(collections, (108, 0, 108));
    assert_eq!(optional, (5, 0, 5));
}
