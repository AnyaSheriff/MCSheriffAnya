//! Только серверные точки входа. Неизвестные обязательные зависимости и
//! преобразования чужих классов нельзя молча пропускать.
use std::collections::BTreeSet;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use yaml_rust2::parser::{Event, Parser};

use crate::{Jar, MAX_DESCRIPTOR, Result, resource};
use crate::permissions::{Access, Permissions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Bukkit, Fabric }

impl Kind {
    pub fn label(self) -> &'static str {
        match self { Self::Bukkit => "Bukkit", Self::Fabric => "Fabric" }
    }
}

#[derive(Debug)]
pub struct Info {
    pub name: String,
    pub version: String,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct Command {
    pub name: String,
    pub level: u8,
    pub description: String,
    pub usage: String,
    pub(crate) primary: String,
    pub(crate) literal: bool,
    pub(crate) access: Access,
    pub(crate) permission: Option<String>,
}

impl Command {
    pub(crate) fn new(name: &str) -> Result<Self> {
        let name = id(name)?;
        Ok(Self {
            primary: name.clone(), name, level: 0, literal: false,
            access: Access::default(), permission: None,
            description: String::new(), usage: String::new(),
        })
    }

    pub fn allows(&self, level: u8) -> bool {
        level >= self.level && self.access.allows(level)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Init { Plugin, Main, Server, Mod }

pub(crate) struct Descriptor {
    pub info: Info,
    pub display_name: String,
    pub description: Option<String>,
    pub permissions: Permissions,
    pub entries: Vec<(String, Init)>,
    pub commands: Vec<Command>,
}

fn id(value: &str) -> Result<String> {
    if value.is_empty() || value.len() > 32
        || !value.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')) {
        return Err("идентификатор должен содержать 1–32 буквы a-z, цифры, _ или -".into());
    }
    Ok(value.to_ascii_lowercase())
}

fn scalar(value: &Value, key: &str) -> Result<String> {
    value[key].as_str().filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
        .map(str::to_owned).ok_or_else(|| format!("проверь поле {key}"))
}

fn class(value: &str) -> Result<String> {
    if value.len() > 256 || !value.split('.').all(|part| !part.is_empty()
        && part.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$'))) {
        return Err("ожидается полное имя класса точки входа".into());
    }
    Ok(value.replace('.', "/"))
}

// У plugin.yml бывают кавычки, комментарии, вложенные списки и короткие
// формы. Читаем YAML как поток, без развёртывания ссылок, якорей и тегов.
fn yaml(text: &str) -> Result<Value> {
    let mut parser = Parser::new_from_str(text);
    let mut budget = 4096;
    let mut next = || {
        if budget == 0 { return Err("слишком большой plugin.yml".to_string()); }
        budget -= 1;
        parser.next_token().map(|(event, _)| event).map_err(|e| e.to_string())
    };
    fn node(event: Event, next: &mut impl FnMut() -> Result<Event>, depth: usize) -> Result<Value> {
        if depth > 16 { return Err("слишком глубокая вложенность plugin.yml".into()); }
        match event {
            Event::Scalar(s, _, 0, None) => Ok(Value::String(s)),
            Event::SequenceStart(0, None) => {
                let mut a = Vec::new();
                loop {
                    let child = next()?;
                    if child == Event::SequenceEnd { return Ok(Value::Array(a)); }
                    a.push(node(child, next, depth + 1)?);
                }
            }
            Event::MappingStart(0, None) => {
                let mut map = Map::new();
                loop {
                    let key = next()?;
                    if key == Event::MappingEnd { return Ok(Value::Object(map)); }
                    let Event::Scalar(k, _, 0, None) = key else { return Err("ожидается строковый ключ YAML".into()) };
                    if map.insert(k, node(next()?, next, depth + 1)?).is_some() {
                        return Err("повтор ключа в plugin.yml".into());
                    }
                }
            }
            _ => Err("неподдерживаемая конструкция YAML".into()),
        }
    }
    if next()? != Event::StreamStart || next()? != Event::DocumentStart {
        return Err("пустой plugin.yml".into());
    }
    let root = node(next()?, &mut next, 0)?;
    if next()? != Event::DocumentEnd || next()? != Event::StreamEnd {
        return Err("нужен один документ YAML".into());
    }
    Ok(root)
}

fn present(v: &Value) -> bool {
    match v {
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::Null => false,
        _ => true,
    }
}

fn strings(v: &Value) -> Result<Vec<&str>> {
    match v {
        Value::String(s) => Ok(vec![s]),
        Value::Array(a) => a.iter().map(|s| s.as_str().ok_or_else(|| "ожидается строка".to_string())).collect(),
        Value::Null => Ok(Vec::new()),
        _ => Err("ожидается список строк".into()),
    }
}

fn bukkit(text: &str) -> Result<Descriptor> {
    let v = yaml(text)?;
    for key in ["depend", "libraries", "provides", "bootstrapper", "loader"] {
        if present(&v[key]) { return Err(format!("plugin.yml требует {key}")); }
    }
    let display_name = scalar(&v,"name")?;
    let info = Info { name: id(&display_name)?, version: scalar(&v,"version")?, kind: Kind::Bukkit };
    let permissions = Permissions::parse(&v)?;
    let entries = vec![(class(&scalar(&v,"main")?)?, Init::Plugin)];
    let mut commands = Vec::new();
    let mut used = BTreeSet::new();
    if let Some(value) = v.get("commands") {
        let specs = value.as_object().ok_or("поле commands должно быть словарём")?;
        for (name, spec) in specs {
            if !spec.is_object() && spec.as_str() != Some("") { return Err(format!("неверное описание команды {name}")); }
            let mut command = Command::new(name)?;
            command.description = spec["description"].as_str().unwrap_or("").to_string();
            command.usage = spec["usage"].as_str().unwrap_or("").to_string();
            command.access = permissions.command(spec)?;
            command.permission = spec.get("permission").and_then(Value::as_str).map(str::to_owned);
            command.level = command.access.min_level();
            for alias in std::iter::once(name.as_str()).chain(strings(&spec["aliases"])?) {
                command.name = id(alias)?;
                if commands.len() >= 64 || !used.insert(command.name.clone()) {
                    return Err(format!("повтор или превышен лимит команд ({alias})"));
                }
                commands.push(command.clone());
            }
        }
    }
    let description = v.get("description").and_then(Value::as_str).map(str::to_owned);
    Ok(Descriptor { info, display_name, description, permissions, entries, commands })
}

// При обычном чтении в Value последнее из одноимённых полей побеждает.
// Не допускаем неоднозначных зависимостей или точек входа, в том числе
// если один вариант ключа записан с Unicode-экранированием.
#[derive(Clone, Copy)]
struct Json(u8);

impl<'de> DeserializeSeed<'de> for Json {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> std::result::Result<Value, D::Error> {
        if self.0 > 16 { return Err(D::Error::custom("слишком глубокая вложенность JSON")); }
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Json {
    type Value = Value;
    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("ожидается значение JSON")
    }
    fn visit_bool<E>(self, v: bool) -> std::result::Result<Value, E> { Ok(v.into()) }
    fn visit_i64<E>(self, v: i64) -> std::result::Result<Value, E> { Ok(v.into()) }
    fn visit_u64<E>(self, v: u64) -> std::result::Result<Value, E> { Ok(v.into()) }
    fn visit_f64<E>(self, v: f64) -> std::result::Result<Value, E> { Ok(v.into()) }
    fn visit_str<E>(self, v: &str) -> std::result::Result<Value, E> { Ok(v.into()) }
    fn visit_unit<E>(self) -> std::result::Result<Value, E> { Ok(Value::Null) }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> std::result::Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(value) = a.next_element_seed(Json(self.0 + 1))? { items.push(value); }
        Ok(Value::Array(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Value, A::Error> {
        let mut items = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if items.contains_key(&key) { return Err(A::Error::custom("повтор ключа в fabric.mod.json")); }
            items.insert(key, map.next_value_seed(Json(self.0 + 1))?);
        }
        Ok(Value::Object(items))
    }
}

fn fabric(text: &str) -> Result<Descriptor> {
    let mut json = serde_json::Deserializer::from_str(text);
    let v = Json(0).deserialize(&mut json).and_then(|v| json.end().map(|()| v))
        .map_err(|e| format!("fabric.mod.json ({e})"))?;
    if v["schemaVersion"].as_u64() != Some(1) { return Err("ожидается schemaVersion 1".into()); }
    // Схема 1 https://wiki.fabricmc.net/documentation:fabric_mod_json_spec
    // Имя мода проверяем без преобразования регистра, отдельно от команд Bukkit.
    let name = scalar(&v, "id")?;
    if !(2..=64).contains(&name.len()) || !name.as_bytes()[0].is_ascii_lowercase()
        || !name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-')) {
        return Err("id мода Fabric должен начинаться с a-z и содержать 2–64 символа a-z, 0-9, _ или -".into());
    }
    let info = Info { name, version: scalar(&v, "version")?, kind: Kind::Fabric };
    // Псевдонимы требуют отдельной проверки конфликтов и поиска по каждому id.
    if let Some(aliases) = v.get("provides")
        && !matches!(aliases, Value::Array(names) if names.is_empty()) {
        return Err("псевдонимы Fabric в поле provides пока не поддерживаются".into());
    }
    match v.get("environment") {
        None => (),
        Some(e) if matches!(e.as_str(), Some("*" | "server")) => (),
        _ => return Err("клиентский или неизвестный environment".into()),
    }
    for key in ["mixins","accessWidener","jars","languageAdapters","breaks"] {
        if present(&v[key]) { return Err(format!("Fabric требует {key}, эта возможность не поддерживается")); }
    }
    if let Some(requires) = v.get("depends") {
        for (name, value) in requires.as_object().ok_or("неверное поле depends")? {
            let versions = strings(value)?;
            let ok = match name.as_str() {
                "minecraft" => versions.iter().any(|s| matches!(*s, "*" | "1.21.11" | "=1.21.11" | "~1.21.11" | "26.3" | "=26.3" | "~26.3")),
                "java" => versions.iter().any(|s| matches!(*s, "*" | ">=17" | ">=21" | ">=25")),
                "fabricloader" | "fabric-api" | "fabric-api-base" | "fabric-lifecycle-events-v1" | "fabric-entity-events-v1" |
                "fabric-networking-api-v1" | "fabric-command-api-v2" | "fabric-events-interaction-v0" => versions.contains(&"*"),
                _ => false,
            };
            if !ok { return Err(format!("неподдерживаемая зависимость Fabric {name} {value}")); }
        }
    }
    let table = v["entrypoints"].as_object().ok_or("отсутствуют точки входа Fabric")?;
    if let Some(other) = table.keys().find(|k| !matches!(k.as_str(), "main"|"server"|"mcsa"|"client")) {
        return Err(format!("неподдерживаемая точка входа Fabric {other}"));
    }
    let mut entries = Vec::new();
    for (key, kind) in [("main",Init::Main),("server",Init::Server),("mcsa",Init::Mod)] {
        let Some(row) = table.get(key) else { continue };
        for item in row.as_array().ok_or("ожидается список точек входа")? {
            let name = match item {
                Value::String(s) => s.clone(),
                Value::Object(_) if item.get("adapter").is_none() || item["adapter"] == "default" => scalar(item,"value")?,
                _ => return Err("неподдерживаемый адаптер Fabric".into()),
            };
            if entries.len() >= 8 { return Err("слишком много точек входа".into()); }
            entries.push((class(&name)?, kind));
        }
    }
    if entries.is_empty() { return Err("нет серверной точки входа Fabric".into()); }
    let display_name = if v.get("name").is_some() { scalar(&v, "name")? } else { info.name.clone() };
    let description = match v.get("description") {
        Some(Value::String(s)) if s.len() <= crate::runtime::MAX_STRING => Some(s.clone()),
        Some(_) => return Err("некорректное описание мода".into()),
        None => None,
    };
    Ok(Descriptor { display_name, info, description,
        permissions: Permissions::default(), entries, commands: vec![] })
}

pub(crate) fn read(jar: &mut Jar<'_>, kind: Kind) -> Result<Descriptor> {
    let b = jar.index_for_name("plugin.yml").is_some();
    let f = jar.index_for_name("fabric.mod.json").is_some();
    let name = match (kind, b, f) {
        (_,true,true) => return Err("неоднозначный JAR с двумя описаниями".into()),
        (Kind::Bukkit,true,_) => "plugin.yml",
        (Kind::Fabric,_,true) => "fabric.mod.json",
        (Kind::Bukkit,_,true) => return Err("перенеси мод Fabric в mods/".into()),
        (Kind::Fabric,true,_) => return Err("перенеси плагин Bukkit в plugins/".into()),
        (Kind::Fabric,_,_) => return Err("нет fabric.mod.json".into()),
        _ => return Err("нет plugin.yml".into()),
    };
    let bytes = resource(jar, name, MAX_DESCRIPTOR)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| format!("{name} должен быть в UTF-8"))?;
    let text = text.trim_start_matches('\u{feff}');
    match kind { Kind::Bukkit => bukkit(text), Kind::Fabric => fabric(text) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest(name: &str) -> Value {
        json!({"schemaVersion": 1, "id": name, "version": "1", "entrypoints": {"main": ["probe.Main"]}})
    }

    #[test]
    fn fabric_ids_follow_schema_one_without_bukkit_case_folding() {
        for name in ["a0", "valid-mod_2", &"z".repeat(64)] {
            assert_eq!(fabric(&manifest(name).to_string()).unwrap().info.name, name);
        }
        for name in ["", "a", "9a", "_a", "-a", "Ab", "aB", "a.b", "a b", "aб", &"z".repeat(65)] {
            assert!(fabric(&manifest(name).to_string()).is_err(), "{name:?}");
        }
        assert_eq!(Command::new("MixedCase").unwrap().name, "mixedcase");
    }

    #[test]
    fn fabric_aliases_cannot_be_silently_ignored() {
        let mut v = manifest("sample");
        v["provides"] = json!([]);
        assert!(fabric(&v.to_string()).is_ok());
        for aliases in [json!(["other"]), json!("other"), json!({}), Value::Null] {
            v["provides"] = aliases;
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("provides")));
        }
    }

    #[test]
    fn fabric_api_base_only_accepts_a_wildcard_requirement() {
        let mut v = manifest("sample");
        for version in [json!("*"), json!(["1.2", "*"])] {
            v["depends"] = json!({"fabric-api-base": version});
            assert!(fabric(&v.to_string()).is_ok());
        }
        for dependency in [json!({"fabric-api-base": ">=1.2"}), json!({"fabric-api-base": []}),
            json!({"fabric-api-base": "*", "unknown": "*"})] {
            v["depends"] = dependency;
            assert!(fabric(&v.to_string()).is_err());
        }
    }
}
