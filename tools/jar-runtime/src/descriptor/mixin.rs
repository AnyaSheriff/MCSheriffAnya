use serde::de::DeserializeSeed;
use serde_json::Value;

fn class_name(name: &str) -> bool {
    name.len() <= 256 && name.split('.').all(|part| {
        !part.is_empty() && !part.as_bytes()[0].is_ascii_digit()
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
    })
}

fn path(name: &str) -> bool {
    name.len() <= 256 && name.split('/').all(|part| {
        !matches!(part, "" | "." | "..") && part.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+')
        })
    })
}

fn number(value: &Value) -> bool {
    value.as_u64().is_some_and(|n| n <= i32::MAX as u64)
}

const MAX_OBSERVERS: usize = 16;

// На весь мод один предел. Сначала общие классы, затем серверные,
// независимо от порядка ключей JSON. Приоритеты и плагины запрещены.
pub(super) fn observer_classes(config: &Value, previous: &[String]) -> Result<Vec<String>, &'static str> {
    // server_config уже проверил повторы ключей, вложенность и типы полей.
    let fields = config.as_object().ok_or("ожидается объект")?;
    for (key, value) in fields {
        match key.as_str() {
            "required" | "minVersion" | "compatibilityLevel" | "package" | "mixins" | "server" | "client" => (),
            // На каждую фазу есть ровно одна точка вызова. Сдвиги, произвольные
            // места внедрения и методы с @Overwrite не проходят проверку класса.
            "injectors" | "overwrites" => {
                for (name, option) in value.as_object().ok_or("ожидаются параметры Mixin")? {
                    match (key.as_str(), name.as_str()) {
                        ("injectors", "defaultRequire") if matches!(option.as_u64(), Some(0 | 1)) => (),
                        ("injectors", "defaultRequire") => return Err("injectors.defaultRequire: допустимы 0 и 1"),
                        // Верхний предел не задаёт сдвиг. Сам @At по-прежнему
                        // допускает только HEAD/RETURN без атрибутов shift и by.
                        ("injectors", "maxShiftBy") if matches!(option.as_u64(), Some(0..=5)) => (),
                        ("injectors", "maxShiftBy") => return Err("injectors.maxShiftBy: допустимо от 0 до 5"),
                        ("injectors", _) => return Err("неподдерживаемый параметр injectors"),
                        ("overwrites", "conformVisibility" | "requireAnnotations") if option.is_boolean() => (),
                        _ => return Err("неподдерживаемый параметр overwrites"),
                    }
                }
            }
            "plugin" => return Err("требуется plugin"),
            "parent" => return Err("требуется parent"),
            "refmap" => return Err("требуется refmap"),
            "priority" | "mixinPriority" => return Err("неподдерживаемый приоритет Mixin"),
            "verbose" => return Err("настройка verbose"),
            "setSourceFile" => return Err("настройка setSourceFile"),
            _ => return Err("неизвестная настройка Mixin"),
        }
    }
    let package = config["package"].as_str().ok_or("нет пакета")?;
    let mut owners = Vec::new();
    for key in ["mixins", "server"] {
        let Some(classes) = fields.get(key) else { continue; };
        for value in classes.as_array().ok_or("ожидается список классов")? {
            if previous.len() + owners.len() >= MAX_OBSERVERS { return Err("допустимо до 16 наблюдателей"); }
            let name = format!("{package}.{}", value.as_str().ok_or("ожидается имя класса")?);
            if !class_name(&name) { return Err("неверное имя наблюдателя"); }
            let owner = name.replace('.', "/");
            if previous.contains(&owner) || owners.contains(&owner) { return Err("повтор наблюдателя"); }
            owners.push(owner);
        }
    }
    (!owners.is_empty()).then_some(owners).ok_or("нет наблюдателей")
}

// Предел для разбора клиентских деклараций. Сам Mixin здесь не запускается.
fn min_version(text: &str) -> bool {
    let mut version = [0_u32; 4];
    let mut parts = text.split('.');
    for (index, slot) in version.iter_mut().enumerate() {
        let Some(part) = parts.next() else {
            if index < 2 { return false; }
            break;
        };
        if !part.bytes().all(|b| b.is_ascii_digit()) { return false; }
        let Ok(value) = part.parse() else { return false; };
        *slot = value;
    }
    parts.next().is_none() && version <= [0, 8, 7, 0]
}

// Пропускаем только известные декларативные настройки. Даже пустой список
// server не исключает загрузку классов через плагин или родительский файл.
pub(super) fn server_config(text: &str) -> crate::Result<Option<Value>> {
    let mut json = serde_json::Deserializer::from_str(text);
    let config = super::Json(0).deserialize(&mut json).and_then(|v| json.end().map(|()| v))
        .map_err(|e| format!("конфигурация Mixin ({e})"))?;
    let fields = config.as_object().ok_or("ожидается объект конфигурации Mixin")?;
    let mut safe = true;
    let mut client = false;
    for (key, value) in fields {
        let valid = match key.as_str() {
            "client" | "mixins" | "server" => {
                let classes = value.as_array().ok_or("ожидается список классов Mixin")?;
                if key == "client" { client = !classes.is_empty(); }
                else { safe &= classes.is_empty(); }
                classes.iter().all(|v| v.as_str().is_some_and(class_name))
            }
            "package" => value.as_str().is_some_and(class_name),
            "plugin" => {
                safe = false;
                value.as_str().is_some_and(class_name)
            }
            "parent" | "refmap" => {
                safe &= key != "parent";
                value.as_str().is_some_and(path)
            }
            "required" | "verbose" | "setSourceFile" => value.is_boolean(),
            "priority" | "mixinPriority" => number(value),
            "minVersion" => value.as_str().is_some_and(min_version),
            "compatibilityLevel" => value.as_str().and_then(|s| s.strip_prefix("JAVA_"))
                .is_some_and(|n| matches!(n.parse::<u8>(), Ok(6..=25)) && !n.starts_with(['+', '0'])),
            "injectors" | "overwrites" => {
                let options = value.as_object().ok_or("ожидается объект параметров Mixin")?;
                for (name, option) in options {
                    let valid = match (key.as_str(), name.as_str()) {
                        ("injectors", "defaultRequire" | "maxShiftBy") => number(option),
                        ("overwrites", "conformVisibility" | "requireAnnotations") => option.is_boolean(),
                        _ => { safe = false; continue; }
                    };
                    if !valid { return Err(format!("проверь поле Mixin {key}.{name}")); }
                }
                true
            }
            _ => { safe = false; continue; }
        };
        if !valid { return Err(format!("проверь поле Mixin {key}")); }
    }
    Ok((!safe || !client || !fields.contains_key("package")).then_some(config))
}

#[cfg(test)]
mod tests {
    use super::server_config;

    fn client_only(text: &str) -> crate::Result<bool> { Ok(server_config(text)?.is_none()) }

    fn observer_classes(text: &str, previous: &[String]) -> crate::Result<Vec<String>> {
        let config = server_config(text)?.ok_or("только клиент")?;
        Ok(super::observer_classes(&config, previous)?)
    }

    #[test]
    fn options_do_not_expand_the_single_site_profile() {
        let check = |options: &str| observer_classes(&format!(r#"{{"package":"p","server":["T"],{options}}}"#), &[]);
        for n in [0, 1] {
            assert_eq!(check(&format!(r#""injectors":{{"defaultRequire":{n},"maxShiftBy":0}},"overwrites":{{"requireAnnotations":true,"conformVisibility":false}}"#)).unwrap(), ["p/T"]);
        }
        for limit in 0..=5 {
            assert_eq!(check(&format!(r#""injectors":{{"maxShiftBy":{limit}}}"#)).unwrap(), ["p/T"]);
        }
        for options in [r#""injectors":{"defaultRequire":2}"#, r#""injectors":{"maxShiftBy":6}"#,
            r#""injectors":{"maxShiftBy":1.5}"#, r#""injectors":{"maxShiftBy":-1}"#,
            r#""injectors":{"maxShiftBy":true}"#, r#""injectors":{"maxShiftBy":"5"}"#,
            r#""injectors":{"defaultRequire":0,"defaultRequire":1}"#, r#""injectors":{"injectionPoints":[]}"#,
            r#""overwrites":{"requireAnnotations":0}"#, r#""overwrites":{"unknown":true}"#,
            r#""injectors":{"defaultRequire":1},"plugin":"p.Plugin""#, r#""refmap":"a.json""#] {
            assert!(check(options).is_err(), "{options}");
        }
    }

    #[test]
    fn ordered_unique_observers_across_configs() {
        let text = r#"{"package":"p","server":["A"],"mixins":["Z","sub.B"],"client":["Hud"]}"#;
        let owners = observer_classes(text, &[]).unwrap();
        assert_eq!(owners, ["p/Z", "p/sub/B", "p/A"]);
        for bad in [
            r#"{"package":"p.sub","server":["B"]}"#,
            r#"{"package":"p","mixins":["X"],"server":["X"]}"#,
            r#"{"package":"p","server":["X","X"]}"#,
            r#"{"package":"p","server":["X"],"priority":1}"#,
            r#"{"package":"p","server":[]}"#,
        ] {
            assert!(observer_classes(bad, &owners).is_err(), "{bad}");
        }
        let names = (0..13).map(|i| format!("C{i}")).collect::<Vec<_>>();
        let next = serde_json::json!({"package":"p", "server":names}).to_string();
        let mut all = owners.clone();
        all.extend(observer_classes(&next, &owners).unwrap());
        assert_eq!(all.len(), 16);
        assert!(observer_classes(r#"{"package":"p","server":["Extra"]}"#, &all).is_err());
    }

    #[test]
    fn declarative_client() {
        assert_eq!(client_only(r#"{
            "package":"example.mixin", "required":true, "minVersion":"0.8.5",
            "compatibilityLevel":"JAVA_21", "refmap":"assets/example.refmap.json",
            "mixins":[], "server":[], "client":["ui.Screen$Inner", "Renderer"],
            "injectors":{"defaultRequire":1}, "overwrites":{"requireAnnotations":true}
        }"#), Ok(true));
    }

    #[test]
    fn client_metadata_limits() {
        for extra in [
            r#""minVersion":"0.8.7","compatibilityLevel":"JAVA_25""#,
            r#""minVersion":"0.8","compatibilityLevel":"JAVA_6""#,
            r#""minVersion":"0.8.7.0""#, r#""minVersion":"0.7.10""#,
        ] {
            let text = format!(r#"{{"package":"example","client":["Screen"],{extra}}}"#);
            assert_eq!(client_only(&text), Ok(true), "{text}");
        }
        for extra in [
            r#""minVersion":"999.0""#, r#""minVersion":"0.8.7.1""#,
            r#""minVersion":"0.8.10""#, r#""minVersion":"0.8.7.0.0""#,
            r#""compatibilityLevel":"JAVA_26""#, r#""compatibilityLevel":"JAVA_5""#,
        ] {
            let text = format!(r#"{{"package":"example","client":["Screen"],{extra}}}"#);
            assert!(client_only(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn server_or_unproven() {
        for extra in [
            r#""mixins":["Shared"]"#, r#""server":["Dedicated"]"#,
            r#""plugin":"example.Plugin""#, r#""parent":"base.json""#,
            r#""reflection":true"#, r#""extensions":[]"#, r#""future":null"#,
            r#""injectors":{"injectionPoints":["example.Custom"]}"#,
        ] {
            let text = format!(r#"{{"package":"example","client":["Screen"],{extra}}}"#);
            assert_eq!(client_only(&text), Ok(false), "{text}");
        }
        assert_eq!(client_only(r#"{"package":"example","client":[]}"#), Ok(false));
        assert_eq!(client_only(r#"{"client":["Screen"]}"#), Ok(false));
    }

    #[test]
    fn invalid_metadata() {
        for text in [
            "[]", "{} {}", r#"{"client":[],"clie\u006et":[]}"#,
            r#"{"package":"a..b"}"#, r#"{"client":["../Bad"]}"#,
            r#"{"mixins":["Shared"],"server":[null]}"#, r#"{"plugin":false}"#,
            r#"{"parent":"../base.json"}"#, r#"{"refmap":null}"#, r#"{"required":1}"#,
            r#"{"minVersion":"0..8"}"#, r#"{"compatibilityLevel":"JAVA_"}"#,
            r#"{"injectors":{"defaultRequire":-1}}"#, r#"{"injectors":[]}"#,
        ] {
            assert!(client_only(text).is_err(), "{text}");
        }
    }
}
