//! Из списка действительно подключённых событий берём только описанные
//! в закреплённой версии Fabric. Запросов в сеть при сборке нет.
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::fmt::Write;

fn main() {
    println!("cargo:rerun-if-changed=contracts/fabric.json");
    println!("cargo:rerun-if-changed=contracts/fabric-events.json");
    let api: Value = serde_json::from_slice(include_bytes!("contracts/fabric.json")).unwrap();
    let hooks: Vec<[String; 4]> = serde_json::from_slice(include_bytes!("contracts/fabric-events.json")).unwrap();
    let mut generated = String::from("const EVENTS: &[Event] = &[\n");
    let mut names = BTreeSet::new();
    let mut fields = BTreeSet::new();
    for [suffix, field, callback, hook] in hooks {
        assert!(!hook.is_empty() && hook.bytes().all(|c| c.is_ascii_alphanumeric()));
        assert!(names.insert(hook.clone()) && fields.insert((suffix.clone(), field.clone())));
        let owner = format!("net/fabricmc/fabric/api/{}", suffix.replace('.', "/"));
        let interface = if callback.is_empty() { owner.clone() } else { format!("{}{}{}", owner, '$', callback) };
        assert!(api["fields"].as_array().unwrap().iter().any(|f| f["owner"] == owner && f["name"] == field
            && f["static"] == true && f["descriptor"] == "Lnet/fabricmc/fabric/api/event/Event;"),
            "неизвестное поле {owner}.{field}");
        let mut matches = api["methods"].as_array().unwrap().iter()
            .filter(|m| m["owner"] == interface && m["static"] == false);
        let method = matches.next().unwrap_or_else(|| panic!("нет метода {interface}"));
        assert!(matches.next().is_none(), "неоднозначный обработчик {interface}");
        let name = method["name"].as_str().unwrap();
        let descriptor = method["descriptor"].as_str().unwrap();
        writeln!(generated, "Event {{ owner: {owner:?}, field: {field:?}, hook: Hook::{hook}, \
            interface: {interface:?}, name: {name:?}, descriptor: {descriptor:?} }},").unwrap();
    }
    generated.push_str("];\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("fabric_events.rs"), generated).unwrap();
}
