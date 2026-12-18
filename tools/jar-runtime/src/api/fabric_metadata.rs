//! Снимки открытых сведений о загруженных модах. Сигнатуры Fabric Loader
//! 0.18.4 в contracts/fabric.json, методы Optional в Java SE 25:
//! https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Optional.html
use std::sync::Arc;

use crate::class::Member;
use crate::descriptor::Descriptor;
use crate::runtime::{Handle, Run, Value};
use crate::translate::Mode;
use crate::{Kind, Result, Text};

const LOADER: &str = "net/fabricmc/loader/api/FabricLoader";
const CONTAINER: &str = "net/fabricmc/loader/api/ModContainer";
const METADATA: &str = "net/fabricmc/loader/api/metadata/ModMetadata";
const VERSION: &str = "net/fabricmc/loader/api/Version";
const OPTIONAL: &str = "java/util/Optional";
const COLLECTION: &str = "java/util/Collection";
const INVALID: &str = "неверный вызов для сведений о моде Fabric";

/// Только публичная часть fabric.mod.json, без пути и объектов сервера.
#[derive(Clone, Debug)]
pub struct FabricMod(Arc<Details>);

#[derive(Debug)]
struct Details {
    id: Text,
    name: Text,
    version: Text,
    description: Text,
}

impl FabricMod {
    pub(crate) fn from_descriptor(d: &Descriptor) -> Option<Self> {
        (d.info.kind == Kind::Fabric).then(|| Self(Arc::new(Details {
            id: d.info.name.as_str().into(),
            name: d.display_name.as_str().into(),
            version: d.info.version.as_str().into(),
            description: d.description.as_deref().unwrap_or_default().into(),
        })))
    }

    pub fn id(&self) -> &str { &self.0.id }
}

// Повторная загрузка под тем же id создаёт новый контейнер. Сохранённая ранее
// ссылка не должна внезапно указывать на другой мод или обновлённое описание.
impl PartialEq for FabricMod {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}

impl Eq for FabricMod {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Optional(Option<FabricMod>),
    Container(FabricMod),
    Metadata(FabricMod),
    Version(FabricMod),
    All(Arc<[FabricMod]>),
}

impl View {
    pub(super) fn instance(&self, ty: &str) -> bool {
        matches!((self, ty),
            (_, "java/lang/Object") |
            (Self::Optional(_), OPTIONAL) |
            (Self::Container(_), CONTAINER) |
            (Self::Metadata(_), METADATA) |
            (Self::Version(_), VERSION | "java/lang/Comparable") |
            (Self::All(_), COLLECTION | "java/lang/Iterable")
        )
    }

    fn value(self) -> Value { Value::Host(Handle::FabricInfo(self)) }
}

pub(super) fn resolve(k: &Member, mode: Mode) -> bool {
    mode == Mode::Virtual && matches!((k.owner.as_ref(), k.name.as_ref(), k.desc.as_ref()),
        (LOADER, "isModLoaded", "(Ljava/lang/String;)Z") |
        (LOADER, "getModContainer", "(Ljava/lang/String;)Ljava/util/Optional;") |
        (LOADER, "getAllMods", "()Ljava/util/Collection;") |
        (CONTAINER, "getMetadata", "()Lnet/fabricmc/loader/api/metadata/ModMetadata;") |
        (METADATA, "getId" | "getName" | "getDescription", "()Ljava/lang/String;") |
        (METADATA, "getVersion", "()Lnet/fabricmc/loader/api/Version;") |
        (VERSION, "getFriendlyString", "()Ljava/lang/String;") |
        (OPTIONAL, "isPresent" | "isEmpty", "()Z") |
        (OPTIONAL, "get" | "orElseThrow", "()Ljava/lang/Object;") |
        (OPTIONAL, "orElse", "(Ljava/lang/Object;)Ljava/lang/Object;")
    )
}

fn flag(value: bool) -> Value { Value::Int(i32::from(value)) }

fn read(mods: &Arc<[FabricMod]>, k: &Member, this: &Value, args: &[Value]) -> Result<Value> {
    let owner = k.owner.as_ref();
    let name = k.name.as_ref();
    if owner == LOADER && matches!(this, Value::Host(Handle::Loader)) {
        return match (name, args) {
            ("getAllMods", []) => Ok(View::All(mods.clone()).value()),
            ("isModLoaded" | "getModContainer", [Value::Str(id)]) => {
                let found = mods.iter().find(|m| m.id() == id.as_ref());
                Ok(if name == "isModLoaded" { flag(found.is_some()) }
                    else { View::Optional(found.cloned()).value() })
            }
            _ => Err(INVALID.into()),
        };
    }

    let Value::Host(Handle::FabricInfo(view)) = this else { return Err(INVALID.into()) };
    if !view.instance(owner) { return Err(INVALID.into()); }
    match (view, name, args) {
        (View::Optional(m), "isPresent", []) => Ok(flag(m.is_some())),
        (View::Optional(m), "isEmpty", []) => Ok(flag(m.is_none())),
        (View::Optional(Some(m)), "get" | "orElseThrow", [])
        | (View::Optional(Some(m)), "orElse", [_]) => Ok(View::Container(m.clone()).value()),
        (View::Optional(None), "orElse", [fallback]) => Ok(fallback.clone()),
        (View::Optional(None), "get" | "orElseThrow", []) => Err("мод отсутствует в Optional".into()),
        (View::Container(m), "getMetadata", []) => Ok(View::Metadata(m.clone()).value()),
        (View::Metadata(m), "getId", []) => Value::text(m.0.id.clone()),
        (View::Metadata(m), "getName", []) => Value::text(m.0.name.clone()),
        (View::Metadata(m), "getDescription", []) => Value::text(m.0.description.clone()),
        (View::Metadata(m), "getVersion", []) => Ok(View::Version(m.clone()).value()),
        (View::Version(m), "getFriendlyString", []) => Value::text(m.0.version.clone()),
        (View::All(all), "size", []) => Ok(Value::Int(i32::try_from(all.len()).map_err(|_| INVALID)?)),
        (View::All(all), "isEmpty", []) => Ok(flag(all.is_empty())),
        (View::All(all), "contains", [value]) => Ok(flag(matches!(value,
            Value::Host(Handle::FabricInfo(View::Container(m))) if all.contains(m)))),
        (View::All(_), _, _) => Err("список модов Fabric доступен только для чтения".into()),
        _ => Err(INVALID.into()),
    }
}

pub(super) fn apply(run: &mut Run<'_>, k: &Member, this: &Value, args: &[Value]) -> Result<Option<Value>> {
    // Поиск линейный. Один id занимает не более 64 байт.
    let cost = match (this, k.name.as_ref()) {
        (Value::Host(Handle::Loader), "isModLoaded" | "getModContainer") =>
            run.state.fabric_mods.len().saturating_mul(4),
        (Value::Host(Handle::FabricInfo(View::All(all))), "contains") => all.len(),
        _ => 0,
    };
    run.charge(cost)?;
    read(&run.state.fabric_mods, k, this, args).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(owner: &str, name: &str, desc: &str) -> Member {
        Member { owner: owner.into(), name: name.into(), desc: desc.into() }
    }

    fn descriptor(kind: Kind) -> Descriptor {
        Descriptor {
            info: crate::Info { kind, name: "sample".into(), version: "1.0".into() },
            display_name: "Проба".into(), description: None, permissions: Default::default(),
            entries: vec![], commands: vec![],
        }
    }

    #[test]
    fn only_fabric_containers_are_visible_and_reloads_have_distinct_identity() {
        assert!(FabricMod::from_descriptor(&descriptor(Kind::Bukkit)).is_none());
        let d = descriptor(Kind::Fabric);
        let first = FabricMod::from_descriptor(&d).unwrap();
        let second = FabricMod::from_descriptor(&d).unwrap();
        let old = View::All(Arc::from([first.clone()])).value();
        let now = Arc::from([second.clone()]);
        let contains = key(COLLECTION, "contains", "(Ljava/lang/Object;)Z");
        let current = View::Container(second).value();
        assert_eq!(read(&now, &contains, &old, &[View::Container(first).value()]), Ok(flag(true)));
        assert_eq!(read(&now, &contains, &old, &[current]), Ok(flag(false)));
        assert!(read(&now, &key(COLLECTION, "clear", "()V"), &old, &[]).is_err());
    }

    #[test]
    fn iterators_keep_their_original_mod_snapshot_after_replacement() {
        use crate::api::collections::iterate;
        let program = crate::runtime::Program {
            descriptor: descriptor(Kind::Fabric),
            classes: Default::default(), bindings: Default::default(),
        };
        let mut state = crate::runtime::State::default();
        let mut run = Run {
            program: &program, state: &mut state, input: Default::default(),
            output: Default::default(), fuel: 64, enabling: false, completing: false,
        };
        let first = FabricMod::from_descriptor(&program.descriptor).unwrap();
        let second = FabricMod::from_descriptor(&program.descriptor).unwrap();
        run.state.fabric_mods = Arc::from([first.clone()]);
        let get_all = key(LOADER, "getAllMods", "()Ljava/util/Collection;");
        let all = apply(&mut run, &get_all, &Value::Host(Handle::Loader), &[]).unwrap().unwrap();
        let start = key(COLLECTION, "iterator", "()Ljava/util/Iterator;");
        let old = iterate(&mut run, &start, &all, &[]).unwrap().unwrap();
        run.state.fabric_mods = Arc::from([second.clone()]);
        let fresh = apply(&mut run, &get_all, &Value::Host(Handle::Loader), &[]).unwrap().unwrap();
        let as_iterable = key("java/lang/Iterable", "iterator", "()Ljava/util/Iterator;");
        let new = iterate(&mut run, &as_iterable, &fresh, &[]).unwrap().unwrap();
        let has_next = key("java/util/Iterator", "hasNext", "()Z");
        let next = key("java/util/Iterator", "next", "()Ljava/lang/Object;");
        for (it, expected) in [(old, first), (new, second)] {
            assert_eq!(iterate(&mut run, &has_next, &it, &[]), Ok(Some(flag(true))));
            assert_eq!(iterate(&mut run, &next, &it, &[]), Ok(Some(View::Container(expected).value())));
            assert_eq!(iterate(&mut run, &has_next, &it, &[]), Ok(Some(flag(false))));
            assert!(iterate(&mut run, &next, &it, &[]).is_err());
        }
        let wrong = key("java/util/List", "iterator", "()Ljava/util/Iterator;");
        assert!(iterate(&mut run, &wrong, &all, &[]).is_err());
    }

    #[test]
    fn empty_optional_is_not_a_container_and_fallback_can_be_null() {
        let mods = Arc::from([]);
        let lookup = key(LOADER, "getModContainer", "(Ljava/lang/String;)Ljava/util/Optional;");
        assert!(resolve(&lookup, Mode::Virtual));
        assert!(!resolve(&lookup, Mode::Static));
        assert!(!resolve(&lookup, Mode::Special));
        let loader = Value::Host(Handle::Loader);
        let absent = read(&mods, &lookup, &loader, &[Value::Str("fabricloader".into())]).unwrap();
        assert_eq!(read(&mods, &key(OPTIONAL, "isEmpty", "()Z"), &absent, &[]), Ok(flag(true)));
        let fallback = key(OPTIONAL, "orElse", "(Ljava/lang/Object;)Ljava/lang/Object;");
        assert_eq!(read(&mods, &fallback, &absent, &[Value::Null]), Ok(Value::Null));
        for name in ["get", "orElseThrow"] {
            let k = key(OPTIONAL, name, "()Ljava/lang/Object;");
            assert!(resolve(&k, Mode::Virtual));
            assert!(read(&mods, &k, &absent, &[]).is_err());
        }
        let wrong = key(CONTAINER, "getMetadata", "()Lnet/fabricmc/loader/api/metadata/ModMetadata;");
        assert!(read(&mods, &wrong, &absent, &[]).is_err());
        assert!(!resolve(&key(OPTIONAL, "get", "()Ljava/lang/String;"), Mode::Virtual));
        assert!(!resolve(&key(LOADER, "getGameDir", "()Ljava/nio/file/Path;"), Mode::Virtual));
    }
}
