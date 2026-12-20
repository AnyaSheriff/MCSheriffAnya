//! Дополнительные права расширений выдаёт только администратор сервера.
//! Пустые строки сохраняют прежнюю политику. Ошибка в правиле не выдаёт
//! даже частичных прав из остальных записей.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

const NETWORK: &str = "plugin-network-full";
const FOLDERS: &str = "plugin-folders-full";
const JVM: &str = "jvm-plugins";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginAccess {
    network: BTreeSet<String>,
    jvm: BTreeSet<String>,
    folders: BTreeMap<String, BTreeMap<String, String>>,
    error: Option<String>,
}

#[cfg(feature = "plugins")]
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Grants {
    pub network: bool,
    pub folders: BTreeMap<String, String>,
}

fn selector(raw: &str) -> Result<String, &'static str> {
    let name = raw.trim().to_ascii_lowercase();
    if name == "*" { return Ok(name); }
    let id = match name.split_once('/') {
        Some(("plugin" | "module" | "bukkit" | "fabric", id)) => id,
        Some(_) => return Err("нужен тип plugin, module, bukkit или fabric"),
        None => &name,
    };
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')) {
        return Err("нужно точное имя расширения или * для всех");
    }
    Ok(name)
}

// Имена в гостевой файловой системе всегда используют прямой слеш.
// Пустая строка, корень диска и переход вверх не являются именем папки.
fn folder(raw: &str) -> Result<String, &'static str> {
    let text = raw.trim();
    let path = Path::new(text);
    if text.is_empty() || text.contains(['*', '?', '\\', '=', '|', ',']) || text.chars().any(char::is_control)
        || text.starts_with("//") || text.split('/').any(|p| p == ".." || p == ".")
        || !path.components().any(|c| matches!(c, Component::Normal(_))) {
        return Err("укажи папку без маски, переходов вверх и обратных слешей");
    }
    if text.contains(':') && !(cfg!(windows) && path.is_absolute() && text.as_bytes().get(1) == Some(&b':')
        && text.matches(':').count() == 1) {
        return Err("двоеточие допустимо только после буквы диска Windows");
    }
    if cfg!(windows) && text.split('/').any(|part| part.ends_with(['.', ' '])) {
        return Err("в конце имени папки Windows не должно быть точки или пробела");
    }
    if cfg!(windows) && text.starts_with('/') {
        return Err("для абсолютного пути Windows укажи букву диска");
    }
    let clean = text.trim_end_matches('/');
    if clean.contains("//") { return Err("двойной слеш в имени папки"); }
    Ok(clean.to_string())
}

fn jvm_filename(name: &str) -> bool {
    name.len() > 4 && name.ends_with(".jar") && name.trim() == name
        && !name.contains(['/', '\\', ':', '*', ',']) && !name.chars().any(char::is_control)
}

impl PluginAccess {
    pub(super) fn parse(text: &str, values: &std::collections::HashMap<String, String>) -> Self {
        match Self::try_parse(text, values) {
            Ok(valid) => valid,
            Err(error) => Self { error: Some(error), ..Self::default() },
        }
    }

    fn try_parse(text: &str, values: &std::collections::HashMap<String, String>) -> Result<Self, String> {
        let mut access = Self::default();
        for key in [NETWORK, FOLDERS, JVM] {
            let Some(value) = values.get(key) else { continue };
            if text.trim_start_matches('\u{feff}').lines().filter_map(|s| s.split_once('='))
                .filter(|(k,_)| k.trim() == key).count() > 1 {
                return Err(format!("{key} встречается дважды, объедини правила в одну строку"));
            }
            if value.is_empty() { continue; }
            if key == JVM {
                if values.get("jar-runtime").is_some_and(|s| !matches!(s.as_str(), "true" | "false"))
                    || text.trim_start_matches('\u{feff}').lines().filter_map(|s| s.split_once('='))
                        .filter(|(k,_)| k.trim() == "jar-runtime").count() > 1 {
                    return Err("вместе с jvm-plugins укажи jar-runtime один раз, true или false".into());
                }
                // Выбор идёт по точному имени файла, которое контролирует администратор.
                // Чужое поле name из plugin.yml не может выдать JAR доступ к Java.
                for name in value.split(',').map(str::trim) {
                    if (value != "*" && !jvm_filename(name)) || !access.jvm.insert(name.into()) {
                        return Err(format!("{JVM} — нужны имена файлов .jar без пути и повторов или одна *"));
                    }
                }
                continue;
            }
            for entry in value.split(',') {
                if key == NETWORK {
                    access.network.insert(selector(entry).map_err(|e| format!("{key} — {e}"))?);
                    continue;
                }
                let (name, paths) = entry.split_once(':').ok_or_else(|| format!("{key} — ожидается имя:папка"))?;
                let name = selector(name).map_err(|e| format!("{key} — {e}"))?;
                let dirs = access.folders.entry(name).or_default();
                for item in paths.split('|') {
                    let (guest, host) = item.split_once('=').unwrap_or((item, item));
                    let guest = folder(guest).map_err(|e| format!("{key} — {e}"))?;
                    let host = folder(host).map_err(|e| format!("{key} — {e}"))?;
                    if dirs.get(&guest).is_some_and(|p| *p != host) {
                        return Err(format!("{key} — две разные папки с одним именем"));
                    }
                    dirs.insert(guest, host);
                }
            }
        }
        // Проверяем пересечения и для пока не установленных расширений.
        // Иначе ошибка для одного имени может незаметно открыть папку остальным.
        for (name, dirs) in &access.folders {
            let bare = name.split_once('/').map_or(name.as_str(), |(_, id)| id);
            for parent in ["*", bare] {
                if parent == name { continue; }
                if let Some(other) = access.folders.get(parent)
                    && dirs.iter().any(|(guest, host)| other.get(guest).is_some_and(|p| p != host)) {
                    return Err(format!("{FOLDERS} — разные папки под одним именем для {name}"));
                }
            }
        }
        Ok(access)
    }

    pub(super) fn validate(&self) -> std::io::Result<()> {
        if let Some(message) = &self.error {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("config/mcsa.properties — {message}")));
        }
        Ok(())
    }

    pub(super) fn jvm_line(&self) -> String {
        self.jvm.iter().cloned().collect::<Vec<_>>().join(",")
    }

    #[cfg(feature = "plugins")]
    pub(crate) fn jvm_plugin(&self, name: &str) -> bool {
        self.error.is_none() && jvm_filename(name) && (self.jvm.contains("*") || self.jvm.contains(name))
    }

    pub(super) fn network_line(&self) -> String {
        self.network.iter().cloned().collect::<Vec<_>>().join(",")
    }

    pub(super) fn folders_line(&self) -> String {
        self.folders.iter().map(|(owner, dirs)| {
            let paths = dirs.iter().map(|(guest, host)| {
                if guest == host { host.clone() } else { format!("{guest}={host}") }
            }).collect::<Vec<_>>().join("|");
            format!("{owner}:{paths}")
        }).collect::<Vec<_>>().join(",")
    }

    #[cfg(feature = "plugins")]
    pub(crate) fn for_extension(&self, kind: &str, name: &str) -> Result<Grants, String> {
        self.validate().map_err(|e| e.to_string())?;
        let name = name.to_ascii_lowercase();
        let qualified = format!("{kind}/{name}");
        let mut grants = Grants::default();
        for key in ["*", &name, &qualified] {
            grants.network |= self.network.contains(key);
            if let Some(dirs) = self.folders.get(key) {
                grants.folders.extend(dirs.clone());
            }
        }
        Ok(grants)
    }
}

#[cfg(test)]
mod tests {
    use crate::config::mcsheriffanya::Settings;
    use std::path::Path;

    fn parse(text: &str) -> Settings {
        Settings::parse(text, Path::new("config/mcsa.properties"))
    }

    #[test]
    fn old_network_policy_remains_separate_and_new_keys_round_trip() {
        let old = parse("plugin-network-hosts=hello:example.org\n");
        assert_eq!(old.plugin_access, super::PluginAccess::default());
        let defaults = old.to_file();
        assert_eq!(defaults.matches("\nplugin-network-full=\n").count(), 1);
        assert_eq!(defaults.matches("\nplugin-folders-full=\n").count(), 1);
        assert_eq!(old, parse(&defaults));
        let rules = parse("\u{feff}plugin-network-full=Hello, fabric/maps\nplugin-folders-full=*:shared,hello:logs|my maps=maps/test,hello:extra\n");
        rules.validate().unwrap();
        assert_eq!(rules, parse(&rules.to_file()));
        assert!(rules.plugin_access.network.contains("hello"));
        assert_eq!(rules.plugin_access.folders["hello"]["my maps"], "maps/test");
        assert_eq!(rules.plugin_access.folders["hello"]["extra"], "extra");
    }

    #[test]
    fn jvm_files_require_explicit_unambiguous_names() {
        let defaults = parse("").to_file();
        assert_eq!(defaults.matches("\njvm-plugins=\n").count(), 1);
        let sample = parse("\u{feff}jvm-plugins=Chat.jar, Мой плагин.jar\n");
        sample.validate().unwrap();
        assert_eq!(sample, parse(&sample.to_file()));
        assert!(sample.plugin_access.jvm.contains("Мой плагин.jar"));
        for bad in ["*,a.jar", "a.jar,", "a.jar,a.jar", "a.JAR", ".jar", "plugins/a.jar",
                    "..\\a.jar", "foo:bar.jar", "*test.jar", "no", "a\njvm-plugins=*", "a\tb.jar",
                    "*\njvm-plugins=a.jar", "*\njar-runtime=false\njar-runtime=true", "*\njar-runtime=maybe"] {
            let settings = parse(&format!("jvm-plugins={bad}\n"));
            assert!(settings.validate().is_err(), "{bad}");
            assert!(settings.plugin_access.jvm.is_empty());
        }
        #[cfg(feature = "plugins")]
        {
            assert!(sample.plugin_access.jvm_plugin("Chat.jar"));
            assert!(!sample.plugin_access.jvm_plugin("chat.jar"));
            assert!(!parse("plugin-network-full=*\n").plugin_access.jvm_plugin("Chat.jar"));
            let all = parse("jvm-plugins=*\n").plugin_access;
            assert!(all.jvm_plugin("Chat.jar"));
            for invalid in ["", "folder/test.jar", "bad.jar ", "a,b.jar", "hello.wasm"] {
                assert!(!all.jvm_plugin(invalid));
            }
        }
    }

    #[test]
    fn a_bad_grant_never_activates_a_partial_wildcard() {
        for entry in ["plugin-network-full=*,", "plugin-network-full=*,map*", "plugin-network-full=*:maps",
                      "plugin-network-full=*\nplugin-network-full=hello", "plugin-network-full=wasms/hello",
                      "plugin-folders-full=*:allowed,hello:", "plugin-folders-full=*:.",
                      "plugin-folders-full=*:..", "plugin-folders-full=*:/", "plugin-folders-full=*:*",
                      "plugin-folders-full=*:private/../public", "plugin-folders-full=*:public|",
                      "plugin-folders-full=*:shared=.", "plugin-folders-full=*:shared=a|shared=b",
                      "plugin-folders-full=*:shared=//unc/data", "plugin-folders-full=*:a||b",
                      "plugin-folders-full=*:bad\\backslash", "plugin-folders-full=*:a:stream",
                      "plugin-folders-full=*:shared=a,maps:shared=b",
                      "plugin-folders-full=*:shared=a,fabric/maps:shared=b",
                      "plugin-folders-full=maps:shared=a,fabric/maps:shared=b",
                      "plugin-folders-full=*:stuff\nplugin-folders-full="] {
            let settings = parse(entry);
            assert!(settings.validate().is_err(), "{entry}");
            assert!(settings.plugin_access.network.is_empty());
            assert!(settings.plugin_access.folders.is_empty());
        }
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn wildcard_grants_are_additive_and_qualified_ids_are_exact() {
        let settings = parse("plugin-network-full=plugin/maps,chat\nplugin-folders-full=*:shared,fabric/maps:bags,shop:cash\n");
        let p = settings.plugin_access;
        assert!(p.for_extension("plugin", "maps").unwrap().network);
        assert!(!p.for_extension("module", "maps").unwrap().network);
        assert!(!p.for_extension("plugin", "maps2").unwrap().network);
        assert!(p.for_extension("bukkit", "CHAT").unwrap().network);
        let m = p.for_extension("fabric", "maps").unwrap();
        assert!(!m.network);
        assert_eq!(m.folders.len(), 2);
        assert!(m.folders.contains_key("shared") && m.folders.contains_key("bags"));
        assert_eq!(p.for_extension("bukkit", "maps").unwrap().folders.len(), 1);
        let all = parse("plugin-network-full=*\n").plugin_access;
        for kind in ["plugin", "module", "fabric", "bukkit"] {
            let only_network = all.for_extension(kind, "any").unwrap();
            assert!(only_network.network && only_network.folders.is_empty());
        }
        let separate = parse("plugin-folders-full=plugin/maps:games=a,fabric/maps:games=b\n").plugin_access;
        assert_eq!(separate.for_extension("fabric", "maps").unwrap().folders["games"], "b");
        assert_eq!(separate.for_extension("plugin", "maps").unwrap().folders["games"], "a");
    }
}
