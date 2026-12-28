//! Только серверные точки входа. Неизвестные обязательные зависимости и
//! преобразования чужих классов нельзя молча пропускать.
use std::collections::BTreeSet;
use std::sync::Arc;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use yaml_rust2::parser::{Event, Parser};

use crate::{Jar, MAX_DESCRIPTOR, Result, Text, resource};
use crate::permissions::{Access, Permissions};

mod mixin;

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

    /// Первичное имя общее для команды и всех её псевдонимов.
    pub fn primary(&self) -> &str { &self.primary }
    pub fn permission(&self) -> Option<&str> { self.permission.as_deref() }

    pub fn allows(&self, level: u8) -> bool {
        level >= self.level && self.access.allows(level)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Init { Plugin, Main, Server, Mod }

pub(crate) struct Descriptor {
    pub observer_classes: Vec<String>,
    pub observers: Vec<(crate::class::Member, bool)>,
    pub info: Info,
    pub display_name: String,
    pub description: Option<String>,
    pub licenses: Arc<[Text]>,
    pub provides: Arc<[Text]>,
    pub authors: Arc<[Text]>,
    pub contributors: Arc<[Text]>,
    pub custom_keys: Arc<[Text]>,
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
    if present(&v["depend"]) {
        // Показываем только проверенные имена. Не притворяемся, что зависимость загружена.
        let names = strings(&v["depend"])?.into_iter().map(id).collect::<Result<Vec<_>>>()?;
        return Err(format!("plugin.yml требует depend ({})", names.join(", ")));
    }
    for key in ["libraries", "provides", "bootstrapper", "loader"] {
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
    Ok(Descriptor { observer_classes: vec![], observers: vec![], info, display_name, description, licenses: Arc::default(), provides: Arc::default(),
        authors: Arc::default(), contributors: Arc::default(), custom_keys: Arc::default(),
        permissions, entries, commands })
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
            if items.contains_key(&key) { return Err(A::Error::custom("повтор ключа в JSON")); }
            items.insert(key, map.next_value_seed(Json(self.0 + 1))?);
        }
        Ok(Value::Object(items))
    }
}

// https://wiki.fabricmc.net/documentation:fabric_mod_json_spec
// Сохраняем строки целиком, в порядке объявления. Отсутствие поля не
// даёт права подставлять лицензию самого сервера.
fn licenses(field: Option<&Value>) -> Result<Arc<[Text]>> {
    let entries = match field {
        None => return Ok(Arc::default()),
        Some(s @ Value::String(_)) => std::slice::from_ref(s),
        Some(Value::Array(items)) if items.len() <= crate::api::collections::LIMIT => items.as_slice(),
        _ => return Err(format!("поле license должно содержать строку или до {} строк", crate::api::collections::LIMIT)),
    };
    entries.iter().map(|item| {
        item.as_str().filter(|s| s.len() <= crate::runtime::MAX_STRING)
            .map(Text::from).ok_or_else(|| "некорректная строка в поле license".to_string())
    }).collect()
}

// В UTF-8 число байтов не меньше числа кодовых единиц UTF-16.
fn metadata_text(s: &str) -> bool {
    s.len() <= crate::runtime::MAX_STRING && !s.chars().any(char::is_control)
}

fn people(v: &Value, key: &str) -> Result<Arc<[Text]>> {
    let Some(field) = v.get(key) else { return Ok(Arc::default()); };
    let limit = crate::api::collections::LIMIT;
    let items = field.as_array().filter(|a| a.len() <= limit)
        .ok_or_else(|| format!("поле {key} должно содержать список до {limit} имён"))?;
    items.iter().enumerate().map(|(i, item)| {
        let invalid = || format!("некорректное имя в {key}[{i}]");
        let name = if let Some(raw) = item.as_str() {
            if !metadata_text(raw) { return Err(invalid()); }
            // Снимаем контакты с конца только у строковой записи «имя <email> (url)».
            let mut name = raw.trim();
            for (open, close) in [('(', ')'), ('<', '>')] {
                if let Some((prefix, _)) = name.strip_suffix(close).and_then(|s| s.rsplit_once(open)) {
                    name = prefix.trim_end();
                }
            }
            name
        } else {
            item.get("name").and_then(Value::as_str).filter(|s| metadata_text(s)).ok_or_else(invalid)?
        };
        if name.trim().is_empty() { return Err(invalid()); }
        Ok(Text::from(name))
    }).collect()
}

fn custom_keys(field: Option<&Value>) -> Result<Arc<[Text]>> {
    // Старые описания с массивом в custom уже загружались. У массива нет именных ключей.
    let Some(map) = field.and_then(Value::as_object) else { return Ok(Arc::default()); };
    let limit = crate::api::collections::LIMIT;
    if map.len() > limit { return Err(format!("в поле custom допустимо до {limit} ключей")); }
    // Повторы уже отклонены в Json::visit_map. Значение null тоже имеет ключ.
    let mut keys = Vec::with_capacity(map.len());
    for key in map.keys() {
        if !metadata_text(key) { return Err("некорректный ключ в custom".into()); }
        keys.push(Text::from(key.as_str()));
    }
    keys.sort_unstable();
    Ok(keys.into())
}

// https://wiki.fabricmc.net/documentation:fabric_mod_json_spec
// Для id и provides действуют одни правила. Регистр не меняем.
fn validate_fabric_id(name: &str) -> Result<()> {
    if !(2..=64).contains(&name.len()) || !name.as_bytes()[0].is_ascii_lowercase()
        || !name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-')) {
        return Err("id мода Fabric должен начинаться с a-z и содержать 2–64 символа a-z, 0-9, _ или -".into());
    }
    if matches!(name, "minecraft" | "java" | "fabricloader") {
        return Err(format!("зарезервированный id Fabric ({name})"));
    }
    Ok(())
}

// https://wiki.fabricmc.net/documentation:fabric_mod_json
// Псевдонимы не дают моду права выдавать себя за API, которое поддерживает ядро.
fn provides(field: Option<&Value>, primary: &str) -> Result<Arc<[Text]>> {
    let Some(field) = field else { return Ok(Arc::default()); };
    let limit = crate::api::collections::LIMIT;
    let names = field.as_array().filter(|a| a.len() <= limit)
        .ok_or_else(|| format!("поле provides должно содержать список до {limit} id"))?;
    let mut ids = BTreeSet::new();
    names.iter().map(|value| {
        let name = value.as_str().ok_or("поле provides должно содержать только строки")?;
        validate_fabric_id(name).map_err(|e| format!("provides — {e}"))?;
        if crate::version::fabric_api_module(name) { return Err(format!("зарезервированный id в provides ({name})")); }
        if name == primary || !ids.insert(name) { return Err(format!("повтор id в provides ({name})")); }
        Ok(Text::from(name))
    }).collect()
}

// https://wiki.fabricmc.net/documentation:fabric_mod_json_spec — NestedJarEntry.
// Только явные относительные пути. Никакого поиска на диске или по суффиксу.
fn libraries(field: Option<&Value>) -> Result<Vec<String>> {
    let Some(field) = field else { return Ok(Vec::new()) };
    let entries = field.as_array().ok_or("поле jars должно быть массивом")?;
    // У каждого файла должен быть хотя бы один класс. Общие лимиты на
    // число классов, размер кода и распакованные библиотеки остаются в loader.
    if entries.len() > 64 { return Err("в поле jars больше 64 библиотек".into()); }
    let mut paths = Vec::new();
    for item in entries {
        let entry = item.as_object().filter(|o| o.len() == 1)
            .ok_or("ожидается объект jars с единственным полем file")?;
        let name = entry.get("file").and_then(Value::as_str)
            .ok_or("ожидается строка в jars[].file")?;
        if name.len() > 256 || !name.ends_with(".jar") || name.rsplit('/').next() == Some(".jar")
            || !name.split('/').all(|part| !matches!(part, "" | "." | "..")
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'+'))) {
            return Err("недопустимый относительный путь в jars[].file".into());
        }
        if paths.iter().any(|path| path == name) {
            return Err(format!("повтор пути в jars ({name})"));
        }
        paths.push(name.to_owned());
    }
    Ok(paths)
}

// Fabric, схема 1. Строка или объект без environment относятся и к серверу.
// Для общего файла дополнительно проверяем стороны внутри самой конфигурации.
// https://docs.fabricmc.net/1.21.11/develop/getting-started/project-structure
fn check_mixins(field: Option<&Value>, mut jar: Option<&mut Jar<'_>>, library: bool, observers: &mut Vec<String>) -> Result<()> {
    let Some(value) = field else { return Ok(()) };
    let entries = value.as_array().ok_or("в fabric.mod.json поле mixins должно быть списком")?;
    let mut budget = 256 * 1024;
    let mut checked = BTreeSet::new();
    for (i, entry) in entries.iter().enumerate() {
        let (config, environment) = match entry {
            Value::String(path) => (path.as_str(), None),
            Value::Object(fields) => {
                if fields.keys().any(|key| !matches!(key.as_str(), "config" | "environment")) {
                    return Err(format!("у mixins[{i}] допустимы только поля config и environment"));
                }
                let path = fields.get("config").and_then(Value::as_str)
                    .ok_or_else(|| format!("в mixins[{i}].config требуется имя файла"))?;
                (path, fields.get("environment"))
            }
            _ => return Err(format!("в mixins[{i}] требуется имя файла или объект с полем config")),
        };
        // Только точный путь внутри того же архива, без поиска на диске.
        if config.contains(['\\', ':']) || config.chars().any(char::is_control)
            || config.split('/').any(|s| matches!(s, "" | "." | "..") || s.trim() != s) {
            return Err(format!("в mixins[{i}].config нужен относительный путь к файлу внутри мода"));
        }
        match environment {
            Some(Value::String(s)) if s == "client" => continue,
            None => (),
            Some(Value::String(s)) if matches!(s.as_str(), "*" | "server") => (),
            _ => return Err(format!("в mixins[{i}].environment ожидается строка client, server или *")),
        }
        if !checked.insert(config) { return Err(format!("повтор mixins[{i}].config")); }
        let scope = if environment.is_none() { " без environment" } else { "" };
        let blocked = || format!("mixins[{i}]{scope} требует Mixin на сервере, это пока не поддерживается");
        let Some(archive) = jar.as_deref_mut() else { return Err(blocked()); };
        if checked.len() > 64 || config.len() > 256 || !config.ends_with(".json") {
            return Err(format!("{} (ожидается до 64 конфигураций JSON с путями до 256 байт)", blocked()));
        }
        let data = resource(archive, config, budget.min(MAX_DESCRIPTOR))
            .map_err(|e| format!("{} ({e})", blocked()))?;
        budget -= data.len();
        let text = std::str::from_utf8(&data).map_err(|_| format!("{} ({config}: нужен UTF-8)", blocked()))?;
        let text = text.trim_start_matches('\u{feff}');
        if let Some(settings) = mixin::server_config(text)
            .map_err(|e| format!("{} ({config}: {e})", blocked()))? {
            if library { return Err(format!("{} (библиотека или контейнер без точек входа)", blocked())); }
            let owners = mixin::observer_classes(&settings, observers).map_err(|e| format!("{} ({e})", blocked()))?;
            for owner in &owners {
                if archive.index_for_name(&format!("{owner}.class")).is_none() {
                    return Err(format!("{} (не найден класс {owner})", blocked()));
                }
            }
            observers.extend(owners);
        }
    }
    Ok(())
}

fn fabric_json(text: &str) -> Result<Value> {
    let mut json = serde_json::Deserializer::from_str(text);
    let v = Json(0).deserialize(&mut json).and_then(|v| json.end().map(|()| v))
        .map_err(|e| format!("fabric.mod.json ({e})"))?;
    if v["schemaVersion"].as_u64() != Some(1) { return Err("ожидается schemaVersion 1".into()); }
    Ok(v)
}

pub(crate) fn child_ids(text: &str) -> Result<(Vec<String>, String)> {
    let v = fabric_json(text.trim_start_matches('\u{feff}'))?;
    if !libraries(v.get("jars"))?.is_empty() { return Err("второй уровень jars в контейнере Fabric".into()); }
    let id = scalar(&v, "id")?;
    validate_fabric_id(&id)?;
    let aliases = provides(v.get("provides"), &id)?;
    Ok((std::iter::once(id).chain(aliases.iter().map(ToString::to_string)).collect(), scalar(&v, "version")?))
}

// Поле entrypoints в схеме Fabric 1 необязательно. Без точек входа JAR
// можно предложить в качестве библиотеки или контейнера.
fn passive_manifest(jar: &mut Jar<'_>) -> Result<Option<Value>> {
    if jar.index_for_name("fabric.mod.json").is_none() { return Ok(None); }
    if jar.index_for_name("plugin.yml").is_some() {
        return Err("неоднозначный JAR с двумя описаниями".into());
    }
    let bytes = resource(jar, "fabric.mod.json", MAX_DESCRIPTOR)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "fabric.mod.json должен быть в UTF-8")?;
    passive_json(text.trim_start_matches('\u{feff}'))
}

fn passive_entries(v: &Value) -> bool {
    v.get("entrypoints").is_none_or(|table| table.as_object().is_some_and(|map| map.is_empty()))
}

fn passive_json(text: &str) -> Result<Option<Value>> {
    let v = fabric_json(text)?;
    Ok(passive_entries(&v).then_some(v))
}

pub(crate) fn library(jar: &mut Jar<'_>) -> Result<Option<Descriptor>> {
    let Some(v) = passive_manifest(jar)? else { return Ok(None) };
    let (descriptor, nested) = fabric_fields(&v, true, &crate::Libraries::default(), &mut Vec::new(), Some(jar))?;
    if !nested.is_empty() { return Err("внешняя библиотека не должна требовать вложенных JAR".into()); }
    Ok(Some(descriptor))
}

pub(crate) struct Bundle {
    pub root: Descriptor,
    pub paths: Vec<String>,
    pub child_requires: Map<String, Value>,
}

pub(crate) fn bundle(jar: &mut Jar<'_>) -> Result<Option<Bundle>> {
    let Some(mut v) = passive_manifest(jar)? else { return Ok(None) };
    // У оболочки с единственным модом можно проверить зависимость по его
    // описанию. Других точек входа у неё нет: отказ мода остановит всю группу.
    // Не публикуем найденный id как доступную библиотеку для остальных модов.
    let mut child_requires = Map::new();
    if v["jars"].as_array().is_some_and(|j| j.len() == 1) && v["depends"].is_object() {
        let primary = scalar(&v, "id")?;
        let aliases = provides(v.get("provides"), &primary)?;
        if let Some(deps) = v["depends"].as_object_mut() {
            for (id, req) in std::mem::take(deps) {
                if matches!(id.as_str(), "minecraft" | "java" | "fabricloader") || crate::version::fabric_api_module(&id)
                    || id == primary || aliases.iter().any(|a| a.as_ref() == id) {
                    deps.insert(id, req);
                } else {
                    validate_fabric_id(&id)?;
                    child_requires.insert(id, req);
                }
            }
        }
    }
    Ok(bundle_fields(&v, Some(jar))?.map(|(root, paths)| Bundle { root, paths, child_requires }))
}

fn bundle_fields(v: &Value, jar: Option<&mut Jar<'_>>) -> Result<Option<(Descriptor, Vec<String>)>> {
    if v.get("jars").is_none_or(|j| j.as_array().is_some_and(Vec::is_empty)) {
        return Ok(None);
    }
    // Вложенные моды пока не могут удовлетворять зависимости контейнера.
    fabric_fields(v, true, &crate::Libraries::default(), &mut Vec::new(), jar).map(Some)
}

#[cfg(test)]
fn fabric(text: &str) -> Result<(Descriptor, Vec<String>)> {
    fabric_fields(&fabric_json(text)?, false, &crate::Libraries::default(), &mut Vec::new(), None)
}

fn fabric_fields(v: &Value, library: bool, available: &crate::Libraries, required: &mut Vec<usize>, jar: Option<&mut Jar<'_>>)
    -> Result<(Descriptor, Vec<String>)> {
    let name = scalar(v, "id")?;
    validate_fabric_id(&name)?;
    let provides = provides(v.get("provides"), &name)?;
    let info = Info { name, version: scalar(v, "version")?, kind: Kind::Fabric };
    match v.get("environment") {
        None => (),
        Some(e) if matches!(e.as_str(), Some("*" | "server")) => (),
        Some(Value::String(e)) if e == "client" =>
            return Err("клиентский мод Fabric (environment=client) не загружается на выделенном сервере".into()),
        _ => return Err("неподдерживаемое поле environment мода Fabric".into()),
    }
    let libraries = libraries(v.get("jars"))?;
    let mut observer_classes = Vec::new();
    check_mixins(v.get("mixins"), jar, library, &mut observer_classes)?;
    // У accessWidener нет допустимой пустой формы. Для словарей разрешаем
    // только отсутствие поля или пустой объект, без подмены на null и [].
    if v.get("accessWidener").is_some() {
        return Err("Fabric требует accessWidener, эта возможность не поддерживается".into());
    }
    for key in ["languageAdapters","breaks"] {
        if let Some(field) = v.get(key) {
            let map = field.as_object().ok_or_else(|| format!("поле {key} должно быть словарём"))?;
            if !map.is_empty() { return Err(format!("Fabric требует {key}, эта возможность не поддерживается")); }
        }
    }
    if let Some(requires) = v.get("depends") {
        for (name, value) in requires.as_object().ok_or("неверное поле depends")? {
            if crate::version::supports(name, value) { continue; }
            if matches!(name.as_str(), "minecraft" | "java" | "fabricloader")
                || crate::version::fabric_api_module(name) {
                return Err(format!("условие {name} {value} несовместимо с профилем Fabric"));
            }
            validate_fabric_id(name)?;
            // Свой id и provides видны при инициализации через FabricLoader.
            // [проверить] Самозависимость сверяем с версией самого контейнера.
            if name == &info.name || provides.iter().any(|id| id.as_ref() == name) {
                if crate::version::supports_library(&info.version, value) { continue; }
                return Err(format!("{} требует собственный id {name} {value}, указана версия {}",
                    info.name, info.version));
            }
            let Some((index, version)) = available.provider(name) else {
                // Сведения о структуре описания, без имён и содержимого вложений.
                // Наличие вложенного файла само по себе не подтверждает зависимость.
                let entries = if passive_entries(v) { "точек входа нет" }
                    else { "поле entrypoints непустое или неверного типа" };
                return Err(format!("{} требует {name} {value}, такая библиотека Fabric недоступна \
                    ({entries}; объявлено вложенных JAR: {})", info.name, libraries.len()));
            };
            if !crate::version::supports_library(version, value) {
                return Err(format!("{} требует {name} {value}, найдена версия {version}", info.name));
            }
            if !required.contains(&index) { required.push(index); }
        }
    }
    let entries = if library { Vec::new() } else { server_entries(v)? };
    let display_name = if v.get("name").is_some() { scalar(v, "name")? } else { info.name.clone() };
    let description = match v.get("description") {
        Some(Value::String(s)) if s.len() <= crate::runtime::MAX_STRING => Some(s.clone()),
        Some(_) => return Err("некорректное описание мода".into()),
        None => None,
    };
    Ok((Descriptor { observer_classes, observers: vec![], display_name, info, description, licenses: licenses(v.get("license"))?, provides,
        authors: people(v, "authors")?, contributors: people(v, "contributors")?, custom_keys: custom_keys(v.get("custom"))?,
        permissions: Permissions::default(), entries, commands: vec![] }, libraries))
}

fn server_entries(v: &Value) -> Result<Vec<(String, Init)>> {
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
    Ok(entries)
}

pub(crate) fn read(jar: &mut Jar<'_>, kind: Kind, available: &crate::Libraries, required: &mut Vec<usize>)
    -> Result<(Descriptor, Vec<String>)> {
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
    match kind {
        Kind::Bukkit => Ok((bukkit(text)?, Vec::new())),
        Kind::Fabric => fabric_fields(&fabric_json(text)?, false, available, required, Some(jar)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bukkit_shows_required_plugins_without_enabling_the_dependent_jar() {
        let missing = bukkit("name: Sample\ndepend: [Maps, Other]\n").err().unwrap();
        assert_eq!(missing, "plugin.yml требует depend (maps, other)");
        let invalid = bukkit("depend: ['../invalid']\n").err().unwrap();
        assert!(!invalid.contains("../invalid"));
    }

    fn manifest(name: &str) -> Value {
        json!({"schemaVersion": 1, "id": name, "version": "1", "entrypoints": {"main": ["probe.Main"]}})
    }

    #[test]
    fn bundle_requires_no_entrypoints_and_nonempty_jars() {
        let mut v = manifest("container");
        v["jars"] = json!([{"file":"second.jar"}, {"file":"first.jar"}]);
        for entries in [v["entrypoints"].clone(), json!({"client":[]}), json!(null), json!([])] {
            v["entrypoints"] = entries;
            assert!(passive_json(&v.to_string()).unwrap().is_none());
        }
        v["entrypoints"] = json!({});
        for _ in 0..2 {
            let root = passive_json(&v.to_string()).unwrap().unwrap();
            let (desc, paths) = bundle_fields(&root, None).unwrap().unwrap();
            assert_eq!(desc.info.name, "container");
            assert!(desc.entries.is_empty());
            assert_eq!(paths, ["second.jar", "first.jar"]);
            v.as_object_mut().unwrap().remove("entrypoints");
        }
        v["jars"] = json!([]);
        assert!(bundle_fields(&v, None).unwrap().is_none());
        v.as_object_mut().unwrap().remove("jars");
        assert!(bundle_fields(&v, None).unwrap().is_none());
    }

    #[test]
    fn bundle_checks_root_requirements_before_loading_children() {
        let root = json!({"schemaVersion":1,"id":"container","version":"1","jars":[{"file":"child.jar"}]});
        for (key, value) in [
            ("mixins", json!(["server.json"])), ("accessWidener", json!("child.aw")),
            ("depends", json!({"child":"*"})), ("environment", json!("client")),
            ("languageAdapters", json!({"custom":"probe.Adapter"})),
            ("jars", json!(null)), ("jars", json!([{"file":"../child.jar"}])),
        ] {
            let mut v = root.clone();
            v[key] = value;
            assert!(bundle_fields(&v, None).is_err(), "{v}");
        }
    }

    #[test]
    fn client_mixins_leave_server_entrypoints_and_other_requirements_intact() {
        let mut v = manifest("sample");
        v["mixins"] = json!([]);
        assert!(fabric(&v.to_string()).is_ok());
        v["mixins"] = json!([
            {"config": "sample.client.json", "environment": "client"},
            {"config": "ui/screens.json", "environment": "client"}
        ]);
        for root in [None, Some("*"), Some("server")] {
            if let Some(environment) = root { v["environment"] = json!(environment); }
            let (d, _) = fabric(&v.to_string()).unwrap();
            assert!(matches!(d.entries.as_slice(), [(name, Init::Main)] if name == "probe/Main"));
        }
        for (key, required) in [
            ("accessWidener", json!("sample.accesswidener")),
            ("accessWidener", Value::Null),
            ("accessWidener", json!({})),
            ("accessWidener", json!([])),
            ("languageAdapters", json!({"other": "probe.Adapter"})),
            ("languageAdapters", json!([])),
            ("breaks", json!({"other": "*"})),
            ("breaks", Value::Null),
            ("jars", json!([{"file": "lib/../other.jar"}])),
        ] {
            let mut required_mod = v.clone();
            required_mod[key] = required;
            assert!(matches!(fabric(&required_mod.to_string()), Err(e) if e.contains(key)));
        }
        v["languageAdapters"] = json!({});
        v["breaks"] = json!({});
        assert!(fabric(&v.to_string()).is_ok());
        v["environment"] = json!("client");
        assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("environment=client")));
        v["environment"] = json!("*");
        v["entrypoints"] = json!({"client": ["probe.Screen"]});
        assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("серверной точки входа")));
    }

    #[test]
    fn every_mixin_must_be_explicitly_client_only() {
        let mut v = manifest("sample");
        for server in [
            json!("sample.client.json"), json!({"config": "sample.json"}),
            json!({"config": "sample.json", "environment": "server"}),
            json!({"config": "sample.json", "environment": "*"}),
        ] {
            v["mixins"] = json!([{"config": "ui.json", "environment": "client"}, server]);
            let error = fabric(&v.to_string()).err().unwrap();
            assert!(error.contains("mixins[1]") && error.contains("на сервере"), "{error}");
        }
        for invalid in [Value::Null, json!({}), json!("mixins.json"), json!(false)] {
            v["mixins"] = invalid;
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("mixins")));
        }
        for invalid in [Value::Null, json!([]), json!({"environment": "client"}),
            json!({"config": 1, "environment": "client"}),
            json!({"config": "ui.json", "environment": "client", "side": "server"})] {
            v["mixins"] = json!([invalid]);
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("mixins[0]")));
        }
        for scope in [Value::Null, json!(false), json!(""), json!("Client"), json!("both"), json!(["client", "server"])] {
            v["mixins"] = json!([{"config": "ui.json", "environment": scope}]);
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("mixins[0].environment")));
        }
        for path in ["", " ", "/root", "../file", "dir/./file", "dir//file", "dir/", "C:/file", "a\\b", "a\0b"] {
            v["mixins"] = json!([{"config": path, "environment": "client"}]);
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("mixins[0].config")));
        }
        let repeated = r#"{"schemaVersion":1,"id":"sample","version":"1","entrypoints":{"main":["probe.Main"]},
            "mixins":[{"config":"ui.json","environment":"server","\u0065nvironment":"client"}]}"#;
        assert!(matches!(fabric(repeated), Err(e) if e.contains("повтор ключа")));
    }

    #[test]
    fn fabric_ids_follow_schema_one_without_bukkit_case_folding() {
        for name in ["a0", "valid-mod_2", &"z".repeat(64)] {
            assert_eq!(fabric(&manifest(name).to_string()).unwrap().0.info.name, name);
        }
        for name in ["", "a", "9a", "_a", "-a", "Ab", "aB", "a.b", "a b", "aб", &"z".repeat(65)] {
            assert!(fabric(&manifest(name).to_string()).is_err(), "{name:?}");
        }
        assert_eq!(Command::new("MixedCase").unwrap().name, "mixedcase");
    }

    #[test]
    fn fabric_aliases_follow_id_rules_and_preserve_order() {
        let mut v = manifest("sample");
        assert!(fabric(&v.to_string()).unwrap().0.provides.is_empty());
        v["provides"] = json!([]);
        assert!(fabric(&v.to_string()).unwrap().0.provides.is_empty());
        let longest = "a".repeat(64);
        v["provides"] = json!(["z2", "other-mod_3", longest.as_str()]);
        let (d, _) = fabric(&v.to_string()).unwrap();
        assert_eq!(d.provides.iter().map(|s| s.as_ref()).collect::<Vec<_>>(), ["z2", "other-mod_3", longest.as_str()]);
        let limit = crate::api::collections::LIMIT;
        let aliases: Vec<_> = (0..=limit).map(|i| format!("peer{i}")).collect();
        v["provides"] = json!(&aliases[..limit]);
        assert_eq!(fabric(&v.to_string()).unwrap().0.provides.len(), limit);
        for aliases in [json!(aliases), json!("other"), json!({}), Value::Null, json!([null]), json!(["ok", 1]),
                        json!([["nested"]]), json!(["sample"]), json!(["ok", "ok"]), json!([""]), json!(["a"]),
                        json!(["9mod"]), json!(["Bad"]), json!(["two.words"]), json!(["a".repeat(65)])] {
            v["provides"] = aliases;
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("provides")));
        }
    }

    #[test]
    fn fabric_provides_cannot_impersonate_builtins_or_supported_dependencies() {
        for name in ["minecraft", "java", "fabricloader", "fabric-api", "fabric-api-base", "fabric-lifecycle-events-v1",
                     "fabric-entity-events-v1", "fabric-networking-api-v1", "fabric-command-api-v2", "fabric-events-interaction-v0"] {
            let mut v = manifest("sample");
            v["provides"] = json!([name]);
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("provides")), "{name}");
            let primary = fabric(&manifest(name).to_string());
            assert_eq!(primary.is_err(), matches!(name, "minecraft" | "java" | "fabricloader"), "{name}");
        }
    }

    #[test]
    fn fabric_people_and_custom_keys() {
        let mut v = manifest("sample");
        for d in [fabric(&v.to_string()).unwrap().0, bukkit("name: Sample\nversion: 1\nmain: probe.Main\n").unwrap()] {
            assert!(d.authors.is_empty() && d.contributors.is_empty() && d.custom_keys.is_empty());
        }
        v["authors"] = json!(["Аня <a@example.org> (https://example.org)", {"name":"Dev (Team)"}, "Аня"]);
        v["contributors"] = json!(["A B <a@example.org>", "C (https://example.org)", {"name":"D"}]);
        v["custom"] = json!({"z":null, "a:b":{"nested":true}, "A":false});
        let d = fabric(&v.to_string()).unwrap().0;
        assert_eq!(d.authors.as_ref(), [Text::from("Аня"), Text::from("Dev (Team)"), Text::from("Аня")]);
        assert_eq!(d.contributors.as_ref(), [Text::from("A B"), Text::from("C"), Text::from("D")]);
        assert_eq!(d.custom_keys.as_ref(), [Text::from("A"), Text::from("a:b"), Text::from("z")]);
        assert!(fabric_json(r#"{"schemaVersion":1,"custom":{"a":null,"\u0061":2}}"#).is_err());
    }

    #[test]
    fn fabric_people_and_custom_limits() {
        let limit = crate::api::collections::LIMIT;
        let long = "😀".repeat(crate::runtime::MAX_STRING / 4 + 1);
        for key in ["authors", "contributors"] {
            let mut v = manifest("sample");
            v[key] = json!(vec!["A"; limit]);
            assert!(fabric(&v.to_string()).is_ok());
            for bad in [Value::Null, json!("A"), json!([null]), json!([{}]), json!([{"name":1}]),
                json!([" <a@example.org>"]), json!([long]), json!([{"name":long}]), json!(vec!["A"; limit + 1])] {
                v[key] = bad;
                assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains(key)));
            }
        }
        let mut v = manifest("sample");
        v["custom"] = Value::Object((0..limit).map(|i| (i.to_string(), Value::Null)).collect());
        assert_eq!(fabric(&v.to_string()).unwrap().0.custom_keys.len(), limit);
        v["custom"]["extra"] = Value::Null;
        assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("custom")));
        v["custom"] = json!({(long):null});
        assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("custom")));
        for legacy in [Value::Null, json!(["not-a-key"])] {
            v["custom"] = legacy;
            assert!(fabric(&v.to_string()).unwrap().0.custom_keys.is_empty());
        }
    }

    #[test]
    fn fabric_licenses_preserve_strings_and_reject_malformed_or_oversized_values() {
        let mut v = manifest("sample");
        assert!(fabric(&v.to_string()).unwrap().0.licenses.is_empty());
        for (field, expected) in [
            (json!([]), vec![]),
            (json!("MIT OR Apache-2.0"), vec!["MIT OR Apache-2.0"]),
            (json!(["MIT", "Условия автора", "MIT"]), vec!["MIT", "Условия автора", "MIT"]),
        ] {
            v["license"] = field;
            let (d, _) = fabric(&v.to_string()).unwrap();
            assert_eq!(d.licenses.iter().map(|s| s.as_ref()).collect::<Vec<_>>(), expected);
        }
        let limit = crate::api::collections::LIMIT;
        v["license"] = json!(vec!["MIT"; limit]);
        assert_eq!(fabric(&v.to_string()).unwrap().0.licenses.len(), limit);
        v["license"] = json!("x".repeat(crate::runtime::MAX_STRING));
        assert!(fabric(&v.to_string()).is_ok());
        for bad in [Value::Null, json!(false), json!({}), json!(["MIT", 1]), json!([["MIT"]]),
                    json!(vec!["MIT"; limit + 1]), json!("x".repeat(crate::runtime::MAX_STRING + 1))] {
            v["license"] = bad;
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("license")));
        }
    }

    #[test]
    fn fabric_library_paths_are_explicit_relative_unique_and_bounded() {
        let mut v = manifest("sample");
        v["jars"] = json!([]);
        assert!(fabric(&v.to_string()).unwrap().1.is_empty());
        v["jars"] = json!([{"file":"META-INF/jars/fine-1.0+build.jar"}, {"file":"local.jar"}]);
        assert_eq!(fabric(&v.to_string()).unwrap().1, ["META-INF/jars/fine-1.0+build.jar", "local.jar"]);
        for path in ["", ".jar", "lib/.jar", "lib.jar/", "bad.zip", "/abs.jar", "./lib.jar", "../lib.jar",
                     "a/../lib.jar", "a//lib.jar", "a\\lib.jar", "C:/lib.jar", "https://a/b.jar", "a\0b.jar",
                     "lib/%2e%2e/lib.jar", &format!("{}.jar", "a".repeat(253))] {
            v["jars"] = json!([{"file":path}]);
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("jars")), "{path:?}");
        }
        for jars in [json!([{"file":"one.jar"}, {"file":"one.jar"}]), json!([{"file":"ok.jar","other":1}]),
                    json!([{"file":false}]), json!([{}]), json!(["lib.jar"]), json!({}), json!("child.jar"), Value::Null] {
            v["jars"] = jars;
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("jars")));
        }
        for count in [17, 64] {
            v["jars"] = Value::Array((0..count).map(|i| json!({"file":format!("{i}.jar")})).collect());
            assert_eq!(fabric(&v.to_string()).unwrap().1.len(), count);
        }
        v["jars"] = Value::Array((0..65).map(|i| json!({"file":format!("{i}.jar")})).collect());
        assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("64")));
    }

    #[test]
    fn fabric_checks_hard_dependencies_separately_from_optional_metadata() {
        let mut v = manifest("sample");
        v["depends"] = json!({
            "minecraft": ["~1.20", ">=1.21.11 <1.22"],
            "java": ">=21 <26",
            "fabricloader": "^0.16.0 >=0.18.4",
            "fabric-api": "*"
        });
        v["recommends"] = json!({"optional": "1.0"});
        v["suggests"] = json!({"extra": "*"});
        let (d, _) = fabric(&v.to_string()).unwrap();
        assert_eq!(d.info.name, "sample");
        assert_eq!(d.info.version, "1");
        assert!(matches!(d.entries.as_slice(), [(name, Init::Main)] if name == "probe/Main"));
        v["breaks"] = json!({"optional": "*"});
        assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("breaks")));
    }

    #[test]
    fn matching_self_dependency_needs_no_other_archive_and_cannot_override_the_api() {
        let mut v = manifest("app");
        v["version"] = json!("1.7.11+build.5");
        v["provides"] = json!(["previous_id"]);
        for name in ["app", "previous_id"] {
            v["depends"] = json!({(name): "=1.7.11"});
            assert!(fabric(&v.to_string()).is_ok());
            for wrong in [json!("=1.7.12"), json!(["1.7.11", ">=x"])] {
                v["depends"] = json!({(name): wrong});
                assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("собственный id")));
            }
        }
        let mut api = manifest("fabric-api");
        api["depends"] = json!({"fabric-api": "=1"});
        assert!(fabric(&api.to_string()).is_err());
    }

    #[test]
    fn fabric_rejects_each_unmet_or_malformed_hard_dependency() {
        let mut v = manifest("sample");
        for (name, value) in [
            ("fabricloader", json!(">=0.18.5")),
            ("minecraft", json!(">1.21.11 <26.3")),
            ("java", json!(["25", ">=26-preview..1"])),
            ("fabric-api", json!(["*", 1])),
            ("unknown", json!("*")),
        ] {
            v["depends"] = json!({"fabric-api-base": "*", (name): value});
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains(name)));
        }
        for bad in [json!([]), json!(null), json!("java")] {
            v["depends"] = bad;
            assert!(matches!(fabric(&v.to_string()), Err(e) if e.contains("depends")));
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
