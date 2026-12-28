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
const PERSON: &str = "net/fabricmc/loader/api/metadata/Person";
const VERSION: &str = "net/fabricmc/loader/api/Version";
const PARSE: &str = "(Ljava/lang/String;)Lnet/fabricmc/loader/api/Version;";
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
    licenses: Arc<[Text]>,
    authors: Arc<[Text]>,
    contributors: Arc<[Text]>,
    custom_keys: Arc<[Text]>,
    provides: Arc<[Text]>,
    sorted_aliases: Vec<Text>,
}

impl FabricMod {
    pub(crate) fn from_descriptor(d: &Descriptor) -> Option<Self> {
        if d.info.kind != Kind::Fabric { return None; }
        // Порядок getProvides сохраняем. Для поиска по всем модам сортируем
        // только ссылки один раз и делим индекс между снимками контейнера.
        let mut sorted_aliases = d.provides.to_vec();
        sorted_aliases.sort_unstable();
        Some(Self(Arc::new(Details {
            id: d.info.name.as_str().into(),
            name: d.display_name.as_str().into(),
            version: d.info.version.as_str().into(),
            description: d.description.as_deref().unwrap_or_default().into(),
            licenses: d.licenses.clone(),
            authors: d.authors.clone(),
            contributors: d.contributors.clone(),
            custom_keys: d.custom_keys.clone(),
            provides: d.provides.clone(),
            sorted_aliases,
        })))
    }

    pub fn id(&self) -> &str { &self.0.id }
    pub fn version(&self) -> &str { &self.0.version }

    /// Основной id и все его псевдонимы в порядке объявления.
    pub fn ids(&self) -> impl Iterator<Item = &str> + Clone {
        std::iter::once(self.id()).chain(self.0.provides.iter().map(|name| name.as_ref()))
    }

    fn matches_id(&self, id: &str) -> bool {
        self.id() == id || self.0.sorted_aliases.binary_search_by(|name| name.as_ref().cmp(id)).is_ok()
    }

    fn lookup_cost(&self) -> usize {
        let n = self.0.sorted_aliases.len();
        let comparisons = if n == 0 { 1 } else { 2 + n.next_power_of_two().ilog2() as usize };
        4 * comparisons
    }
}

// Повторная загрузка под тем же id создаёт новый контейнер. Сохранённая ранее
// ссылка не должна внезапно указывать на другой мод или обновлённое описание.
impl PartialEq for FabricMod {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}

impl Eq for FabricMod {}

// Ветвления JVM сравнивают ссылки. Даже повторный parse той же строки
// создаёт отдельную версию; содержимое сравнивают через getFriendlyString.
#[derive(Clone, Debug)]
pub(crate) struct ParsedVersion(Text);

impl PartialEq for ParsedVersion {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}

impl Eq for ParsedVersion {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group { Authors, Contributors }

impl Group {
    fn names(self, m: &FabricMod) -> &[Text] {
        match self { Self::Authors => &m.0.authors, Self::Contributors => &m.0.contributors }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum View {
    Optional(Option<FabricMod>),
    Container(FabricMod),
    Metadata(FabricMod),
    Version(FabricMod),
    Parsed(ParsedVersion),
    All(Arc<[FabricMod]>),
    Licenses(FabricMod),
    Provides(FabricMod),
    People(FabricMod, Group),
    // У однофамильцев, даже с одинаковыми именами, разные записи.
    Person(FabricMod, Group, usize),
}

impl View {
    pub(super) fn instance(&self, ty: &str) -> bool {
        matches!((self, ty),
            (_, "java/lang/Object") |
            (Self::Optional(_), OPTIONAL) |
            (Self::Container(_), CONTAINER) |
            (Self::Metadata(_), METADATA) |
            (Self::Version(_) | Self::Parsed(_), VERSION | "java/lang/Comparable") |
            (Self::Person(..), PERSON) |
            (Self::All(_) | Self::Licenses(_) | Self::Provides(_) | Self::People(..), COLLECTION | "java/lang/Iterable")
        )
    }

    pub(super) fn collection_len(&self) -> Result<usize> {
        match self {
            Self::All(mods) => Ok(mods.len()),
            Self::Licenses(m) => Ok(m.0.licenses.len()),
            Self::Provides(m) => Ok(m.0.provides.len()),
            Self::People(m, group) => Ok(group.names(m).len()),
            _ => Err(INVALID.into()),
        }
    }

    pub(super) fn element(&self, index: usize) -> Option<Value> {
        match self {
            Self::All(mods) => mods.get(index).map(|m| Self::Container(m.clone()).value()),
            Self::Licenses(m) => m.0.licenses.get(index).cloned().map(Value::Str),
            Self::Provides(m) => m.0.provides.get(index).cloned().map(Value::Str),
            Self::People(m, group) => group.names(m).get(index).map(|_| Self::Person(m.clone(), *group, index).value()),
            _ => None,
        }
    }

    fn contains(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::All(mods), Value::Host(Handle::FabricInfo(Self::Container(m)))) => mods.contains(m),
            (Self::Licenses(m), Value::Str(s)) => m.0.licenses.contains(s),
            (Self::Provides(m), Value::Str(s)) => m.0.provides.contains(s),
            (Self::People(m, group), Value::Host(Handle::FabricInfo(Self::Person(other, role, index)))) =>
                m == other && group == role && *index < group.names(m).len(),
            _ => false,
        }
    }

    fn value(self) -> Value { Value::Host(Handle::FabricInfo(self)) }
}

pub(super) fn resolve(k: &Member, mode: Mode) -> bool {
    if mode == Mode::Static {
        return (k.owner.as_ref(), k.name.as_ref(), k.desc.as_ref()) == (VERSION, "parse", PARSE);
    }
    mode == Mode::Virtual && matches!((k.owner.as_ref(), k.name.as_ref(), k.desc.as_ref()),
        (LOADER, "isModLoaded", "(Ljava/lang/String;)Z") |
        (LOADER, "getModContainer", "(Ljava/lang/String;)Ljava/util/Optional;") |
        (LOADER, "getAllMods", "()Ljava/util/Collection;") |
        (CONTAINER, "getMetadata", "()Lnet/fabricmc/loader/api/metadata/ModMetadata;") |
        (CONTAINER, "getContainingMod", "()Ljava/util/Optional;") |
        (CONTAINER, "getContainedMods", "()Ljava/util/Collection;") |
        (METADATA, "getId" | "getName" | "getDescription" | "getType", "()Ljava/lang/String;") |
        (METADATA, "getLicense" | "getProvides" | "getAuthors" | "getContributors", "()Ljava/util/Collection;") |
        (METADATA, "containsCustomValue", "(Ljava/lang/String;)Z") |
        (PERSON, "getName", "()Ljava/lang/String;") |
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
    if owner == VERSION && name == "parse" {
        // Fabric Loader 0.18.4, Version.parse: поддерживаем те же записи,
        // что и для версий библиотек, без операторов условий и масок.
        return match (this, args) {
            (Value::Null, [Value::Str(s)]) if k.desc.as_ref() == PARSE && crate::version::valid_version(s) =>
                Ok(View::Parsed(ParsedVersion(Arc::from(s.as_ref()))).value()),
            _ => Err("неверная версия Fabric".into()),
        };
    }
    if owner == LOADER && matches!(this, Value::Host(Handle::Loader)) {
        return match (name, args) {
            ("getAllMods", []) => Ok(View::All(mods.clone()).value()),
            ("isModLoaded" | "getModContainer", [Value::Str(id)]) => {
                let found = mods.iter().find(|m| m.matches_id(id));
                Ok(if name == "isModLoaded" { flag(found.is_some()) }
                    else { View::Optional(found.cloned()).value() })
            }
            _ => Err(INVALID.into()),
        };
    }

    let Value::Host(Handle::FabricInfo(view)) = this else { return Err(INVALID.into()) };
    if !view.instance(owner) { return Err(INVALID.into()); }
    if owner == COLLECTION {
        return match (name, args) {
            ("size", []) => Ok(Value::Int(i32::try_from(view.collection_len()?).map_err(|_| INVALID)?)),
            ("isEmpty", []) => Ok(flag(view.collection_len()? == 0)),
            ("contains", [value]) => Ok(flag(view.contains(value))),
            _ => Err("коллекция Fabric доступна только для чтения".into()),
        };
    }
    match (view, name, args) {
        (View::Optional(m), "isPresent", []) => Ok(flag(m.is_some())),
        (View::Optional(m), "isEmpty", []) => Ok(flag(m.is_none())),
        (View::Optional(Some(m)), "get" | "orElseThrow", [])
        | (View::Optional(Some(m)), "orElse", [_]) => Ok(View::Container(m.clone()).value()),
        (View::Optional(None), "orElse", [fallback]) => Ok(fallback.clone()),
        (View::Optional(None), "get" | "orElseThrow", []) => Err("мод отсутствует в Optional".into()),
        (View::Container(m), "getMetadata", []) => Ok(View::Metadata(m.clone()).value()),
        // Создаём контейнеры только для самостоятельных модов из fabric.mod.json.
        // В поле jars разрешены только библиотеки без описаний модов.
        (View::Container(_), "getContainingMod", []) => Ok(View::Optional(None).value()),
        (View::Container(_), "getContainedMods", []) => Ok(View::All(Arc::default()).value()),
        (View::Metadata(_), "getType", []) => Value::text("fabric"),
        (View::Metadata(m), "getLicense", []) => Ok(View::Licenses(m.clone()).value()),
        (View::Metadata(m), "getProvides", []) => Ok(View::Provides(m.clone()).value()),
        (View::Metadata(m), "getAuthors", []) => Ok(View::People(m.clone(), Group::Authors).value()),
        (View::Metadata(m), "getContributors", []) => Ok(View::People(m.clone(), Group::Contributors).value()),
        (View::Metadata(m), "containsCustomValue", [Value::Str(key)]) => Ok(flag(m.0.custom_keys.binary_search(key).is_ok())),
        (View::Person(m, group, index), "getName", []) => Value::text(group.names(m).get(*index).ok_or(INVALID)?.clone()),
        (View::Metadata(m), "getId", []) => Value::text(m.0.id.clone()),
        (View::Metadata(m), "getName", []) => Value::text(m.0.name.clone()),
        (View::Metadata(m), "getDescription", []) => Value::text(m.0.description.clone()),
        (View::Metadata(m), "getVersion", []) => Ok(View::Version(m.clone()).value()),
        (View::Version(m), "getFriendlyString", []) => Value::text(m.0.version.clone()),
        (View::Parsed(v), "getFriendlyString", []) => Value::text(v.0.clone()),
        _ => Err(INVALID.into()),
    }
}

pub(super) fn apply(run: &mut Run<'_>, k: &Member, this: &Value, args: &[Value]) -> Result<Option<Value>> {
    // В каждом моде сверяем основной id и ищем псевдоним двоичным поиском.
    // Один id занимает не более 64 байт.
    let cost = match (this, k.name.as_ref()) {
        (Value::Null, "parse") => match args {
            [Value::Str(s)] => 1 + s.len().min(crate::version::MAX_BYTES) / 16,
            _ => 0,
        },
        (Value::Host(Handle::Loader), "isModLoaded" | "getModContainer") =>
            run.state.fabric_mods.iter().map(FabricMod::lookup_cost).sum(),
        (Value::Host(Handle::FabricInfo(View::All(all))), "contains") => all.len(),
        (Value::Host(Handle::FabricInfo(View::Provides(m))), "contains") => 4 * m.0.provides.len(),
        (Value::Host(Handle::FabricInfo(View::Metadata(m))), "containsCustomValue") => {
            let bytes = match args { [Value::Str(s)] => s.len(), _ => 0 };
            (1 + bytes / 16) * (1 + m.0.custom_keys.len().next_power_of_two().ilog2() as usize)
        }
        (Value::Host(Handle::FabricInfo(View::Licenses(m))), "contains") => {
            // Суммарная длина всех строк ограничена размером описания мода.
            let n = m.0.licenses.len();
            let bytes = match args { [Value::Str(s)] => s.len(), _ => 0 };
            n + n.saturating_mul(bytes).min(crate::MAX_DESCRIPTOR) / 16
        }
        _ => 0,
    };
    run.charge(cost)?;
    read(&run.state.fabric_mods, k, this, args).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::collections::iterate;
    use crate::runtime::{Program, State};

    fn key(owner: &str, name: &str, desc: &str) -> Member {
        Member { owner: owner.into(), name: name.into(), desc: desc.into() }
    }

    fn descriptor(kind: Kind) -> Descriptor {
        Descriptor {
            observer_classes: vec![], observers: vec![],
            info: crate::Info { kind, name: "sample".into(), version: "1.0".into() },
            display_name: "Проба".into(), description: None, licenses: Default::default(),
            authors: Default::default(), contributors: Default::default(), custom_keys: Default::default(),
            provides: Default::default(),
            permissions: Default::default(), entries: vec![], commands: vec![],
        }
    }

    fn program() -> Program {
        Program { descriptor: descriptor(Kind::Fabric), classes: Default::default(), bindings: Default::default() }
    }

    fn session<'a>(program: &'a Program, state: &'a mut State) -> Run<'a> {
        Run {
            program, state, input: Default::default(), output: Default::default(),
            fuel: 64, enabling: false, completing: false,
        }
    }

    #[test]
    fn version_calls_require_exact_owner_mode_and_descriptor() {
        for (name, desc, expected) in [("parse", PARSE, Mode::Static),
            ("getFriendlyString", "()Ljava/lang/String;", Mode::Virtual)] {
            let k = key(VERSION, name, desc);
            for mode in [Mode::Static, Mode::Virtual, Mode::Special] {
                assert_eq!(crate::api::resolve(&k, false, mode).is_some(), mode == expected);
            }
            assert!(!resolve(&key(METADATA, name, desc), expected));
            assert!(!resolve(&key(VERSION, name, "()Ljava/lang/Object;"), expected));
        }
        assert!(!resolve(&key(VERSION, "parse", "(Ljava/lang/Object;)Lnet/fabricmc/loader/api/Version;"), Mode::Static));
    }

    #[test]
    fn parsed_versions_preserve_spelling_and_have_independent_references() {
        let mods = Arc::default();
        let parse = key(VERSION, "parse", PARSE);
        let friendly = key(VERSION, "getFriendlyString", "()Ljava/lang/String;");
        let m = FabricMod::from_descriptor(&descriptor(Kind::Fabric)).unwrap();
        let metadata = View::Metadata(m).value();
        let get = key(METADATA, "getVersion", "()Lnet/fabricmc/loader/api/Version;");
        let original = read(&mods, &get, &metadata, &[]).unwrap();
        assert_eq!(read(&mods, &get, &metadata, &[]).unwrap(), original);
        for text in ["1.0", "26.3.0", "1.2.3-rc.2+Build.007", "nightly-42", "dev_local"] {
            let args = [Value::Str(text.into())];
            let version = read(&mods, &parse, &Value::Null, &args).unwrap();
            assert_eq!(version, version.clone());
            assert_ne!(version, read(&mods, &parse, &Value::Null, &args).unwrap());
            assert_ne!(version, original);
            let Value::Host(Handle::FabricInfo(view)) = &version else { panic!() };
            assert!(view.instance(VERSION) && view.instance("java/lang/Comparable"));
            assert!(!view.instance(METADATA));
            assert_eq!(read(&mods, &friendly, &version, &[]), Value::text(text));
            assert_eq!(read(&mods, &friendly, &version, &[]) == read(&mods, &friendly, &original, &[]), text == "1.0");
            assert!(read(&mods, &friendly, &version, &args).is_err());
        }
        assert!(read(&mods, &friendly, &metadata, &[]).is_err());
        assert!(read(&mods, &friendly, &Value::Null, &[]).is_err());
    }

    #[test]
    fn parse_rejects_bad_inputs_and_charges_for_version_bytes() {
        let program = program();
        let mut state = State::default();
        let mut run = session(&program, &mut state);
        let parse = key(VERSION, "parse", PARSE);
        let mods = Arc::default();
        for text in ["", " ", " 1", "a\0b", "dev\n", "a/b", "1..2", "1.2-rc.01", "1.2+", "*", "1.x", ">=1"] {
            assert!(read(&mods, &parse, &Value::Null, &[Value::Str(text.into())]).is_err(), "{text:?}");
        }
        let max = crate::version::MAX_BYTES;
        let args = [Value::Str("a".repeat(max).into())];
        let long = Value::Str("a".repeat(max + 1).into());
        for bad in [vec![], vec![Value::Null], vec![Value::Int(1)], vec![long], vec![args[0].clone(); 2]] {
            assert!(read(&mods, &parse, &Value::Null, &bad).is_err());
        }
        assert!(read(&mods, &parse, &Value::Host(Handle::Loader), &args).is_err());
        run.fuel = 16;
        assert!(apply(&mut run, &parse, &Value::Null, &args).is_err());
        run.fuel = 17;
        assert!(apply(&mut run, &parse, &Value::Null, &args).unwrap().is_some());
        assert_eq!(run.fuel, 0);
    }

    #[test]
    fn people_are_read_only_scoped_to_the_group_and_snapshot() {
        let mut d = descriptor(Kind::Fabric);
        d.authors = Arc::from([Text::from("Аня"), Text::from("Аня")]);
        d.contributors = Arc::from([Text::from("Аня")]);
        d.custom_keys = Arc::from([Text::from("demo:key")]);
        let m = FabricMod::from_descriptor(&d).unwrap();
        let authors = View::People(m.clone(), Group::Authors);
        let first = authors.element(0).unwrap();
        assert_ne!(first, authors.element(1).unwrap());
        assert!(authors.element(2).is_none());
        assert!(authors.contains(&first));
        assert!(!View::People(m.clone(), Group::Contributors).contains(&first));
        assert!(!View::People(FabricMod::from_descriptor(&d).unwrap(), Group::Authors).contains(&first));
        let mods = Arc::default();
        assert_eq!(read(&mods, &key(PERSON, "getName", "()Ljava/lang/String;"), &first, &[]), Value::text("Аня"));
        assert!(read(&mods, &key(COLLECTION, "clear", "()V"), &authors.value(), &[]).is_err());
        let custom = key(METADATA, "containsCustomValue", "(Ljava/lang/String;)Z");
        let metadata = View::Metadata(m).value();
        for (name, found) in [("demo:key", true), ("Demo:key", false), ("demo", false)] {
            assert_eq!(read(&mods, &custom, &metadata, &[Value::Str(name.into())]), Ok(flag(found)));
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
        let program = program();
        let mut state = State::default();
        let mut run = session(&program, &mut state);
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
    fn container_and_metadata_calls_require_exact_virtual_signatures() {
        for (owner, name, desc) in [
            (CONTAINER, "getContainingMod", "()Ljava/util/Optional;"),
            (CONTAINER, "getContainedMods", "()Ljava/util/Collection;"),
            (METADATA, "getLicense", "()Ljava/util/Collection;"),
            (METADATA, "getProvides", "()Ljava/util/Collection;"),
            (METADATA, "getType", "()Ljava/lang/String;"),
        ] {
            let k = key(owner, name, desc);
            assert!(resolve(&k, Mode::Virtual));
            assert!(!resolve(&k, Mode::Special));
            assert!(!resolve(&k, Mode::Static));
            assert!(!resolve(&key(owner, name, "()Ljava/lang/Object;"), Mode::Virtual));
        }
        assert!(!resolve(&key(METADATA, "getProvides", "()Ljava/util/List;"), Mode::Virtual));
    }

    #[test]
    fn top_level_mod_has_no_parent_children_or_implicit_license() {
        let program = program();
        let mut state = State::default();
        let mut run = session(&program, &mut state);
        let own = FabricMod::from_descriptor(&program.descriptor).unwrap();
        let mut peer = descriptor(Kind::Fabric);
        peer.info.name = "peer".into();
        let mods = Arc::from([own.clone(), FabricMod::from_descriptor(&peer).unwrap()]);
        let container = View::Container(own.clone()).value();
        let metadata = View::Metadata(own).value();
        let parent = key(CONTAINER, "getContainingMod", "()Ljava/util/Optional;");
        let absent = read(&mods, &parent, &container, &[]).unwrap();
        assert_eq!(read(&mods, &key(OPTIONAL, "isPresent", "()Z"), &absent, &[]), Ok(flag(false)));
        assert!(read(&mods, &parent, &metadata, &[]).is_err());
        assert_eq!(read(&mods, &key(METADATA, "getType", "()Ljava/lang/String;"), &metadata, &[]),
                   Value::text("fabric"));
        let children = key(CONTAINER, "getContainedMods", "()Ljava/util/Collection;");
        let licenses = key(METADATA, "getLicense", "()Ljava/util/Collection;");
        let aliases = key(METADATA, "getProvides", "()Ljava/util/Collection;");
        for view in [read(&mods, &children, &container, &[]).unwrap(), read(&mods, &licenses, &metadata, &[]).unwrap(),
                     read(&mods, &aliases, &metadata, &[]).unwrap()] {
            assert_eq!(read(&mods, &key(COLLECTION, "size", "()I"), &view, &[]), Ok(Value::Int(0)));
            assert_eq!(read(&mods, &key(COLLECTION, "isEmpty", "()Z"), &view, &[]), Ok(flag(true)));
            let contains = key(COLLECTION, "contains", "(Ljava/lang/Object;)Z");
            assert_eq!(read(&mods, &contains, &view, std::slice::from_ref(&container)), Ok(flag(false)));
            assert!(read(&mods, &key(COLLECTION, "clear", "()V"), &view, &[]).is_err());
            let start = key(COLLECTION, "iterator", "()Ljava/util/Iterator;");
            let it = iterate(&mut run, &start, &view, &[]).unwrap().unwrap();
            let has_next = key("java/util/Iterator", "hasNext", "()Z");
            assert_eq!(iterate(&mut run, &has_next, &it, &[]), Ok(Some(flag(false))));
        }
    }

    #[test]
    fn aliases_resolve_the_same_container_without_changing_snapshot_or_collection_size() {
        let mut program = program();
        program.descriptor.provides = Arc::from([Text::from("xx"), Text::from("aa")]);
        let m = FabricMod::from_descriptor(&program.descriptor).unwrap();
        assert_eq!(m.ids().collect::<Vec<_>>(), ["sample", "xx", "aa"]);
        let metadata = View::Metadata(m.clone()).value();
        let mut state = State::default();
        let mut run = session(&program, &mut state);
        run.state.fabric_mods = Arc::from([m.clone()]);
        let loader = Value::Host(Handle::Loader);
        let lookup = key(LOADER, "getModContainer", "(Ljava/lang/String;)Ljava/util/Optional;");
        let loaded = key(LOADER, "isModLoaded", "(Ljava/lang/String;)Z");
        let all = key(LOADER, "getAllMods", "()Ljava/util/Collection;");
        let list = read(&run.state.fabric_mods, &all, &loader, &[]).unwrap();
        let size = key(COLLECTION, "size", "()I");
        assert_eq!(read(&run.state.fabric_mods, &size, &list, &[]), Ok(Value::Int(1)));
        for id in ["sample", "aa", "xx"] {
            let args = [Value::text(id).unwrap()];
            assert_eq!(read(&run.state.fabric_mods, &loaded, &loader, &args), Ok(flag(true)));
            assert_eq!(read(&run.state.fabric_mods, &lookup, &loader, &args), Ok(View::Optional(Some(m.clone())).value()));
        }
        let get = key(METADATA, "getProvides", "()Ljava/util/Collection;");
        let view = apply(&mut run, &get, &metadata, &[]).unwrap().unwrap();
        let alias = [Value::text("aa").unwrap()];
        for name in ["add", "remove"] {
            let edit = key(COLLECTION, name, "(Ljava/lang/Object;)Z");
            assert!(apply(&mut run, &edit, &view, &alias).is_err());
        }
        let contains = key(COLLECTION, "contains", "(Ljava/lang/Object;)Z");
        run.fuel = 7;
        assert!(apply(&mut run, &contains, &view, &alias).is_err());
        run.fuel = 8;
        assert_eq!(apply(&mut run, &contains, &view, &alias), Ok(Some(flag(true))));
        assert_eq!(run.fuel, 0);
        run.fuel = 11;
        assert!(apply(&mut run, &lookup, &loader, &alias).is_err());
        run.fuel = 12;
        assert_eq!(apply(&mut run, &lookup, &loader, &alias), Ok(Some(View::Optional(Some(m)).value())));
        assert_eq!(run.fuel, 0);
        run.fuel = 32;
        let start = key("java/lang/Iterable", "iterator", "()Ljava/util/Iterator;");
        let it = iterate(&mut run, &start, &view, &[]).unwrap().unwrap();
        let replacement = FabricMod::from_descriptor(&descriptor(Kind::Fabric)).unwrap();
        run.state.fabric_mods = Arc::from([replacement]);
        assert_eq!(apply(&mut run, &loaded, &loader, &alias), Ok(Some(flag(false))));
        assert_eq!(apply(&mut run, &lookup, &loader, &alias), Ok(Some(View::Optional(None).value())));
        let next = key("java/util/Iterator", "next", "()Ljava/lang/Object;");
        for id in ["xx", "aa"] {
            assert_eq!(iterate(&mut run, &next, &it, &[]), Ok(Some(Value::Str(id.into()))));
        }
        assert!(iterate(&mut run, &next, &it, &[]).is_err());
    }

    #[test]
    fn license_iteration_preserves_snapshot_and_charges_for_membership() {
        let mut program = program();
        program.descriptor.licenses = Arc::from([Text::from("MIT"), Text::from("Apache-2.0")]);
        let mut state = State::default();
        let mut run = session(&program, &mut state);
        let first = FabricMod::from_descriptor(&program.descriptor).unwrap();
        let metadata = View::Metadata(first.clone()).value();
        run.state.fabric_mods = Arc::from([first]);
        let get = key(METADATA, "getLicense", "()Ljava/util/Collection;");
        let licenses = apply(&mut run, &get, &metadata, &[]).unwrap().unwrap();
        let start = key("java/lang/Iterable", "iterator", "()Ljava/util/Iterator;");
        let it = iterate(&mut run, &start, &licenses, &[]).unwrap().unwrap();
        let replacement = FabricMod::from_descriptor(&descriptor(Kind::Fabric)).unwrap();
        run.state.fabric_mods = Arc::from([replacement]);
        let next = key("java/util/Iterator", "next", "()Ljava/lang/Object;");
        for expected in ["MIT", "Apache-2.0"] {
            assert_eq!(iterate(&mut run, &next, &it, &[]), Ok(Some(Value::Str(expected.into()))));
        }
        assert!(iterate(&mut run, &next, &it, &[]).is_err());
        let contains = key(COLLECTION, "contains", "(Ljava/lang/Object;)Z");
        for wrong in [Value::Null, metadata, Value::Str("mit".into())] {
            assert_eq!(apply(&mut run, &contains, &licenses, &[wrong]), Ok(Some(flag(false))));
        }
        for method in ["add", "remove"] {
            let write = key(COLLECTION, method, "(Ljava/lang/Object;)Z");
            assert!(apply(&mut run, &write, &licenses, &[Value::Str("MIT".into())]).is_err());
        }
        let query = [Value::Str("MIT".into())];
        run.fuel = 1;
        assert!(apply(&mut run, &contains, &licenses, &query).is_err());
        run.fuel = 2;
        assert_eq!(apply(&mut run, &contains, &licenses, &query), Ok(Some(flag(true))));
        assert_eq!(run.fuel, 0);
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
