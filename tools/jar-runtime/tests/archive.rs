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
