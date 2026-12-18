//! Малые архивы из собственных строк и синтетических байтов, без JDK.
use std::io::{Cursor, Write};
use mcsa_jar::{Kind::{Bukkit, Fabric}, MAX_JAR, check, inspect};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const PLUGIN: &[u8] = b"name: Good\nversion: '1'\nmain: probe.Good\n";
const MOD: &str = r#"{"schemaVersion":1,"id":"good","version":"1","entrypoints":{"main":["probe.Good"]}}"#;

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for &(path, data) in entries {
        archive.start_file(path, options).unwrap();
        archive.write_all(data).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[test]
fn metadata_is_not_execution_or_even_proof_of_a_loadable_class() {
    let bukkit = zip(&[("plugin.yml", PLUGIN)]);
    let fabric = zip(&[("fabric.mod.json", MOD.as_bytes())]);
    assert_eq!(inspect(Bukkit, &bukkit).unwrap().name, "good");
    assert_eq!(inspect(Fabric, &fabric).unwrap().name, "good");
    assert!(check(Bukkit, &bukkit).is_err());
    assert!(check(Fabric, &fabric).is_err());
    assert!(inspect(Bukkit, &fabric).unwrap_err().contains("mods/"));
    assert!(inspect(Fabric, &bukkit).unwrap_err().contains("plugins/"));
    let both = zip(&[("plugin.yml", PLUGIN), ("fabric.mod.json", MOD.as_bytes())]);
    for kind in [Bukkit, Fabric] {
        assert!(inspect(kind, &both).unwrap_err().contains("двумя"));
    }
    assert!(inspect(Bukkit, &zip(&[("plugin.yml", b"\xff")])).is_err());
    assert!(inspect(Bukkit, &zip(&[("plugin.yml", &vec![b'a'; 32769])])).is_err());
    assert!(inspect(Bukkit, &vec![0; MAX_JAR + 1]).is_err());
}

#[test]
fn ambiguous_entries_and_truncated_directories_are_rejected() {
    let mut duplicate = zip(&[("plugin.yml", PLUGIN), ("plugin.ym2", b"bad")]);
    for pos in 0..duplicate.len() - 9 {
        if &duplicate[pos..pos + 10] == b"plugin.ym2" { duplicate[pos + 9] = b'l'; }
    }
    assert!(inspect(Bukkit, &duplicate).is_err());
    let mut bytes = zip(&[("plugin.yml", PLUGIN)]);
    for n in 0..bytes.len() {
        assert!(inspect(Bukkit, &bytes[..n]).is_err(), "длина {n}");
    }
    let end = bytes.len() - 22;
    bytes[end + 8..end + 12].copy_from_slice(&[1, 16, 1, 16]);
    assert!(inspect(Bukkit, &bytes).unwrap_err().contains("много записей"));
}

#[test]
fn yaml_may_not_shadow_commands_or_expand_an_alias() {
    for extra in ["name: Different\n", "a: &a [1,2]\nb: *a\n", "tag: !!str test\n",
                  "commands:\n  x: {aliases: [Y]}\n  y: {}\n", "commands:\n  x: {}\n  x: {}\n",
                  "depend: [Other]\n", "---\nname: Other\n"] {
        let bytes = zip(&[("plugin.yml", &[PLUGIN, extra.as_bytes()].concat())]);
        assert!(inspect(Bukkit, &bytes).is_err(), "{extra}");
    }
}

#[test]
fn fabric_requires_unambiguous_server_metadata_with_known_dependencies() {
    let prefix = MOD.strip_suffix('}').unwrap();
    for extra in [r#""environment":"client""#, r#""mixins":["demo.json"]"#,
                  r#""jars":[{"file":"lib.jar"}]"#, r#""depends":{"other":"*"}"#,
                  r#""entrypoints":{}"#, r#""\u0069d":"other""#,
                  r#""depends":{"java":"<8","java":">=17"}"#] {
        let doc = format!("{prefix},{extra}}}");
        let bytes = zip(&[("fabric.mod.json", doc.as_bytes())]);
        assert!(inspect(Fabric, &bytes).is_err(), "{extra}");
    }
    let nested = format!(r#"{prefix},"custom":{}0{}}}"#, "[".repeat(18), "]".repeat(18));
    for doc in [nested, format!("{MOD} {{}}")] {
        assert!(inspect(Fabric, &zip(&[("fabric.mod.json", doc.as_bytes())])).is_err());
    }
    let extended = format!(r#"{prefix},"custom":[null, true, -1, 1.25, "ok"]}}"#);
    assert!(inspect(Fabric, &zip(&[("fabric.mod.json", extended.as_bytes())])).is_ok());
}

#[test]
fn class_size_paths_and_reserved_api_prefixes_are_checked() {
    for path in ["../bad.class", "org/bukkit/Bukkit.class", "net/fabricmc/api/Bad.class",
                 "java/lang/Bad.class", "META-INF/versions/21/B.class", "/A.class", "a\\b.class"] {
        let jar = zip(&[("plugin.yml", PLUGIN), (path, b"")]);
        assert!(check(Bukkit, &jar).unwrap_err().contains("API"), "{path}");
    }
    for bytes in [&b"\xca\xfe\xba\xbe"[..], &vec![0; 262145]] {
        assert!(check(Bukkit, &zip(&[("plugin.yml", PLUGIN), ("probe/Good.class", bytes)])).is_err());
    }
}

fn with_libraries(names: &[&str], files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut doc: serde_json::Value = serde_json::from_str(MOD).unwrap();
    doc["jars"] = serde_json::Value::Array(names.iter().map(|name| serde_json::json!({"file": name})).collect());
    let doc = doc.to_string();
    let mut entries = vec![("fabric.mod.json", doc.as_bytes())];
    entries.extend_from_slice(files);
    zip(&entries)
}

#[test]
fn nested_libraries_must_be_declared_plain_and_non_recursive() {
    let path = "META-INF/jars/library.jar";
    let declared = |child: &[u8]| with_libraries(&[path], &[(path, child)]);
    let plain = zip(&[("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\r\n\r\n"), ("probe/Helper.class", b"")]);
    assert_eq!(inspect(Fabric, &declared(&plain)).unwrap().name, "good");
    // Невалидный класс замечаем только при переводе. Необъявленный JAR не открываем.
    assert!(check(Fabric, &declared(&plain)).unwrap_err().contains("probe/Helper.class"));
    let loose = with_libraries(&[], &[(path, b"bad")]);
    assert!(inspect(Fabric, &loose).is_ok());
    assert!(check(Fabric, &loose).unwrap_err().contains("1–128"));
    for desc in ["fabric.mod.json", "plugin.yml", "quilt.mod.json", "META-INF/mods.toml"] {
        let nested = declared(&zip(&[(desc, MOD.as_bytes()), ("probe/Helper.class", b"")]));
        assert!(inspect(Fabric, &nested).unwrap_err().contains("вложенные моды"));
        assert!(check(Fabric, &nested).unwrap_err().contains("вложенные моды"));
    }
    for child in [vec![], zip(&[]), zip(&[("probe/Good.class", b"")]),
                  zip(&[("inner.jar", &plain), ("probe/Helper.class", b"")]),
                  zip(&[("../", b""), ("probe/Helper.class", b"")])] {
        assert!(inspect(Fabric, &declared(&child)).is_err());
    }
}

#[test]
fn nested_libraries_cannot_replace_classes_or_api_names() {
    for path in ["../bad.class", "a//b.class", "./java/lang/String.class", "a\\b.class", "C:/bad.class",
                 "java/lang/String.class", "net/fabricmc/api/Bad.class", "org/bukkit/Bukkit.class",
                 "ru/mcsa/modapi/Mod.class", "META-INF/versions/21/B.class"] {
        let nested = zip(&[(path, b"")]);
        let bytes = with_libraries(&["a.jar"], &[("a.jar", &nested)]);
        assert!(check(Fabric, &bytes).unwrap_err().contains("API"), "{path}");
    }
    let child = zip(&[("probe/Helper.class", b"")]);
    for bytes in [
        with_libraries(&["a.jar"], &[("a.jar", &child), ("probe/Helper.class", b"")]),
        with_libraries(&["a.jar", "b.jar"], &[("a.jar", &child), ("b.jar", &child)]),
    ] {
        assert!(inspect(Fabric, &bytes).unwrap_err().contains("повтор класса"));
        assert!(check(Fabric, &bytes).unwrap_err().contains("повтор класса"));
    }
}

#[test]
fn all_archives_share_class_and_directory_limits() {
    for (count, suffix, reason) in [(128, ".class", "1–128"), (4095, ".txt", "много записей")] {
        let names: Vec<_> = (0..count).map(|i| format!("probe/C{i}{suffix}")).collect();
        let files: Vec<_> = names.iter().map(|name| (name.as_str(), &b""[..])).collect();
        let child = zip(&files);
        let bytes = with_libraries(&["a.jar"], &[("a.jar", &child), ("probe/Good.class", b"")]);
        assert!(inspect(Fabric, &bytes).unwrap_err().contains(reason));
    }
}

#[test]
fn declared_libraries_share_byte_limits_even_when_individually_small_enough() {
    let child = zip(&[("META-INF/MANIFEST.MF", &vec![0; 2 * 1024 * 1024]), ("Helper.class", b"")]);
    let bytes = with_libraries(&["a.jar", "b.jar"], &[("a.jar", &child), ("b.jar", &child)]);
    assert!(inspect(Fabric, &bytes).unwrap_err().contains("размер или тип b.jar"));

    let chunk = vec![0; 256 * 1024];
    let names: Vec<_> = (0..8).map(|i| format!("C{i}.class")).collect();
    let mut files: Vec<_> = names.iter().map(|name| (name.as_str(), chunk.as_slice())).collect();
    let child = zip(&[("Helper.class", b"x")]);
    files.push(("a.jar", &child));
    assert!(check(Fabric, &with_libraries(&["a.jar"], &files)).unwrap_err().contains("размер или тип Helper.class"));
}

// Синтетический class 52. Конструктор вызывает Object(), второй метод
// выполняет заданное число пар iconst_0 и pop. Всего 4 + 2*pairs операций.
fn simple_class(name: &str, initializer: bool, pairs: usize) -> Vec<u8> {
    let mut out = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52, 0, 13];
    let method = if initializer { "onInitialize" } else { "work" };
    for symbol in [name, "java/lang/Object", "net/fabricmc/api/ModInitializer", "<init>", method, "()V", "Code"] {
        out.push(1);
        out.extend((symbol.len() as u16).to_be_bytes());
        out.extend_from_slice(symbol.as_bytes());
    }
    // Константы 8–10 — классы, 11 — сигнатура, 12 — ссылка на конструктор.
    out.extend([7,0,1, 7,0,2, 7,0,3, 12,0,4,0,6, 10,0,9,0,11]);
    out.extend([0,33, 0,8, 0,9, 0,u8::from(initializer)]);
    if initializer { out.extend([0,10]); }
    out.extend([0,0, 0,2]);
    let mut body = [0x03, 0x57].repeat(pairs);
    body.push(0xb1);
    for (index, code) in [(4, &[0x2a, 0xb7, 0, 12, 0xb1][..]), (5, body.as_slice())] {
        out.extend([0,1, 0,index, 0,6, 0,1, 0,7]);
        out.extend((12 + code.len() as u32).to_be_bytes());
        out.extend([0,1, 0,1]);
        out.extend((code.len() as u32).to_be_bytes());
        out.extend_from_slice(code);
        out.extend([0,0, 0,0]);
    }
    out.extend([0,0]);
    out
}

#[test]
fn nested_classes_share_translation_budget_and_cannot_declare_mod_initializers() {
    let main = simple_class("probe/Good", true, 16_382);
    let load = |initializer, pairs| {
        let helper = simple_class("probe/Helper", initializer, pairs);
        let child = zip(&[("probe/Helper.class", &helper)]);
        check(Fabric, &with_libraries(&["a.jar"], &[("probe/Good.class", &main), ("a.jar", &child)]))
    };
    assert_eq!(load(false, 16_382).unwrap().name, "good");
    assert!(load(false, 16_383).unwrap_err().contains("объём перевода"));
    assert!(load(true, 0).unwrap_err().contains("точка входа мода"));
}
