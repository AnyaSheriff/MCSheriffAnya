//! Контейнер Fabric без собственного кода. Сначала проверяем всю группу,
//! затем отдаём вложенные моды обычному загрузчику в порядке объявления.
use std::collections::BTreeSet;

use crate::{Jar, Kind, MAX_DESCRIPTOR, MAX_ENTRIES, Result, archive, resource};

const MAX_CHILD_BYTES: usize = 4 * 1024 * 1024;

fn check_paths(jar: &Jar<'_>, declared: Option<&BTreeSet<&str>>) -> Result<()> {
    // У библиотек считаем только используемые классы при связывании.
    // Лимит программы вместе с библиотеками проверяют loader и library.
    for path in jar.file_names() {
        let name = path.strip_suffix('/').unwrap_or(path);
        if name.len() > 512 || name.contains(['\\', ':']) || name.chars().any(char::is_control)
            || name.split('/').any(|p| matches!(p, "" | "." | "..")) {
            return Err("недопустимый путь в контейнере Fabric".into());
        }
        let lower = name.to_ascii_lowercase();
        if matches!(lower.as_str(), "plugin.yml" | "paper-plugin.yml" | "quilt.mod.json"
            | "meta-inf/mods.toml" | "meta-inf/neoforge.mods.toml")
            || (lower == "fabric.mod.json" && path != "fabric.mod.json") {
            return Err("неоднозначное описание мода в контейнере Fabric".into());
        }
        if lower.ends_with(".jar") && !declared.is_some_and(|paths| paths.contains(path)) {
            return Err("необъявленный JAR или второй уровень вложенности Fabric".into());
        }
        if lower.ends_with(".class") && declared.is_some() {
            return Err("у контейнера Fabric есть собственные классы".into());
        }
    }
    Ok(())
}

fn check_child(jar: &mut Jar<'_>, ids: &mut BTreeSet<String>, requires: &mut serde_json::Map<String, serde_json::Value>) -> Result<()> {
    let data = resource(jar, "fabric.mod.json", MAX_DESCRIPTOR)?;
    let text = std::str::from_utf8(&data).map_err(|_| "fabric.mod.json должен быть в UTF-8")?;
    let (names, version) = crate::descriptor::child_ids(text)?;
    for id in names {
        if !ids.insert(id.clone()) { return Err(format!("повтор id или provides в контейнере Fabric: {id}")); }
        if let Some(req) = requires.remove(&id) && !crate::version::supports_library(&version, &req) {
            return Err(format!("контейнер требует {id} {req}, найдена версия {version}"));
        }
    }
    check_paths(jar, None)
}

/// Возвращает пары (путь в контейнере, содержимое JAR). `None` означает,
/// что файл следует проверить обычным способом как одиночный мод или библиотеку.
pub fn fabric_bundle(bytes: &[u8]) -> Result<Option<Vec<BundleMember>>> {
    let mut jar = crate::root_archive(bytes, Kind::Fabric)?;
    let Some(crate::descriptor::Bundle { root, paths, mut child_requires }) = crate::descriptor::bundle(&mut jar)? else { return Ok(None) };
    let mut entries_left = MAX_ENTRIES.checked_sub(jar.len()).ok_or("больше 4096 записей в контейнере Fabric")?;
    let mut bytes_left = MAX_CHILD_BYTES;
    let declared = paths.iter().map(String::as_str).collect();
    check_paths(&jar, Some(&declared))?;
    let mut ids = BTreeSet::from([root.info.name]);
    ids.extend(root.provides.iter().map(ToString::to_string));
    let mut mods = Vec::with_capacity(paths.len());
    for path in paths {
        let context = |e: String| format!("jars {path} ({e})");
        let data = resource(&mut jar, &path, bytes_left).map_err(context)?;
        bytes_left -= data.len();
        let mut child = archive(&data, entries_left).map_err(context)?;
        entries_left -= child.len();
        check_child(&mut child, &mut ids, &mut child_requires).map_err(context)?;
        mods.push((path, data));
    }
    if let Some((id, req)) = child_requires.iter().next() {
        return Err(format!("контейнер требует {id} {req}, вложенный мод не предоставляет этот id"));
    }
    Ok(Some(mods))
}

type BundleMember = (String, Vec<u8>);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    fn pack(meta: Value, files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        if !meta.is_null() {
            zip.start_file("fabric.mod.json", options).unwrap();
            zip.write_all(meta.to_string().as_bytes()).unwrap();
        }
        for &(name, data) in files {
            zip.start_file(name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn meta(id: &str) -> Value { json!({"schemaVersion":1,"id":id,"version":"1"}) }

    fn root() -> Value {
        let mut v = meta("group");
        v["jars"] = json!([{"file":"z.jar"},{"file":"a.jar"}]);
        v
    }

    fn pair(z: &[u8], a: &[u8]) -> Vec<u8> { pack(root(), &[("a.jar", a), ("z.jar", z)]) }

    #[test]
    fn single_child_dependency_checks_version_without_providing_a_library() {
        let mut inner = meta("child");
        inner["version"] = json!("1.7.11");
        inner["provides"] = json!(["alias"]);
        inner["entrypoints"] = json!({"main":["test.Main"]});
        inner["mixins"] = json!(["server.json"]);
        let child = pack(inner, &[]);
        let wrap = |depends: Value| {
            let mut outer = meta("distribution");
            outer["jars"] = json!([{"file":"child.jar"}]);
            outer["depends"] = depends;
            fabric_bundle(&pack(outer, &[("child.jar", &child)]))
        };
        let children = wrap(json!({"child":"=1.7.11","alias":">=1.7 <2","java":">=21"})).unwrap().unwrap();
        assert_eq!(children.len(), 1);
        assert!(crate::inspect(Kind::Fabric, &children[0].1).unwrap_err().contains("требует Mixin"));
        for deps in [json!({"child":"=1.7.12"}), json!({"alias":false}), json!({"other":"*"}),
                     json!({"java":">=26"}), json!({"fabric-api":"1"}), json!({"distribution":"2"})] {
            assert!(wrap(deps).is_err());
        }
    }

    #[test]
    fn only_passive_containers_in_declaration_order() {
        let z = pack(meta("zulu"), &[]);
        let mut active = root();
        active["entrypoints"] = json!({"main":["test.Main"]});
        assert!(fabric_bundle(&pack(active, &[])).unwrap().is_none());
        assert!(fabric_bundle(&z).unwrap().is_none());
        let a = pack(meta("alpha"), &[("test/Main.class", b"stub")]);
        assert_eq!(fabric_bundle(&pair(&z, &a)).unwrap().unwrap(), [("z.jar".to_owned(), z), ("a.jar".to_owned(), a)]);
    }

    #[test]
    fn rejects_ambiguous_mixed_and_recursive_groups() {
        let z = pack(meta("zulu"), &[]);
        let mut alias = meta("alpha");
        alias["provides"] = json!(["zulu"]);
        let mut nested = meta("alpha");
        nested["jars"] = json!([{"file":"missing.jar"}]);
        for a in [z.clone(), pack(meta("group"), &[]), pack(alias, &[]), pack(nested, &[]),
            pack(Value::Null, &[("Plain.class", b"")]), pack(meta("alpha"), &[("plugin.yml", b"")]),
            pack(meta("alpha"), &[("hidden.jar", &z)]), pack(meta("alpha"), &[("../escape", b"")])] {
            assert!(fabric_bundle(&pair(&z, &a)).is_err());
        }
        let a = pack(meta("alpha"), &[]);
        for extra in ["Main.class", "hidden.jar", "quilt.mod.json"] {
            assert!(fabric_bundle(&pack(root(), &[("a.jar", &a), ("z.jar", &z), (extra, b"")])).is_err());
        }
    }

    #[test]
    fn classes_are_per_program_but_resources_are_shared_by_siblings_and_root() {
        let z = pack(meta("zulu"), &[("Z.class", b"")]);
        let limit = MAX_ENTRIES - 6;
        let names: Vec<_> = (0..=limit).map(|i| format!("A{i}.class")).collect();
        let files: Vec<_> = names.iter().map(|n| (n.as_str(), &[][..])).collect();
        assert!(fabric_bundle(&pair(&z, &pack(meta("alpha"), &files[..limit]))).unwrap().is_some());
        assert!(fabric_bundle(&pair(&z, &pack(meta("alpha"), &files))).is_err());
        let mut active = meta("active");
        active["entrypoints"] = json!({"main":["test.Main"]});
        let raw = pair(&z, &pack(active, &files[..crate::MAX_CLASSES + 1]));
        let children = fabric_bundle(&raw).unwrap().unwrap();
        assert!(crate::check(Kind::Fabric, &children[1].1).unwrap_err().contains("1–128"));
        let big = vec![0; MAX_CHILD_BYTES / 2];
        let a = pack(meta("alpha"), &[("data", &big)]);
        let b = pack(meta("bravo"), &[("data", &big)]);
        assert!(fabric_bundle(&pair(&a, &b)).is_err());
    }
}
