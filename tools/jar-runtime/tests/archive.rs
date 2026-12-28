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
fn fabric_resources_do_not_raise_the_library_or_code_limits() {
    let names: Vec<_> = (0..16_384).map(|i| format!("assets/test/{i}")).collect();
    let mut entries = vec![("fabric.mod.json", MOD.as_bytes())];
    entries.extend(names.iter().map(|name| (name.as_str(), &[][..])));
    assert!(inspect(Fabric, &zip(&entries)).unwrap_err().contains("много записей"));
    entries.pop();
    let packed = zip(&entries);
    assert_eq!(inspect(Fabric, &packed).unwrap().name, "good");
    assert!(check(Fabric, &packed).unwrap_err().contains("128 классов"));
    assert!(inspect(Bukkit, &packed).unwrap_err().contains("много записей"));
    entries.truncate(4097);
    entries[0].1 = br#"{"schemaVersion":1,"id":"good","version":"1"}"#;
    assert!(mcsa_jar::Libraries::default().register(zip(&entries)).unwrap_err().contains("лимит внешних"));
    let packed = zip(&[("fabric.mod.json", MOD.as_bytes()), ("assets/resource", &vec![0; MAX_JAR])]);
    assert!(inspect(Fabric, &packed).is_ok());
    assert!(inspect(Bukkit, &packed).unwrap_err().contains("16 МиБ"));
    assert!(inspect(Fabric, &vec![0; mcsa_jar::jar_limit(Fabric) + 1]).unwrap_err().contains("32 МиБ"));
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

const CLIENT_CONFIG: &str = r#"{"package":"test.probe","client":["Hud"],"mixins":[],"server":[]}"#;

fn assert_mixin_metadata(mixins: &str, config: Option<&str>, allowed: bool) {
    let child = zip(&[("fabric.mod.json", MOD.as_bytes())]);
    let class = simple_class("probe/Unused", false, 0);
    let pack = |extra: &str, files: &[(&str, &[u8])]| {
        let doc = format!(r#"{{"schemaVersion":1,"id":"probe","version":"1","mixins":[{mixins}]{extra}}}"#);
        let mut entries = vec![("fabric.mod.json", doc.as_bytes()), ("safe.json", CLIENT_CONFIG.as_bytes())];
        if let Some(text) = config { entries.push(("demo.json", text.as_bytes())); }
        entries.extend_from_slice(files);
        zip(&entries)
    };
    let active = pack(r#","entrypoints":{"main":["probe.Good"]}"#, &[]);
    let library = pack("", &[("probe/Unused.class", &class)]);
    let bundle = pack(r#","jars":[{"file":"child.jar"}]"#, &[("child.jar", &child)]);
    for (api, result) in [
        ("inspect", inspect(Fabric, &active).map(|info| info.name == "probe")),
        ("register", mcsa_jar::Libraries::default().register(library).map(|lib| lib.is_some())),
        ("fabric_bundle", mcsa_jar::fabric_bundle(&bundle).map(|mods| mods.is_some_and(|m| m.len() == 1))),
    ] {
        let ok = if allowed { matches!(result, Ok(true)) } else {
            matches!(&result, Err(e) if e.contains("требует Mixin на сервере"))
        };
        assert!(ok, "{api}: {mixins}, {config:?}: {result:?}");
    }
}

#[test]
fn fabric_accepts_client_only_mixin_configs_in_each_archive_role() {
    assert_mixin_metadata(r#"{"config":"demo.json","environment":"client"}"#, None, true);
    for entry in [r#""demo.json""#, r#"{"config":"demo.json"}"#,
                  r#"{"config":"demo.json","environment":"server"}"#,
                  r#"{"config":"demo.json","environment":"*"}"#] {
        assert_mixin_metadata(entry, Some(CLIENT_CONFIG), true);
    }
}

#[test]
fn observer_options_do_not_activate_passive_archives() {
    assert_mixin_metadata(r#""demo.json""#, Some(r#"{"package":"probe","client":["Hud"],
        "injectors":{"defaultRequire":2,"maxShiftBy":1},"overwrites":{"requireAnnotations":true}}"#), true);
    let child = zip(&[("fabric.mod.json", MOD.as_bytes())]);
    let class = simple_class("probe/Tick", false, 0);
    let main = simple_class("probe/Good", false, 0);
    let config = br#"{"package":"probe","server":["Tick"],"injectors":{"defaultRequire":1},
        "overwrites":{"conformVisibility":false}}"#;
    let pack = |extra: &str, nested: bool| {
        let doc = format!(r#"{{"schemaVersion":1,"id":"probe","version":"1","mixins":["demo.json"]{extra}}}"#);
        let mut files = vec![("fabric.mod.json", doc.as_bytes()), ("demo.json", &config[..]),
                             ("probe/Tick.class", class.as_slice()), ("probe/Good.class", main.as_slice())];
        if nested { files.push(("child.jar", child.as_slice())); }
        zip(&files)
    };
    // Для активного Mixin даже inspect обязан проверить тело класса без аннотаций.
    let active = pack(r#","entrypoints":{"main":["probe.Good"]}"#, false);
    let err = inspect(Fabric, &active).unwrap_err();
    assert!(err.contains("требует Mixin на сервере: probe/Tick.class"), "{err}");
    let library = mcsa_jar::Libraries::default().register(pack("", false));
    assert!(matches!(library, Err(e) if e.contains("требует Mixin на сервере")));
    let bundle = pack(r#","jars":[{"file":"child.jar"}]"#, true);
    assert!(matches!(mcsa_jar::fabric_bundle(&bundle), Err(e) if e.contains("требует Mixin на сервере")));
}

#[test]
fn fabric_rejects_ambiguous_or_server_mixin_configs_in_each_archive_role() {
    assert_mixin_metadata(r#""demo.json""#, None, false);
    for config in [r#"{"package":"test.probe", "client":["Hud"]"#,
                   r#"{"package":"test.probe","server":["Tick"],"server":[]}"#,
                   r#"{"package":"test.probe","mixins":["Both"]}"#,
                   r#"{"package":"test.probe","server":["Tick"]}"#,
                   r#"{"package":"test.probe","client":["Hud"],"plugin":"test.Plugin"}"#,
                   r#"{"package":"test.probe","client":["Hud"],"parent":"safe.json"}"#] {
        assert_mixin_metadata(r#""demo.json""#, Some(config), false);
    }
    let unsafe_config = Some(r#"{"package":"test.probe","server":["Tick"]}"#);
    assert_mixin_metadata(r#""safe.json","demo.json""#, unsafe_config, false);
    assert_mixin_metadata(r#"{"config":"demo.json","environment":"server"},"safe.json""#, unsafe_config, false);
}

#[test]
fn mixin_resources_share_a_bounded_budget() {
    let check = |count: usize, size: usize| {
        let names: Vec<_> = (0..count).map(|i| format!("config/{i}.json")).collect();
        let doc = serde_json::json!({"schemaVersion":1,"id":"probe","version":"1",
            "entrypoints":{"main":["probe.Good"]},"mixins":names}).to_string();
        let data = format!("{CLIENT_CONFIG:size$}");
        let mut files = vec![("fabric.mod.json",doc.as_bytes())];
        files.extend(names.iter().map(|name| (name.as_str(),data.as_bytes())));
        inspect(Fabric, &zip(&files))
    };
    for (count, size) in [(64,4096),(8,32768)] {
        assert!(check(count,size).is_ok());
        assert!(check(count,size+1).is_err());
    }
    assert!(check(65,128).is_err());
    assert!(check(1,32769).is_err());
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
fn many_small_libraries_share_one_budget_and_validate_the_last_entry() {
    let paths: Vec<_> = (0..64).map(|i| format!("lib/{i}.jar")).collect();
    let mut children: Vec<_> = (0..64).map(|i| zip(&[(&format!("probe/C{i}.class"), b"")])).collect();
    let pack = |children: &[Vec<u8>]| {
        let names: Vec<_> = paths.iter().map(String::as_str).collect();
        let files: Vec<_> = names.iter().copied().zip(children.iter().map(Vec::as_slice)).collect();
        with_libraries(&names, &files)
    };
    assert_eq!(inspect(Fabric, &pack(&children)).unwrap().name, "good");
    children[63] = children[0].clone();
    assert!(inspect(Fabric, &pack(&children)).unwrap_err().contains("повтор класса"));
    children[63] = zip(&[("fabric.mod.json", MOD.as_bytes())]);
    assert!(inspect(Fabric, &pack(&children)).unwrap_err().contains("вложенные моды"));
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
    test_class(name, initializer, pairs, None)
}

fn test_class(name: &str, initializer: bool, pairs: usize, marker: Option<&str>) -> Vec<u8> {
    let mut out = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52, 0, if marker.is_some() { 15 } else { 13 }];
    let method = if initializer { "onInitialize" } else { "work" };
    for symbol in [name, "java/lang/Object", "net/fabricmc/api/ModInitializer", "<init>", method, "()V", "Code"] {
        out.push(1);
        out.extend((symbol.len() as u16).to_be_bytes());
        out.extend_from_slice(symbol.as_bytes());
    }
    // Константы 8–10 — классы, 11 — сигнатура, 12 — ссылка на конструктор.
    out.extend([7,0,1, 7,0,2, 7,0,3, 12,0,4,0,6, 10,0,9,0,11]);
    if let Some(interface) = marker {
        out.push(1);
        out.extend((interface.len() as u16).to_be_bytes());
        out.extend(interface.as_bytes());
        out.extend([7,0,13]);
    }
    out.extend([0,33, 0,8, 0,9, 0,u8::from(initializer) + u8::from(marker.is_some())]);
    if initializer { out.extend([0,10]); }
    if marker.is_some() { out.extend([0,14]); }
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

fn marker_type(flags: u16) -> Vec<u8> {
    let mut out = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52, 0, 5];
    for symbol in ["types/Mark", "java/lang/Object"] {
        out.push(1);
        out.extend((symbol.len() as u16).to_be_bytes());
        out.extend(symbol.as_bytes());
    }
    out.extend([7,0,1, 7,0,2]);
    out.extend(flags.to_be_bytes());
    out.extend([0,3, 0,4, 0,0, 0,0, 0,0, 0,0]);
    out
}

#[test]
fn marker_interface_must_be_declared_accessible_and_loaded_even_without_a_method_call() {
    use mcsa_jar::{FabricStartup, Libraries};
    let app = test_class("probe/Good", true, 0, Some("types/Mark"));
    let plain = zip(&[("fabric.mod.json", MOD.as_bytes()), ("probe/Good.class", &app)]);
    let missing = "нет интерфейса types/Mark";
    assert!(check(Fabric, &plain).unwrap_err().contains(missing));
    let local = |flags| zip(&[("fabric.mod.json", MOD.as_bytes()), ("probe/Good.class", &app),
                               ("types/Mark.class", &marker_type(flags))]);
    assert!(check(Fabric, &local(0x0601)).is_ok());
    for flags in [0x0201, 0x0611, 0x2601, 0x0600, 0x0021] {
        assert!(check(Fabric, &local(flags)).is_err(), "{flags}");
    }
    let mut meta: serde_json::Value = serde_json::from_str(MOD).unwrap();
    meta["depends"] = serde_json::json!({"marker_lib": ["nightly", "=1.2"]});
    let declared = zip(&[("fabric.mod.json", meta.to_string().as_bytes()), ("probe/Good.class", &app)]);
    for flags in [0x0601, 0x0600, 0x0021] {
        let data = zip(&[("fabric.mod.json", br#"{"schemaVersion":1,"id":"marker_lib","version":"1.2"}"#),
                         ("types/Mark.class", &marker_type(flags))]);
        let mut libs = Libraries::default();
        libs.register(data).unwrap().unwrap();
        assert!(FabricStartup::translate_with_libraries(&plain, &libs).err().unwrap().contains(missing));
        let linked = FabricStartup::translate_with_libraries(&declared, &libs);
        assert_eq!(linked.is_ok(), flags == 0x0601, "{flags}");
    }
}

#[test]
fn parent_interfaces_are_bounded_visible_and_acyclic() {
    use mcsa_jar::{FabricStartup, Libraries};
    // Небольшой синтетический class 52 с одним родителем-интерфейсом.
    let interface = |name: &str, parent: &str| {
        let mut bytes = vec![0xca,0xfe,0xba,0xbe,0,0,0,52,0,7];
        for symbol in [name, "java/lang/Object", parent] {
            bytes.push(1);
            bytes.extend((symbol.len() as u16).to_be_bytes());
            bytes.extend(symbol.as_bytes());
        }
        bytes.extend([7,0,1, 7,0,2, 7,0,3, 6,1, 0,4,0,5, 0,1,0,6, 0,0,0,0,0,0]);
        bytes
    };
    let app = test_class("probe/Good",true,0,Some("types/Child"));
    let mut meta: serde_json::Value = serde_json::from_str(MOD).unwrap();
    meta["depends"] = serde_json::json!({"interfaces":"*"});
    let jar = zip(&[("fabric.mod.json", meta.to_string().as_bytes()), ("probe/Good.class", &app)]);
    let link = |parent: &str, base: &[u8]| {
        let data = zip(&[
            ("fabric.mod.json", br#"{"schemaVersion":1,"id":"interfaces","version":"1"}"#),
            ("types/Child.class", &interface("types/Child",parent)),
            ("types/Mark.class", base),
        ]);
        let mut libs = Libraries::default();
        libs.register(data).unwrap().unwrap();
        FabricStartup::translate_with_libraries(&jar,&libs).map(|_| ())
    };
    link("types/Mark",&marker_type(0x0601)).unwrap();
    link("types/Mark",&marker_type(0x0600)).unwrap();
    assert!(link("types/Mark",&marker_type(0x0021)).is_err());
    assert!(link("types/Missing",&marker_type(0x0601)).is_err());
    assert!(link("types/Child",&marker_type(0x0601)).unwrap_err().contains("цикл"));
    assert!(link("types/Mark",&interface("types/Mark","types/Child")).unwrap_err().contains("цикл"));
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

fn fabric_library(id: &str, alias: &str, path: &str) -> Vec<u8> {
    let descriptor = serde_json::json!({"schemaVersion":1, "id":id, "version":"1.0+build",
        "provides":[alias]}).to_string();
    let name = path.strip_suffix(".class").unwrap();
    zip(&[("fabric.mod.json", descriptor.as_bytes()), (path, &simple_class(name, false, 1))])
}

fn depending(name: &str, version: &str) -> Vec<u8> {
    let mut descriptor: serde_json::Value = serde_json::from_str(MOD).unwrap();
    descriptor["depends"] = serde_json::json!({(name):version});
    zip(&[("fabric.mod.json", descriptor.to_string().as_bytes()),
        ("probe/Good.class", &simple_class("probe/Good", true, 1))])
}

#[test]
fn libraries_are_separate_from_mods_and_only_satisfy_declared_compatible_requirements() {
    use mcsa_jar::{FabricStartup, Libraries};
    let mut libs = Libraries::default();
    let data = fabric_library("names", "previous_id", "probe/Unused.class");
    assert!(libs.register(depending("names","*")).unwrap().is_none());
    assert!(libs.register(data.clone()).unwrap().is_some());
    assert!(FabricStartup::translate_with_libraries(&data, &libs).is_err());
    for name in ["names", "previous_id"] {
        let jar = depending(name, ">=1.0-beta.3 <2");
        assert!(FabricStartup::translate(&jar).is_err());
        assert!(FabricStartup::translate_with_libraries(&jar, &libs).is_ok());
        let mismatch = FabricStartup::translate_with_libraries(&depending(name, ">=1.0.1"), &libs).err().unwrap();
        assert!(mismatch.contains(name) && mismatch.contains("найдена версия"));
    }
    let missing = FabricStartup::translate_with_libraries(&depending("absent", "*"), &libs).err().unwrap();
    assert!(missing.contains("good требует absent") && missing.contains("недоступна"));
    for (id, alias) in [("conflict", "previous_id"), ("names","newer"), ("previous_id","newer"),
                        ("conflict","names"), ("fabric-api","another"), ("minecraft","another")] {
        assert!(libs.register(fabric_library(id, alias, "probe/Unused.class")).is_err());
    }
    assert_eq!(libs.containers().count(), 1);
    assert!(libs.register(fabric_library("conflict", "newer", "probe/Unused.class")).is_ok());
}

#[test]
fn missing_dependencies_report_only_the_declared_archive_shape() {
    for (table, passive) in [(serde_json::json!({}), true), (serde_json::json!({"main":["test.Main"]}), false),
                             (serde_json::json!(false), false)] {
        for count in 0..=2 {
            let jars = (0..count).map(|i| serde_json::json!({"file":format!("private-{i}.jar")})).collect::<Vec<_>>();
            let doc = serde_json::json!({"schemaVersion":1,"id":"probe","version":"1", "entrypoints":table,
                "depends":{"missing":"=1.0"},"jars":jars}).to_string();
            let err = inspect(Fabric, &zip(&[("fabric.mod.json",doc.as_bytes())])).unwrap_err();
            assert!(err.contains("такая библиотека Fabric недоступна"), "{err}");
            assert_eq!(err.contains("точек входа нет"), passive);
            assert!(err.contains(&format!("объявлено вложенных JAR: {count}")));
            assert!(!err.contains("private-") && !err.contains("test.Main"));
        }
    }
}

#[test]
fn library_metadata_never_turns_a_rejected_mod_into_a_ready_library() {
    let mut libs = mcsa_jar::Libraries::default();
    let library = |key: &str, value: serde_json::Value| {
        let manifest = serde_json::json!({"schemaVersion":1, "id":"some_lib","version":"2",(key):value});
        zip(&[("fabric.mod.json", manifest.to_string().as_bytes()), ("probe/Data.class", b"unread")])
    };
    for (k,v) in [
        ("version",serde_json::json!("1.x")), ("version",serde_json::json!(">3.1")),
        ("environment", serde_json::json!("client")), ("mixins", serde_json::json!(["demo.json"])),
        ("jars", serde_json::json!([{"file":"another.jar"}])),
        ("languageAdapters", serde_json::json!({"a":"demo.Adapter"})),
        ("depends", serde_json::json!({"unknown":"*"})), ("accessWidener",serde_json::json!("w")),
        ("breaks",serde_json::json!({"another":"*"})),
    ] {
        assert!(libs.register(library(k,v)).is_err(), "{k}");
    }
    for value in [serde_json::json!(null), serde_json::json!([]), serde_json::json!({"client":["demo.Client"]}),
                  serde_json::json!({"main":[]}), serde_json::json!({"server": ["demo.Server"]})] {
        assert!(libs.register(library("entrypoints",value)).unwrap().is_none());
    }
    for path in ["java/lang/Math.class", "net/fabricmc/api/M.class", "org/bukkit/B.class",
                 "net/minecraft/A.class", "probe/../Thing.class"] {
        assert!(libs.register(fabric_library("bad","bad_lib",path)).is_err(), "{path}");
    }
    assert_eq!(libs.containers().count(), 0);
    assert!(libs.register(library("version", serde_json::json!("1.2.3"))).unwrap().is_some());
}

#[test]
fn incompatible_library_names_or_classes_do_not_replace_the_consumer() {
    use mcsa_jar::{FabricStartup, Libraries};
    let mut libs = Libraries::default();
    libs.register(fabric_library("names", "old_name", "probe/Good.class")).unwrap();
    let err = FabricStartup::translate_with_libraries(&depending("names","*"), &libs).err().unwrap();
    assert!(err.contains("повтор класса"), "{err}");
    // Без зависимости класс с таким же именем не попадает в программу.
    assert!(FabricStartup::translate_with_libraries(&depending("java","*"), &libs).is_ok());
    for (id, name) in [("good","old"),("renamed","good")] {
        let mut libs = Libraries::default();
        libs.register(fabric_library(id, name, "probe/Unused.class")).unwrap();
        assert!(FabricStartup::translate_with_libraries(&depending("java","*"), &libs).is_err());
    }
}

#[test]
fn external_libraries_share_one_catalog_limit_and_ids_survive_an_overflow() {
    let mut libs = mcsa_jar::Libraries::default();
    for i in 0..64 {
        let registered = libs.register(fabric_library(&format!("lib_{i}"), &format!("old_{i}"), "probe/Data.class"));
        assert!(registered.unwrap().is_some());
    }
    assert!(libs.register(fabric_library("extra","outside","probe/Data.class")).is_err());
    assert_eq!(libs.containers().count(), 64);
    assert!(mcsa_jar::FabricStartup::translate_with_libraries(&depending("lib_63","*"), &libs).is_ok());
}
