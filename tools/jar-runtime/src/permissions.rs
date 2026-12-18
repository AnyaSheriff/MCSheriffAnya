//! Права одного плагина. Граф проверяем при загрузке, в обработчиках
//! остаётся только поиск имени. См. contracts/permissions.md.
use std::collections::BTreeMap;

use serde_json::Value;

use crate::Result;

const MAX_NODES: usize = 256;
const MAX_DEPTH: usize = 32;
const MAX_NAME: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Access {
    player: bool,
    operator: bool,
}

impl Default for Access {
    // Команда без поля permission.
    fn default() -> Self { Self { player: true, operator: true } }
}

impl Access {
    const NONE: Self = Self { player: false, operator: false };
    const OP: Self = Self { player: false, operator: true };

    pub(crate) fn allows(self, level: u8) -> bool {
        if level >= 4 { self.operator } else { self.player }
    }

    // Порог для списка команд. Запрет оператору этим числом не выразить,
    // поэтому перед вызовом обработчика обязательна проверка allows.
    pub(crate) fn min_level(self) -> u8 {
        if self.player { 0 } else { 4 }
    }

    fn parse(value: Option<&Value>, fallback: Self) -> Result<Self> {
        let Some(value) = value else { return Ok(fallback) };
        if let Some(flag) = boolean(value) {
            return Ok(if flag { Self::default() } else { Self::NONE });
        }
        let name = value.as_str().unwrap_or_default();
        if name.eq_ignore_ascii_case("op") { return Ok(Self::OP); }
        if ["notop", "not_op", "not op"].iter().any(|s| name.eq_ignore_ascii_case(s)) {
            return Ok(Self { player: true, operator: false });
        }
        Err("для права в plugin.yml ожидается true, false, op или notop".into())
    }
}

// Декодер plugin.yml оставляет скалярные значения строками.
fn boolean(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Some(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

fn key(name: &str) -> Option<String> {
    if name.len() > MAX_NAME || name.split('.').any(|part| part.is_empty()
        || !part.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))) {
        return None;
    }
    Some(name.to_ascii_lowercase())
}

#[derive(Default)]
struct Rule {
    default: Option<Access>,
    parent: Option<(String, bool)>,
}

type Rules = BTreeMap<String, Rule>;

fn add(rules: &mut Rules, name: String) -> Result<&mut Rule> {
    if rules.len() >= MAX_NODES && !rules.contains_key(&name) {
        return Err(format!("в plugin.yml больше {MAX_NODES} прав"));
    }
    Ok(rules.entry(name).or_default())
}

fn children(rules: &mut Rules, parent: &str, value: &Value) -> Result<()> {
    let mut link = |name: &str, same: bool| -> Result<()> {
        let name = key(name).ok_or("недопустимое имя дочернего права")?;
        let child = add(rules, name)?;
        if child.parent.is_some() {
            return Err(format!("повтор дочернего права или несколько родителей в children у {parent}"));
        }
        child.parent = Some((parent.to_owned(), same));
        Ok(())
    };
    match value {
        Value::Array(names) => {
            for name in names {
                link(name.as_str().ok_or("в списке children ожидаются имена прав")?, true)?;
            }
        }
        Value::Object(edges) => {
            for (name, value) in edges {
                link(name, boolean(value).ok_or("в словаре children ожидается true или false")?)?;
            }
        }
        _ => return Err(format!("у права {parent} поле children должно быть списком или словарём")),
    }
    Ok(())
}

struct Assignment {
    granted: Access,
    denied: Access,
}

// В PluginDescriptionFile#getPermissions значение default=false означает
// отсутствие назначения. Отрицательная связь children меняет знак назначения
// предка. Несовместимые назначения не разрешаем порядком чтения YAML.
fn resolve(rules: &Rules, name: &str) -> Result<Assignment> {
    let mut granted = Access::NONE;
    let mut denied = Access::NONE;
    let mut positive = true;
    let mut current = name;
    for _ in 0..MAX_DEPTH {
        let rule = &rules[current];
        if let Some(access) = rule.default {
            let target = if positive { &mut granted } else { &mut denied };
            target.player |= access.player;
            target.operator |= access.operator;
        }
        let Some((parent, same)) = &rule.parent else {
            if (granted.player && denied.player) || (granted.operator && denied.operator) {
                return Err(format!("у права {name} конфликт разрешения и запрета"));
            }
            return Ok(Assignment { granted, denied });
        };
        positive = positive == *same;
        current = parent;
    }
    Err(format!("у права {name} цикл или больше {MAX_DEPTH} уровней наследования"))
}

#[derive(Default)]
pub(crate) struct Permissions(BTreeMap<String, Assignment>);

impl Permissions {
    pub(crate) fn parse(plugin: &Value) -> Result<Self> {
        let root = plugin.as_object().ok_or("ожидается словарь plugin.yml")?;
        if root.keys().any(|k| k == "<<" || (!matches!(k.as_str(), "permissions" | "default-permission")
            && k.to_ascii_lowercase().contains("permission"))) {
            return Err("неподдерживаемое поле прав или слияние словарей в plugin.yml".into());
        }
        let fallback = Access::parse(root.get("default-permission"), Access::OP)?;
        let Some(definitions) = root.get("permissions") else { return Ok(Self::default()) };
        let mut rules = Rules::new();
        for (name, value) in definitions.as_object().ok_or("ожидается словарь permissions")? {
            let name = key(name).ok_or("недопустимое имя права в plugin.yml")?;
            let spec = value.as_object().ok_or("ожидается словарь свойств права")?;
            if spec.keys().any(|k| !matches!(k.as_str(), "default" | "children" | "description"))
                || spec.get("description").is_some_and(|s| !s.is_string()) {
                return Err(format!("неподдерживаемое описание права {name}"));
            }
            let default = Access::parse(spec.get("default"), fallback)?;
            if add(&mut rules, name.clone())?.default.replace(default).is_some() {
                return Err(format!("повтор права {name} в plugin.yml"));
            }
            if let Some(value) = spec.get("children") { children(&mut rules, &name, value)?; }
        }
        let mut values = BTreeMap::new();
        for name in rules.keys() {
            values.insert(name.clone(), resolve(&rules, name)?);
        }
        Ok(Self(values))
    }

    // Локальное правило MCSA [проверить]. Полностью неизвестное имя
    // доступно только оператору. Запись в children уже считается известной.
    fn lookup(&self, name: &str) -> Option<Access> {
        let name = key(name)?;
        Some(self.0.get(&name).map_or(Access::OP, |rule| rule.granted))
    }

    pub(crate) fn has(&self, name: &str, level: u8) -> bool {
        self.lookup(name).is_some_and(|access| access.allows(level))
    }

    // Унаследованный запрет тоже считается назначением. Для неизвестного
    // имени у оператора есть запасное значение hasPermission, но нет назначения.
    pub(crate) fn is_set(&self, name: &str, level: u8) -> bool {
        key(name).and_then(|key| self.0.get(&key))
            .is_some_and(|rule| rule.granted.allows(level) || rule.denied.allows(level))
    }

    pub(crate) fn command(&self, spec: &Value) -> Result<Access> {
        if spec.as_str() == Some("") { return Ok(Access::default()); }
        let fields = spec.as_object().ok_or("ожидается описание команды")?;
        // Опечатку в permission нельзя принимать за общедоступную команду.
        if fields.keys().any(|k| !matches!(k.as_str(),
            "permission" | "permission-message" | "description" | "usage" | "aliases"))
            || fields.get("permission-message").is_some_and(|s| !s.is_string()) {
            return Err("неподдерживаемое поле команды в plugin.yml".into());
        }
        let Some(value) = fields.get("permission") else { return Ok(Access::default()) };
        value.as_str().and_then(|name| self.lookup(name))
            .ok_or_else(|| "в permission команды требуется одно корректное имя права".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(perms: &Permissions, name: &str, player: bool, operator: bool) {
        let spec = json!({"permission": name.to_ascii_uppercase(), "aliases": ["a", "b"]});
        let access = perms.command(&spec).unwrap();
        assert_eq!(access.min_level(), if player { 0 } else { 4 });
        for level in [0, 1, 2, 3, 4] {
            let expected = if level < 4 { player } else { operator };
            assert_eq!(perms.has(name, level), expected, "{name} / {level}");
            assert_eq!(access.allows(level), expected, "{name} / {level}");
        }
    }

    #[test]
    fn command_and_has_permission_agree_for_each_default() {
        let perms = Permissions::parse(&json!({
            "default-permission": "NOT_OP",
            "permissions": {
                "probe.Everyone": {"default": "true"},
                "probe.locked": {"default": "false"},
                "probe.staff": {"default": "Op"},
                "probe.guest": {},
                "probe.nonop": {"default": "not op"},
                "probe.player": {"default": "notop"}
            }
        })).unwrap();
        check(&perms, "Probe.everyone", true, true);
        check(&perms, "PROBE.locked", false, false);
        check(&perms, "probe.staff", false, true);
        for name in ["probe.guest", "probe.nonop", "probe.player"] {
            check(&perms, name, true, false);
        }
        check(&perms, "probe.undeclared", false, true);
        for spec in [json!(""), json!({}), json!({"description": "Справка"})] {
            let access = perms.command(&spec).unwrap();
            assert!(access.allows(0) && access.allows(4));
        }
    }

    #[test]
    fn child_assignments_are_signed_and_do_not_create_defaults() {
        let perms = Permissions::parse(&json!({"permissions": {
            "branch": {"default": "false", "children": {"leaf": "false"}},
            "root": {"default": "notop", "children": {"BRANCH": "false", "read": "true"}},
            "read": {"default": "op", "children": ["read.more"]},
            "nobody": {"default": "false", "children": {"never": "false"}},
            "staff": {"children": ["staff.show"]}
        }})).unwrap();
        check(&perms, "branch", false, false);
        check(&perms, "leaf", true, false);
        check(&perms, "read.more", true, true);
        check(&perms, "never", false, false);
        check(&perms, "staff.show", false, true);
    }

    #[test]
    fn permission_presence_distinguishes_denial_no_assignment_and_operator_fallback() {
        let perms = Permissions::parse(&json!({"default-permission": "notop", "permissions": {
            "member": {"children": {"read": true, "denied": false}},
            "denied": {"default": false, "children": {"again": false}},
            "unused": {"default": false, "children": {"idle": false}},
            "all": {"default": true},
            "staff": {"default": "op"}
        }})).unwrap();
        let command = perms.command(&json!({"permission": "missing"})).unwrap();
        for level in [0, 3, 4] {
            for name in ["MEMBER", "Read", "again"] {
                assert_eq!(perms.is_set(name, level), level < 4);
                assert_eq!(perms.has(name, level), level < 4);
            }
            assert_eq!(perms.is_set("DENIED", level), level < 4);
            assert!(!perms.has("denied", level));
            assert!(perms.is_set("all", level));
            assert_eq!(perms.is_set("staff", level), level >= 4);
            assert_eq!(perms.has("missing", level), level >= 4);
            assert_eq!(command.allows(level), level >= 4);
            for name in ["missing", "idle", "unused", "bad..name", ""] {
                assert!(!perms.is_set(name, level));
            }
        }
    }

    #[test]
    fn one_plugin_cannot_grant_permissions_to_another() {
        let grant = Permissions::parse(&json!({"default-permission": "true", "permissions": {
            "other.edit": {}, "other.admin": {"children": ["other.run"]}
        }})).unwrap();
        let other = Permissions::parse(&json!({"permissions": {
            "other.edit": {}, "other.admin": {"default": "false"}
        }})).unwrap();
        check(&grant, "other.edit", true, true);
        check(&grant, "other.run", true, true);
        check(&other, "other.edit", false, true);
        check(&other, "other.admin", false, false);
        check(&other, "other.run", false, true);
        check(&grant, "other.unknown", false, true);
    }

    #[test]
    fn cycles_conflicts_and_duplicate_names_fail_before_activation() {
        for rules in [
            json!({"a": {"children": ["A"]}}),
            json!({"a": {"children": ["b"]}, "b": {"children": {"a": "false"}}}),
            json!({"a": {}, "A": {"default": "true"}}),
            json!({"a": {"children": ["x", "X"]}}),
            json!({"a": {"children": ["x"]}, "b": {"children": ["X"]}}),
            json!({"a": {"children": {"b": "false"}}, "b": {"default": "true"}}),
        ] {
            assert!(Permissions::parse(&json!({"permissions": rules})).is_err(), "{rules}");
        }
    }

    #[test]
    fn invalid_or_unsupported_values_never_unlock_commands() {
        for plugin in [
            json!({"default-permission": "all"}),
            json!({"Permissions": {}}),
            json!({"permissions": []}),
            json!({"permissions": {"a": ""}}),
            json!({"permissions": {"a": {"Default": "true"}}}),
            json!({"permissions": {"a": {"default": {}}}}),
            json!({"permissions": {"a": {"children": {"x": "op"}}}}),
            json!({"permissions": {"a": {"children": {"x": {}}}}}),
        ] {
            assert!(Permissions::parse(&plugin).is_err(), "{plugin}");
        }
        let perms = Permissions::default();
        for spec in [
            json!({"Permission": "admin"}), json!({"permissions": ["admin"]}),
            json!({"permission": []}), json!({"permission": {}}), json!({"permission": null}),
        ] {
            assert!(perms.command(&spec).is_err(), "{spec}");
        }
        for name in ["", " a", ".a", "x.", "a..b", "a;admin", "x.*", "a\n", "а", &"x".repeat(MAX_NAME + 1)] {
            assert!(!perms.has(name, 4));
            assert!(perms.command(&json!({"permission": name})).is_err());
            assert!(Permissions::parse(&json!({"permissions": {(name): {}}})).is_err());
        }
    }

    #[test]
    fn depth_and_count_limits_include_implicit_children() {
        let mut plugin = json!({"permissions": {}});
        for i in 1..MAX_DEPTH {
            plugin["permissions"][format!("n{i}")] = json!({"children": [format!("n{}", i+1)]});
        }
        let perms = Permissions::parse(&plugin).unwrap();
        check(&perms, &format!("n{MAX_DEPTH}"), false, true);
        plugin["permissions"]["n0"] = json!({"children": ["n1"]});
        assert!(Permissions::parse(&plugin).is_err());

        let names = (1..MAX_NODES).map(|i| format!("n{i}")).collect::<Vec<_>>();
        let mut plugin = json!({"permissions": {"root": {"children": names}}});
        assert!(Permissions::parse(&plugin).is_ok());
        plugin["permissions"]["extra"] = json!({});
        assert!(Permissions::parse(&plugin).is_err());
    }
}
