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

// В первом профиле разрешён один класс наблюдателя. Никаких плагинов,
// наследования конфигурации, таблиц переименований или других внедрений.
pub(super) fn observer_class(text: &str) -> Option<String> {
    // client_only уже проверил повторы ключей, вложенность и типы полей.
    let config: Value = serde_json::from_str(text).ok()?;
    let fields = config.as_object()?;
    if fields.keys().any(|k| !matches!(k.as_str(), "required" | "minVersion" | "compatibilityLevel"
        | "package" | "mixins" | "server" | "client")) { return None; }
    let package = fields.get("package")?.as_str()?;
    let mut classes = ["mixins", "server"].into_iter().filter_map(|k| fields.get(k)?.as_array()).flatten();
    let name = classes.next()?.as_str()?;
    if classes.next().is_some() { return None; }
    let owner = format!("{package}.{name}");
    class_name(&owner).then(|| owner.replace('.', "/"))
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
pub(super) fn client_only(text: &str) -> crate::Result<bool> {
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
    Ok(safe && client && fields.contains_key("package"))
}

#[cfg(test)]
mod tests {
    use super::client_only;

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
