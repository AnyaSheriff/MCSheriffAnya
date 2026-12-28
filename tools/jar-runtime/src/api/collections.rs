//! Ограниченные коллекции Java SE 25. Сигнатуры и ссылки в contracts/collections.json.
//! Поиск линейный, без вызова кода плагина из equals или hashCode.
use crate::Result;
use crate::class::Member;
use crate::runtime::{Handle, MAX_DEPTH, MAX_STRING, Object, Run, State, Value};
use crate::translate::Mode;

const COLLECTION: &str = "java/util/Collection";
const ITERABLE: &str = "java/lang/Iterable";
const ITERATOR: &str = "java/util/Iterator";
const ITER_DESC: &str = "()Ljava/util/Iterator;";
const LIST: &str = "java/util/List";
const ARRAY_LIST: &str = "java/util/ArrayList";
const SET: &str = "java/util/Set";
const HASH_SET: &str = "java/util/HashSet";
const MAP: &str = "java/util/Map";
const HASH_MAP: &str = "java/util/HashMap";
pub(crate) const LIMIT: usize = 256;
const INDEX: &str = "индекс за границами списка";
const INVALID: &str = "недопустимый вызов метода коллекции";

const COLLECTIONS: &str = "java/util/Collections";
const OF_ARRAY: &str = "([Ljava/lang/Object;)Ljava/util/List;";

#[derive(Clone, Copy)]
enum Factory { Collections(usize), Of(usize), OfArray }

fn factory_kind(k: &Member) -> Option<Factory> {
    match (k.owner.as_ref(), k.name.as_ref(), k.desc.as_ref()) {
        (COLLECTIONS, "emptyList", "()Ljava/util/List;") => Some(Factory::Collections(0)),
        (COLLECTIONS, "singletonList", "(Ljava/lang/Object;)Ljava/util/List;") => Some(Factory::Collections(1)),
        (LIST, "of", OF_ARRAY) => Some(Factory::OfArray),
        (LIST, "of", desc) => {
            let mut types = desc.strip_prefix('(')?.strip_suffix(")Ljava/util/List;")?;
            let mut n = 0;
            while !types.is_empty() {
                if n == 10 { return None; }
                types = types.strip_prefix("Ljava/lang/Object;")?;
                n += 1;
            }
            Some(Factory::Of(n))
        }
        _ => None,
    }
}

fn array_items<'a>(state: &'a State, args: &[Value]) -> Result<&'a [Value]> {
    let [array] = args else { return Err(INVALID.into()) };
    match state.get(array)? {
        Object::Array(data) | Object::StringArray(data) | Object::GuestArray { items:data, .. } => Ok(data),
        _ => Err("List.of ожидает массив ссылок".into()),
    }
}

pub(super) fn factory(run: &mut Run<'_>, k: &Member, args: &[Value]) -> Result<Value> {
    let kind = factory_kind(k).ok_or(INVALID)?;
    let count = match kind {
        Factory::OfArray => array_items(run.state, args)?.len(),
        Factory::Collections(n) | Factory::Of(n) if args.len() == n => n,
        _ => return Err(INVALID.into()),
    };
    if count > LIMIT { return Err(format!("в списке больше {LIMIT} элементов")); }
    run.charge(count)?;
    // List.of(Object) сохраняет сам массив как элемент, List.of(Object[])
    // копирует его элементы. Последующие записи в массив список не меняют.
    let items = if matches!(kind, Factory::OfArray) { array_items(run.state, args)? } else { args };
    let non_null = !matches!(kind, Factory::Collections(_));
    for v in items {
        if non_null && *v == Value::Null { return Err("List.of не принимает null".into()); }
        if !matches!(v, Value::Ref(_)) { scalar(v)?; }
    }
    let list = Collection { kind: Kind::ReadOnly { non_null }, initialized: true, revision: 0, data: items.to_vec() };
    run.state.allocate(Object::Collection(list))
}

pub(super) fn resolve(k: &Member, mode: Mode) -> bool {
    if mode == Mode::Static { return factory_kind(k).is_some(); }
    let owner = k.owner.as_ref();
    let method = (k.name.as_ref(), k.desc.as_ref());
    if mode == Mode::Special {
        return matches!(owner, ARRAY_LIST | HASH_MAP | HASH_SET)
            && matches!(method, ("<init>", "()V" | "(I)V"));
    }
    matches!((owner, method),
        (ITERABLE | COLLECTION | LIST | ARRAY_LIST | SET | HASH_SET, ("iterator", ITER_DESC)) |
        (ITERATOR, ("hasNext", "()Z") | ("next", "()Ljava/lang/Object;")) |
        (COLLECTION | LIST | ARRAY_LIST | SET | HASH_SET | MAP | HASH_MAP,
            ("clear", "()V") | ("size", "()I") | ("isEmpty", "()Z")) |
        (COLLECTION | LIST | ARRAY_LIST | SET | HASH_SET,
            ("add" | "contains" | "remove", "(Ljava/lang/Object;)Z")) |
        (LIST | ARRAY_LIST, ("add", "(ILjava/lang/Object;)V")
            | ("get" | "remove", "(I)Ljava/lang/Object;")
            | ("set", "(ILjava/lang/Object;)Ljava/lang/Object;")
            | ("indexOf" | "lastIndexOf", "(Ljava/lang/Object;)I")
            | ("getFirst" | "getLast" | "removeFirst" | "removeLast", "()Ljava/lang/Object;")
            | ("addFirst" | "addLast", "(Ljava/lang/Object;)V")) |
        (MAP | HASH_MAP, ("containsKey" | "containsValue", "(Ljava/lang/Object;)Z")
            | ("get" | "remove", "(Ljava/lang/Object;)Ljava/lang/Object;")
            | ("put" | "putIfAbsent" | "replace" | "getOrDefault",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;")
            | ("remove", "(Ljava/lang/Object;Ljava/lang/Object;)Z")
            | ("replace", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z"))
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind { List, ReadOnly { non_null: bool }, Map, Set }

pub(crate) struct Collection {
    kind: Kind,
    initialized: bool,
    revision: u64,
    // В словаре ключ и значение лежат подряд. Сборщик видит все ссылки.
    data: Vec<Value>,
}

fn scalar(value: &Value) -> Result<()> {
    match value {
        Value::Null | Value::Str(_) | Value::Host(Handle::Uuid(_) | Handle::Class(_) | Handle::BoxedInt(_)
            | Handle::BoxedLong(_) | Handle::BoxedBool(_)) => Ok(()),
        _ => Err("для сравнения нужны строка, Class, UUID, Integer, Long, Boolean или null".into()),
    }
}

fn flag(value: bool) -> Option<Value> { Some(Value::Int(i32::from(value))) }

// Формат AbstractCollection.toString и AbstractMap.toString. Вложенные
// значения пишем в общий буфер без вызова произвольного кода плагина.
pub(crate) fn render(state: &State, value: &Value, fuel: &mut usize) -> Result<String> {
    fn append(out: &mut String, s: &str) -> Result<()> {
        if s.len() > MAX_STRING - out.len() { return Err("слишком длинная строка".into()); }
        out.push_str(s);
        Ok(())
    }

    fn visit(state: &State, value: &Value, fuel: &mut usize, path: &mut Vec<usize>, out: &mut String) -> Result<()> {
        let Value::Ref(id) = value else {
            return match value {
                Value::Str(s) | Value::Host(Handle::Uuid(s) | Handle::Material(s)) => append(out, s),
                _ => append(out, &value.display()?),
            };
        };
        let collection = match state.get(value)? {
            Object::Buffer(s) => return append(out, s),
            Object::Io(super::io::Resource::Path(s) | super::io::Resource::Uri(s)) => return append(out, s),
            Object::GameText { text, style } => {
                let style = style.as_ref().ok_or("у текста не задан стиль")?;
                if text.is_empty() { append(out, "empty")?; }
                else {
                    append(out, "literal{")?;
                    append(out, text)?;
                    append(out, "}")?;
                }
                if **style != super::style::Style::default() {
                    append(out, "[style=")?;
                    append(out, style.display())?;
                    append(out, "]")?;
                }
                return Ok(());
            }
            Object::Collection(c) if c.initialized => c,
            _ => return Err("неподдерживаемое преобразование объекта в строку".into()),
        };
        if path.len() >= MAX_DEPTH { return Err("слишком глубокая вложенность коллекций".into()); }
        if path.contains(id) { return Err("цикл при преобразовании коллекции в строку".into()); }
        path.push(*id);
        let map = collection.kind == Kind::Map;
        let (open, close, direct) = if map { ("{", "}", "(this Map)") } else { ("[", "]", "(this Collection)") };
        append(out, open)?;
        for (i, item) in collection.values().iter().enumerate() {
            *fuel = fuel.checked_sub(1).ok_or("превышен лимит операций JAR")?;
            if i != 0 { append(out, if map && i % 2 == 1 { "=" } else { ", " })?; }
            if item == value { append(out, direct)?; }
            else { visit(state, item, fuel, path, out)?; }
        }
        path.pop();
        append(out, close)
    }

    let mut out = String::new();
    visit(state, value, fuel, &mut Vec::new(), &mut out)?;
    Ok(out)
}

// Итератор занимает один слот. Для Java удерживаем ссылку на исходную
// коллекцию, для Fabric — уже выданный неизменяемый снимок без копии списка.
pub(super) fn iterate(run: &mut Run<'_>, k: &Member, this: &Value, args: &[Value]) -> Result<Option<Value>> {
    if !args.is_empty() || !resolve(k, Mode::Virtual) { return Err(INVALID.into()); }
    run.charge(1)?;
    if k.name.as_ref() == "iterator" {
        let revision = match this {
            Value::Host(Handle::FabricInfo(view)) if view.instance(&k.owner) => 0,
            Value::Ref(_) => {
                let Object::Collection(c) = run.state.get(this)? else { return Err(INVALID.into()) };
                if !c.initialized || !c.instance(&k.owner) || c.revision == u64::MAX {
                    return Err(INVALID.into());
                }
                c.revision
            }
            _ => return Err(INVALID.into()),
        };
        let cursor = Object::Iterator { source: this.clone(), revision, index: 0 };
        return run.state.allocate(cursor).map(Some);
    }
    if k.owner.as_ref() != ITERATOR { return Err(INVALID.into()); }
    let Object::Iterator { source, revision, index } = run.state.get(this)? else { return Err(INVALID.into()) };
    let check = k.name.as_ref() == "hasNext";
    let item = match source {
        Value::Host(Handle::FabricInfo(view)) => {
            if check { return Ok(flag(*index < view.collection_len()?)); }
            view.element(*index)
        }
        _ => {
            let Object::Collection(c) = run.state.get(source)? else { return Err(INVALID.into()) };
            if c.revision != *revision { return Err("коллекция изменилась во время обхода".into()); }
            if check { return Ok(flag(*index < c.data.len())); }
            c.data.get(*index).cloned()
        }
    }.ok_or("в итераторе больше нет элементов")?;
    let Object::Iterator { index, .. } = run.state.get_mut(this)? else { return Err(INVALID.into()) };
    *index += 1;
    Ok(Some(item))
}

impl Collection {
    /// Снимок строк API без промежуточного массива в куче плагина.
    pub(super) fn string_list<'a>(items: impl Iterator<Item = &'a str>) -> Result<Self> {
        let data = items.take(LIMIT + 1).map(Value::text).collect::<Result<Vec<_>>>()?;
        if data.len() > LIMIT { return Err(format!("в списке больше {LIMIT} элементов")); }
        Ok(Self { kind: Kind::ReadOnly { non_null: true }, initialized: true, revision: 0, data })
    }

    pub(crate) fn new(owner: &str) -> Option<Self> {
        let kind = match owner {
            ARRAY_LIST => Kind::List,
            HASH_MAP => Kind::Map,
            HASH_SET => Kind::Set,
            _ => return None,
        };
        Some(Self { kind, initialized: false, revision: 0, data: Vec::new() })
    }

    pub(crate) fn instance(&self, ty: &str) -> bool {
        match ty {
            "java/lang/Object" | "java/io/Serializable" => true,
            "java/lang/Cloneable" => !matches!(self.kind, Kind::ReadOnly { .. }),
            ITERABLE | COLLECTION => self.kind != Kind::Map,
            "java/util/AbstractCollection" => matches!(self.kind, Kind::List | Kind::Set),
            ARRAY_LIST | "java/util/AbstractList" => self.kind == Kind::List,
            LIST | "java/util/RandomAccess" | "java/util/SequencedCollection" => self.is_list(),
            MAP | HASH_MAP | "java/util/AbstractMap" => self.kind == Kind::Map,
            SET | HASH_SET | "java/util/AbstractSet" => self.kind == Kind::Set,
            _ => false,
        }
    }

    pub(crate) fn slots(&self) -> usize { self.data.len() }
    pub(crate) fn values(&self) -> &[Value] { &self.data }

    fn is_list(&self) -> bool { matches!(self.kind, Kind::List | Kind::ReadOnly { .. }) }

    pub(crate) fn list(&self) -> Option<&[Value]> {
        (self.initialized && self.is_list()).then_some(self.data.as_slice())
    }

    fn width(&self) -> usize { if self.kind == Kind::Map { 2 } else { 1 } }
    fn len(&self) -> usize { self.slots() / self.width() }

    pub(crate) fn cost(&self, k: &Member, args: &[Value]) -> usize {
        let name = k.name.as_ref();
        if matches!(name, "size" | "isEmpty" | "getFirst" | "getLast" | "set" | "<init>")
            || (name == "get" && self.is_list()) {
            return 1;
        }
        let bytes = |v: &Value| match v {
            Value::Str(s) | Value::Host(Handle::Class(s) | Handle::Uuid(s)) => s.len(),
            _ => 0,
        };
        let scan = !self.is_list() || matches!(name, "contains" | "indexOf" | "lastIndexOf")
            || (name == "remove" && k.desc.starts_with("(L"));
        let work = if scan { args.first().map_or(0, bytes) / 16 } else { 0 };
        // Стоимость перемещения элементов и сравнения длинных общих префиксов.
        1 + self.slots() + self.len() * work + args.get(1).map_or(0, bytes) / 16
    }

    fn reserve_item(&self, free: usize) -> Result<()> {
        if self.len() >= LIMIT { return Err(format!("в коллекции уже {LIMIT} элементов")); }
        if free < self.width() { return Err("общий лимит значений JAR".into()); }
        Ok(())
    }

    fn trim(&mut self) {
        if self.data.capacity() > 2 * self.slots() { self.data.shrink_to_fit(); }
    }

    // До изменения проверяются аргументы, границы и остаток общего лимита.
    // None соответствует void, Some(Value::Null) возвращает Java-ссылку null.
    pub(crate) fn apply(&mut self, k: &Member, args: &[Value], free: usize) -> Result<Option<Value>> {
        let name = k.name.as_ref();
        let init = name == "<init>";
        let mode = if init { Mode::Special } else { Mode::Virtual };
        if !self.instance(&k.owner) || !resolve(k, mode) || self.initialized == init {
            return Err(INVALID.into());
        }
        if init {
            match (k.desc.as_ref(), args) {
                ("()V", []) => (),
                ("(I)V", [Value::Int(n)]) if (0..=LIMIT as i32).contains(n) => (),
                _ => return Err(format!("начальная ёмкость коллекции должна быть от 0 до {LIMIT}")),
            }
            // Память выделяется по мере добавления.
            self.initialized = true;
            return Ok(None);
        }
        if let Kind::ReadOnly { non_null } = self.kind {
            if !matches!(name, "size" | "isEmpty" | "contains" | "indexOf" | "lastIndexOf" |
                "get" | "getFirst" | "getLast") {
                return Err("список доступен только для чтения".into());
            }
            if non_null && matches!(args, [Value::Null]) { return Err("List.of не принимает null".into()); }
        }
        // Отличаем индекс от элемента даже для двух перегрузок remove.
        // Ссылки на объекты плагина можно хранить, снимки событий нельзя.
        let mut params = &k.desc[1..];
        for value in args {
            if let Some(rest) = params.strip_prefix('I') {
                value.int()?;
                params = rest;
            } else {
                params = params.strip_prefix("Ljava/lang/Object;").ok_or(INVALID)?;
                if !matches!(value, Value::Ref(_)) { scalar(value)?; }
            }
        }
        if !params.starts_with(')') { return Err(INVALID.into()); }
        let before = self.data.len();
        let result = match (name, args) {
            ("size", []) => Ok(Some(Value::Int(self.len() as i32))),
            ("isEmpty", []) => Ok(flag(self.data.is_empty())),
            ("clear", []) => { self.data = Vec::new(); Ok(None) }
            _ if self.kind == Kind::Map => self.map(name, args, free),
            _ => self.sequence(name, args, free),
        }?;
        // Запрещаем продолжать обход и после set, не меняющего размер.
        // Неудачное удаление и повторный add в множестве обход не прерывают.
        if self.kind != Kind::Map && (before != self.data.len() || name == "set") {
            self.revision = self.revision.saturating_add(1);
        }
        Ok(result)
    }

    fn sequence(&mut self, name: &str, args: &[Value], free: usize) -> Result<Option<Value>> {
        match (name, args) {
            ("add" | "addFirst" | "addLast", [value]) => {
                if self.kind == Kind::Set {
                    scalar(value)?;
                    if self.data.contains(value) { return Ok(flag(false)); }
                }
                self.reserve_item(free)?;
                if name == "addFirst" { self.data.insert(0, value.clone()); }
                else { self.data.push(value.clone()); }
                Ok(if name == "add" { flag(true) } else { None })
            }
            ("add", [Value::Int(index), value]) => {
                let i = *index as usize;
                if i > self.len() { return Err(INDEX.into()); }
                self.reserve_item(free)?;
                self.data.insert(i, value.clone());
                Ok(None)
            }
            ("set", [Value::Int(index), value]) => {
                let slot = self.data.get_mut(*index as usize).ok_or(INDEX)?;
                Ok(Some(std::mem::replace(slot, value.clone())))
            }
            ("get" | "remove", [Value::Int(_)])
            | ("getFirst" | "getLast" | "removeFirst" | "removeLast", []) => {
                let i = match args {
                    [Value::Int(index)] => *index as usize,
                    _ if name.ends_with("Last") => self.len().checked_sub(1).ok_or(INDEX)?,
                    _ => 0,
                };
                if i >= self.len() { return Err(INDEX.into()); }
                if name.starts_with("get") { return Ok(Some(self.data[i].clone())); }
                let old = self.data.remove(i);
                self.trim();
                Ok(Some(old))
            }
            ("contains" | "indexOf" | "lastIndexOf" | "remove", [value]) => {
                scalar(value)?;
                let position = if name == "lastIndexOf" {
                    self.data.iter().rposition(|v| v == value)
                } else {
                    self.data.iter().position(|v| v == value)
                };
                if name == "remove" && let Some(i) = position {
                    self.data.remove(i);
                    self.trim();
                }
                if matches!(name, "indexOf" | "lastIndexOf") {
                    Ok(Some(Value::Int(position.map_or(-1, |i| i as i32))))
                } else { Ok(flag(position.is_some())) }
            }
            _ => Err(INVALID.into()),
        }
    }

    fn map(&mut self, name: &str, args: &[Value], free: usize) -> Result<Option<Value>> {
        let (key, tail) = args.split_first().ok_or(INVALID)?;
        scalar(key)?;
        if name == "containsValue" {
            return Ok(flag(self.data.as_chunks::<2>().0.iter().any(|p| &p[1] == key)));
        }
        let index = self.data.as_chunks::<2>().0.iter().position(|p| &p[0] == key).map(|i| 2 * i);
        match (name, tail) {
            ("containsKey", []) => Ok(flag(index.is_some())),
            ("get", []) | ("getOrDefault", [_]) => {
                let fallback = tail.first().unwrap_or(&Value::Null);
                Ok(Some(index.map_or(fallback, |i| &self.data[i + 1]).clone()))
            }
            ("put" | "putIfAbsent" | "replace", [value]) => {
                if let Some(i) = index {
                    let slot = &mut self.data[i + 1];
                    if name == "putIfAbsent" && *slot != Value::Null { return Ok(Some(slot.clone())); }
                    return Ok(Some(std::mem::replace(slot, value.clone())));
                }
                if name != "replace" {
                    self.reserve_item(free)?;
                    self.data.push(key.clone());
                    self.data.push(value.clone());
                }
                Ok(Some(Value::Null))
            }
            ("remove", []) => {
                let Some(i) = index else { return Ok(Some(Value::Null)) };
                let old = self.data[i + 1].clone();
                self.data.drain(i..i + 2);
                self.trim();
                Ok(Some(old))
            }
            ("remove", [expected]) | ("replace", [expected, _]) => {
                scalar(expected)?;
                let Some(i) = index else { return Ok(flag(false)) };
                scalar(&self.data[i + 1])?;
                if &self.data[i + 1] != expected { return Ok(flag(false)); }
                if let Some(value) = tail.get(1) { self.data[i + 1] = value.clone(); }
                else { self.data.drain(i..i + 2); self.trim(); }
                Ok(flag(true))
            }
            _ => Err(INVALID.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class::{Signature, Type};
    use Value::{Host, Int, Null, Ref};

    const OBJ_BOOL: &str = "(Ljava/lang/Object;)Z";
    const OBJ_OBJ: &str = "(Ljava/lang/Object;)Ljava/lang/Object;";
    const TWO_OBJ: &str = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
    const TWO_BOOL: &str = "(Ljava/lang/Object;Ljava/lang/Object;)Z";
    const AT_INDEX: &str = "(I)Ljava/lang/Object;";

    fn member(owner: &str, name: &str, desc: &str) -> Member {
        Member { owner: owner.into(), name: name.into(), desc: desc.into() }
    }

    fn empty(owner: &str) -> Collection {
        let mut c = Collection::new(owner).unwrap();
        assert_eq!(c.apply(&member(owner, "<init>", "()V"), &[], 0), Ok(None));
        c
    }

    fn text(s: &str) -> Value { Value::text(s).unwrap() }

    #[test]
    fn render_handles_shared_values_and_charges_each_visit() {
        with_run(|run| {
            let list = run.state.allocate(Object::Collection(empty(ARRAY_LIST))).unwrap();
            let map = run.state.allocate(Object::Collection(empty(HASH_MAP))).unwrap();
            let set = run.state.allocate(Object::Collection(empty(HASH_SET))).unwrap();
            let buffer = run.state.allocate(Object::Buffer("текст".into())).unwrap();
            run.state.collection(&map, &member(MAP, "put", TWO_OBJ), &[text("v"), buffer]).unwrap();
            run.state.collection(&set, &member(SET, "add", OBJ_BOOL), &[Host(Handle::BoxedBool(true))]).unwrap();
            let readonly = factory(run, &member(LIST, "of", "(Ljava/lang/Object;)Ljava/util/List;"), &[set]).unwrap();
            for item in [text("A"), Null, map.clone(), map, readonly] {
                run.state.collection(&list, &member(LIST, "add", OBJ_BOOL), &[item]).unwrap();
            }
            let mut fuel = 11;
            assert_eq!(render(run.state, &list, &mut fuel).unwrap(), "[A, null, {v=текст}, {v=текст}, [[true]]]");
            assert_eq!(fuel, 0);
            assert!(render(run.state, &list, &mut fuel).is_err());
        });
    }

    #[test]
    fn render_marks_direct_self_and_rejects_indirect_cycles_and_unknown_objects() {
        let mut state = State::default();
        let mut fuel = 100;
        let list = state.allocate(Object::Collection(empty(ARRAY_LIST))).unwrap();
        let map = state.allocate(Object::Collection(empty(HASH_MAP))).unwrap();
        let add = member(LIST, "add", OBJ_BOOL);
        let put = member(MAP, "put", TWO_OBJ);
        state.collection(&list, &add, std::slice::from_ref(&list)).unwrap();
        state.collection(&map, &put, &[Null, map.clone()]).unwrap();
        assert_eq!(render(&state, &list, &mut fuel).unwrap(), "[(this Collection)]");
        assert_eq!(render(&state, &map, &mut fuel).unwrap(), "{null=(this Map)}");
        state.collection(&map, &put, &[Null, list.clone()]).unwrap();
        state.collection(&list, &add, &[map]).unwrap();
        assert!(render(&state, &list, &mut fuel).is_err());
        let array = state.allocate(Object::Array(vec![])).unwrap();
        assert!(render(&state, &array, &mut fuel).is_err());
    }

    #[test]
    fn render_bounds_utf8_bytes_and_collection_depth() {
        with_run(|run| {
            let single = member(COLLECTIONS, "singletonList", "(Ljava/lang/Object;)Ljava/util/List;");
            let mut fuel = 1000;
            let full = factory(run, &single, &[text(&"я".repeat((MAX_STRING - 2) / 2))]).unwrap();
            assert_eq!(render(run.state, &full, &mut fuel).unwrap().len(), MAX_STRING);
            let long = factory(run, &single, &[text(&"x".repeat(MAX_STRING - 1))]).unwrap();
            assert!(render(run.state, &long, &mut fuel).is_err());
            let mut nested = Null;
            for _ in 0..MAX_DEPTH { nested = factory(run, &single, &[nested]).unwrap(); }
            assert!(render(run.state, &nested, &mut fuel).is_ok());
            let too_deep = factory(run, &single, &[nested]).unwrap();
            assert!(render(run.state, &too_deep, &mut fuel).is_err());
        });
    }

    fn with_run(test: impl FnOnce(&mut Run<'_>)) {
        let program = crate::runtime::Program {
            descriptor: crate::descriptor::Descriptor {
                observer_classes: vec![], observers: vec![],
                info: crate::Info { name: "probe".into(), version: "1".into(), kind: crate::Kind::Bukkit },
                display_name: "Probe".into(), description: None, licenses: Default::default(),
                authors: Default::default(), contributors: Default::default(), custom_keys: Default::default(),
                provides: Default::default(), permissions: Default::default(),
                entries: vec![], commands: vec![],
            },
            classes: Default::default(), bindings: Default::default(),
        };
        let mut state = State::default();
        test(&mut Run {
            program: &program, state: &mut state, input: Default::default(),
            output: Default::default(), fuel: 50_000, enabling: false, completing: false,
        });
    }

    fn elements<'a>(state: &'a State, value: &Value) -> &'a [Value] {
        let Object::Collection(c) = state.get(value).unwrap() else { panic!("ожидается список") };
        assert!(c.instance(LIST) && c.instance(COLLECTION) && !c.instance(ARRAY_LIST));
        c.list().unwrap()
    }

    fn cursor(run: &mut Run<'_>, source: &Value, owner: &str) -> Result<Value> {
        iterate(run, &member(owner, "iterator", ITER_DESC), source, &[])?.ok_or(INVALID.into())
    }

    fn has_next(run: &mut Run<'_>, it: &Value) -> Result<Option<Value>> {
        iterate(run, &member(ITERATOR, "hasNext", "()Z"), it, &[])
    }

    fn next(run: &mut Run<'_>, it: &Value) -> Result<Option<Value>> {
        iterate(run, &member(ITERATOR, "next", "()Ljava/lang/Object;"), it, &[])
    }

    #[test]
    fn public_signatures_bind_only_in_the_correct_mode_and_return_the_declared_type() {
        let data: serde_json::Value = serde_json::from_str(include_str!("../../contracts/collections.json")).unwrap();
        let mut keys = std::collections::BTreeSet::new();
        for row in data["methods"].as_array().unwrap() {
            let k = member(row["owner"].as_str().unwrap(), row["name"].as_str().unwrap(),
                row["descriptor"].as_str().unwrap());
            assert!(keys.insert(k.clone()), "{k}");
            let static_ = row["static"].as_bool().unwrap();
            let source = row["source"].as_u64().unwrap() as usize;
            assert_eq!(data["sources"][source], format!(
                "https://docs.oracle.com/en/java/javase/25/docs/api/java.base/{}.html", k.owner));
            let init = k.name.as_ref() == "<init>";
            let mode = if static_ { Mode::Static } else if init { Mode::Special } else { Mode::Virtual };
            for test in [Mode::Virtual, Mode::Special, Mode::Static] {
                assert_eq!(resolve(&k, test), mode == test, "{k}");
                assert_eq!(crate::api::resolve(&k, false, test).is_some(), mode == test, "{k}");
            }
            let sig = Signature::parse(&k.desc).unwrap();
            if k.name.as_ref() == "iterator" || k.owner.as_ref() == ITERATOR {
                with_run(|run| {
                    let owner = if matches!(k.owner.as_ref(), SET | HASH_SET) { HASH_SET } else { ARRAY_LIST };
                    let source = run.state.allocate(Object::Collection(empty(owner))).unwrap();
                    run.state.collection(&source, &member(COLLECTION, "add", OBJ_BOOL), &[Null]).unwrap();
                    let receiver = if k.owner.as_ref() == ITERATOR {
                        cursor(run, &source, ITERABLE).unwrap()
                    } else { source };
                    let result = iterate(run, &k, &receiver, &[]).unwrap().unwrap();
                    result.check(sig.result).unwrap();
                    if k.name.as_ref() == "iterator" {
                        assert!(crate::api::instance(run, &result, ITERATOR).unwrap());
                        assert!(!crate::api::instance(run, &result, ITERABLE).unwrap());
                    }
                });
                continue;
            }
            if static_ {
                with_run(|run| {
                    let values = vec![text("вариант"); sig.args.len()];
                    let args = if k.desc.as_ref() == OF_ARRAY {
                        vec![run.state.allocate(Object::StringArray(values.clone())).unwrap()]
                    } else { values.clone() };
                    let result = factory(run, &k, &args).unwrap();
                    result.check(sig.result).unwrap();
                    assert_eq!(elements(run.state, &result), values);
                });
                continue;
            }
            let args = sig.args.iter().map(|ty| match ty {
                Type::Int => Int(0),
                Type::Ref => Null,
                _ => panic!("{k}"),
            }).collect::<Vec<_>>();
            let mut matched = false;
            for owner in [ARRAY_LIST, HASH_MAP, HASH_SET] {
                let mut c = Collection::new(owner).unwrap();
                if !c.instance(&k.owner) { continue; }
                matched = true;
                if !init {
                    c.apply(&member(owner, "<init>", "()V"), &[], 0).unwrap();
                    if owner == HASH_MAP { c.apply(&member(MAP, "put", TWO_OBJ), &[Null, Null], 2).unwrap(); }
                    else { c.apply(&member(COLLECTION, "add", OBJ_BOOL), &[Null], 1).unwrap(); }
                }
                let result = c.apply(&k, &args, 2).unwrap_or_else(|e| panic!("{k} {e}"));
                match result {
                    None => assert_eq!(sig.result, Type::Void, "{k}"),
                    Some(v) => v.check(sig.result).unwrap_or_else(|e| panic!("{k} {e}")),
                }
            }
            assert!(matched, "{k}");
        }
        assert_eq!(keys.len(), 108);
        assert!(!resolve(&member(MAP, "remove", OBJ_BOOL), Mode::Virtual));
        assert!(!resolve(&member(SET, "remove", AT_INDEX), Mode::Virtual));
        assert!(!resolve(&member(LIST, "<init>", "()V"), Mode::Special));
        assert!(!resolve(&member(ITERATOR, "remove", "()V"), Mode::Virtual));
        assert!(!resolve(&member(ITERATOR, "next", "()Ljava/lang/String;"), Mode::Virtual));
        assert!(!resolve(&member(MAP, "iterator", ITER_DESC), Mode::Virtual));
    }

    #[test]
    fn independent_iterators_preserve_order_nulls_and_exhaustion() {
        with_run(|run| {
            let list = run.state.allocate(Object::Collection(empty(ARRAY_LIST))).unwrap();
            let empty_it = cursor(run, &list, ITERABLE).unwrap();
            assert_eq!(has_next(run, &empty_it), Ok(flag(false)));
            assert!(next(run, &empty_it).is_err());
            for item in [text("первый"), Null] {
                run.state.collection(&list, &member(LIST, "add", OBJ_BOOL), &[item]).unwrap();
            }
            let a = cursor(run, &list, LIST).unwrap();
            let b = cursor(run, &list, COLLECTION).unwrap();
            assert_ne!(a, b);
            assert_eq!(has_next(run, &a), Ok(flag(true)));
            assert_eq!(has_next(run, &a), Ok(flag(true)));
            assert_eq!(next(run, &a), Ok(Some(text("первый"))));
            assert_eq!(next(run, &a), Ok(Some(Null)));
            assert_eq!(has_next(run, &a), Ok(flag(false)));
            assert!(next(run, &a).is_err());
            assert_eq!(next(run, &b), Ok(Some(text("первый"))));
            let one = member(LIST, "of", "(Ljava/lang/Object;)Ljava/util/List;");
            let read_only = factory(run, &one, std::slice::from_ref(&list)).unwrap();
            let c = cursor(run, &read_only, LIST).unwrap();
            assert_eq!(next(run, &c), Ok(Some(list)));
        });
    }

    #[test]
    fn changing_a_sequence_invalidates_its_iterators_even_at_the_same_length() {
        with_run(|run| {
            let list = run.state.allocate(Object::Collection(empty(ARRAY_LIST))).unwrap();
            let add = member(COLLECTION, "add", OBJ_BOOL);
            run.state.collection(&list, &add, &[Null]).unwrap();
            let a = cursor(run, &list, LIST).unwrap();
            run.state.collection(&list, &member(LIST, "remove", AT_INDEX), &[Int(0)]).unwrap();
            run.state.collection(&list, &add, &[Null]).unwrap();
            assert!(has_next(run, &a).is_err());
            assert!(next(run, &a).is_err());
            let b = cursor(run, &list, LIST).unwrap();
            let set = member(LIST, "set", "(ILjava/lang/Object;)Ljava/lang/Object;");
            run.state.collection(&list, &set, &[Int(0), text("новый")]).unwrap();
            assert!(next(run, &b).is_err());
            let unique = run.state.allocate(Object::Collection(empty(HASH_SET))).unwrap();
            run.state.collection(&unique, &add, &[Null]).unwrap();
            let it = cursor(run, &unique, SET).unwrap();
            assert_eq!(run.state.collection(&unique, &add, &[Null]), Ok(flag(false)));
            assert_eq!(has_next(run, &it), Ok(flag(true)));
            run.state.collection(&unique, &member(SET, "clear", "()V"), &[]).unwrap();
            assert!(has_next(run, &it).is_err());
        });
    }

    #[test]
    fn iterators_check_receiver_fuel_and_shared_slot_limit() {
        with_run(|run| {
            let raw = run.state.allocate(Object::Collection(Collection::new(ARRAY_LIST).unwrap())).unwrap();
            let map = run.state.allocate(Object::Collection(empty(HASH_MAP))).unwrap();
            let list = run.state.allocate(Object::Collection(empty(ARRAY_LIST))).unwrap();
            for bad in [raw, map, Null, Host(Handle::Loader)] {
                assert!(cursor(run, &bad, ITERABLE).is_err());
            }
            assert!(cursor(run, &list, SET).is_err());
            assert!(next(run, &list).is_err());
            run.state.collection(&list, &member(LIST, "add", OBJ_BOOL), &[text("а")]).unwrap();
            run.state.allocate(Object::Array(vec![Null; crate::runtime::MAX_VALUES - 2])).unwrap();
            run.fuel = 1;
            let it = cursor(run, &list, ARRAY_LIST).unwrap();
            assert_eq!(run.fuel, 0);
            assert!(next(run, &it).is_err());
            run.fuel = 3;
            assert!(cursor(run, &list, ARRAY_LIST).is_err());
            assert_eq!(has_next(run, &it), Ok(flag(true)));
            assert_eq!(next(run, &it), Ok(Some(text("а"))));
            assert_eq!(run.fuel, 0);
        });
    }

    #[test]
    fn read_only_results_are_initialized_lists_and_reject_all_writes() {
        assert!(Collection::new(ARRAY_LIST).unwrap().list().is_none());
        assert!(empty(ARRAY_LIST).list().unwrap().is_empty());
        assert!(empty(HASH_SET).list().is_none());
        assert!(empty(HASH_MAP).list().is_none());
        with_run(|run| {
            let single = member(COLLECTIONS, "singletonList", "(Ljava/lang/Object;)Ljava/util/List;");
            let list = factory(run, &single, &[Null]).unwrap();
            let contains = member(COLLECTION, "contains", OBJ_BOOL);
            assert_eq!(run.state.collection(&list, &contains, &[Null]), Ok(Some(Int(1))));
            for (method, desc, args) in [
                ("add", OBJ_BOOL, vec![text("а")]),
                ("addFirst", "(Ljava/lang/Object;)V", vec![text("б")]),
                ("set", "(ILjava/lang/Object;)Ljava/lang/Object;", vec![Int(0), text("в")]),
                ("remove", AT_INDEX, vec![Int(0)]),
                ("remove", OBJ_BOOL, vec![Null]),
                ("removeLast", "()Ljava/lang/Object;", vec![]),
                ("clear", "()V", vec![]),
            ] {
                assert!(run.state.collection(&list, &member(LIST, method, desc), &args).is_err());
            }
            assert!(run.state.collection(&list, &member(COLLECTION, "clear", "()V"), &[]).is_err());
            assert_eq!(elements(run.state, &list), &[Null]);
            let one = member(LIST, "of", "(Ljava/lang/Object;)Ljava/util/List;");
            let strict = factory(run, &one, &[text("первый")]).unwrap();
            let get = member(LIST, "get", AT_INDEX);
            assert_eq!(run.state.collection(&strict, &get, &[Int(0)]), Ok(Some(text("первый"))));
            assert!(run.state.collection(&strict, &contains, &[Null]).is_err());
            assert!(run.state.collection(&strict, &member(LIST, "add", OBJ_BOOL), &[text("ещё")]).is_err());
            for invalid in [Null, Int(1), Host(Handle::Event(1))] {
                assert!(factory(run, &one, &[invalid]).is_err());
            }
        });
    }

    #[test]
    fn list_of_array_copies_elements_but_object_overload_keeps_the_array() {
        with_run(|run| {
            let many = member(LIST, "of", OF_ARRAY);
            let one = member(LIST, "of", "(Ljava/lang/Object;)Ljava/util/List;");
            let expected = vec![text("один"), text("два"), text("один")];
            for source in [Object::Array(expected.clone()), Object::StringArray(expected.clone())] {
                let array = run.state.allocate(source).unwrap();
                let args = std::slice::from_ref(&array);
                let items = factory(run, &many, args).unwrap();
                let nested = factory(run, &one, args).unwrap();
                let (Object::Array(data) | Object::StringArray(data)) = run.state.get_mut(&array).unwrap()
                    else { panic!("ожидается массив") };
                data[1] = Null;
                assert_eq!(elements(run.state, &items), expected);
                assert_eq!(elements(run.state, &nested), args);
                assert!(factory(run, &many, args).is_err());
            }
            assert!(factory(run, &many, &[Null]).is_err());
            assert!(factory(run, &many, &[text("строка")]).is_err());
            assert!(!resolve(&member("java/util/Arrays", "asList", OF_ARRAY), Mode::Static));
            let too_many = format!("({})Ljava/util/List;", "Ljava/lang/Object;".repeat(11));
            assert!(!resolve(&member(LIST, "of", &too_many), Mode::Static));
        });
    }

    #[test]
    fn factory_checks_fuel_size_and_shared_slots_before_publication() {
        use crate::runtime::MAX_VALUES;
        with_run(|run| {
            let many = member(LIST, "of", OF_ARRAY);
            let big = run.state.allocate(Object::Array(vec![text("а"); LIMIT + 1])).unwrap();
            assert!(factory(run, &many, &[big]).is_err());
            let full = run.state.allocate(Object::StringArray(vec![text("б"); LIMIT])).unwrap();
            run.fuel = LIMIT - 1;
            assert!(factory(run, &many, std::slice::from_ref(&full)).is_err());
            run.fuel = LIMIT;
            let list = factory(run, &many, &[full]).unwrap();
            assert_eq!(run.fuel, 0);
            assert_eq!(elements(run.state, &list).len(), LIMIT);
        });
        with_run(|run| {
            run.state.allocate(Object::Array(vec![Null; MAX_VALUES - 1])).unwrap();
            let two = member(LIST, "of", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/util/List;");
            assert!(factory(run, &two, &[text("а"), text("б")]).is_err());
            let one = member(COLLECTIONS, "singletonList", "(Ljava/lang/Object;)Ljava/util/List;");
            assert!(factory(run, &one, &[Null]).is_ok());
            assert!(factory(run, &one, &[Null]).is_err());
        });
    }

    #[test]
    fn list_index_and_object_removal_have_different_results() {
        let mut list = empty(ARRAY_LIST);
        let add = member(LIST, "add", OBJ_BOOL);
        let remove_value = member(LIST, "remove", OBJ_BOOL);
        let remove_index = member(LIST, "remove", AT_INDEX);
        let zero = Host(Handle::BoxedInt(0));
        for v in [text("Аня"), zero.clone(), text("Аня"), Null] {
            assert_eq!(list.apply(&add, &[v], 1), Ok(Some(Int(1))));
        }
        let last = member(LIST, "lastIndexOf", "(Ljava/lang/Object;)I");
        assert_eq!(list.apply(&last, &[text("Аня")], 0), Ok(Some(Int(2))));
        assert_eq!(list.apply(&remove_value, &[zero], 0), Ok(Some(Int(1))));
        assert_eq!(list.apply(&remove_index, &[Int(0)], 0), Ok(Some(text("Аня"))));
        let set = member(LIST, "set", "(ILjava/lang/Object;)Ljava/lang/Object;");
        assert_eq!(list.apply(&set, &[Int(1), Ref(7)], 0), Ok(Some(Null)));
        for i in [i32::MIN, -1, 2, i32::MAX] {
            assert!(list.apply(&remove_index, &[Int(i)], 0).is_err());
        }
        assert!(list.apply(&remove_value, &[Int(0)], 0).is_err());
        assert!(list.apply(&remove_index, &[Null], 0).is_err());
        assert!(list.apply(&remove_value, &[Ref(7)], 0).is_err());
        assert_eq!(list.values(), &[text("Аня"), Ref(7)]);
        assert_eq!(list.apply(&member(LIST, "clear", "()V"), &[], 0), Ok(None));
        assert_eq!(list.slots(), 0);
        assert!(list.apply(&member(LIST, "getLast", "()Ljava/lang/Object;"), &[], 0).is_err());
    }

    #[test]
    fn map_distinguishes_null_from_absence_and_checks_conditions() {
        let mut map = empty(HASH_MAP);
        let fallback = member(MAP, "getOrDefault", TWO_OBJ);
        let put = member(MAP, "put", TWO_OBJ);
        let absent = member(MAP, "putIfAbsent", TWO_OBJ);
        let remove = member(HASH_MAP, "remove", TWO_BOOL);
        let replace = member(MAP, "replace", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z");
        assert_eq!(map.apply(&fallback, &[Null, text("нет")], 0), Ok(Some(text("нет"))));
        assert_eq!(map.apply(&remove, &[Null, Null], 0), Ok(Some(Int(0))));
        assert_eq!(map.apply(&put, &[Null, Null], 2), Ok(Some(Null)));
        assert_eq!(map.apply(&fallback, &[Null, text("нет")], 0), Ok(Some(Null)));
        assert_eq!(map.apply(&absent, &[Null, text("А")], 0), Ok(Some(Null)));
        assert_eq!(map.apply(&absent, &[Null, text("Б")], 0), Ok(Some(text("А"))));
        assert_eq!(map.apply(&replace, &[Null, text("Б"), Null], 0), Ok(Some(Int(0))));
        assert_eq!(map.apply(&replace, &[Null, text("А"), Null], 0), Ok(Some(Int(1))));
        assert_eq!(map.apply(&remove, &[Null, Null], 0), Ok(Some(Int(1))));
        assert_eq!(map.slots(), 0);
    }

    #[test]
    fn set_keys_distinguish_boxed_types_uuid_string_and_null() {
        let mut set = empty(HASH_SET);
        let add = member(SET, "add", OBJ_BOOL);
        let uuid = "00000000-0000-0000-0000-000000000001";
        let entries = [Null, Host(Handle::BoxedBool(true)), Host(Handle::BoxedInt(1)),
            Host(Handle::BoxedLong(1)), Host(Handle::Uuid(uuid.into())), text(uuid)];
        for v in &entries {
            assert_eq!(set.apply(&add, std::slice::from_ref(v), 1), Ok(Some(Int(1))));
            assert_eq!(set.apply(&add, std::slice::from_ref(v), 0), Ok(Some(Int(0))));
        }
        for bad in [Ref(0), Host(Handle::Actor(1)), Host(Handle::Logger), Int(1)] {
            assert!(set.apply(&add, &[bad], 1).is_err());
        }
        assert_eq!(set.slots(), entries.len());
    }

    #[test]
    fn rejected_writes_preserve_references_and_slot_accounting() {
        let mut map = empty(HASH_MAP);
        let put = member(MAP, "put", TWO_OBJ);
        assert!(map.apply(&put, &[Null, Ref(0)], 1).is_err());
        assert_eq!(map.slots(), 0);
        for i in 0..LIMIT {
            map.apply(&put, &[Host(Handle::BoxedInt(i as i32)), Ref(i)], 2).unwrap();
        }
        let before = map.values().to_vec();
        assert!(map.apply(&put, &[Null, Null], 2).is_err());
        assert!(map.apply(&put, &[Ref(0), Null], 2).is_err());
        assert!(map.apply(&put, &[Host(Handle::BoxedInt(0)), Host(Handle::Event(0))], 2).is_err());
        assert_eq!(map.values(), before);
        assert_eq!(map.apply(&put, &[Host(Handle::BoxedInt(0)), Ref(42)], 0), Ok(Some(Ref(0))));
        assert_eq!(map.slots(), LIMIT * 2);
        assert_eq!(map.values()[1], Ref(42));
        let get = member(MAP, "get", OBJ_OBJ);
        assert!(map.cost(&get, &[text(&"x".repeat(4096))]) > map.cost(&get, &[text("x")]));
    }

    #[test]
    fn shared_limit_counts_pairs_and_releases_slots_after_remove_and_clear() {
        use crate::runtime::MAX_VALUES;
        let mut state = State::default();
        let list = state.allocate(Object::Collection(empty(ARRAY_LIST))).unwrap();
        let map = state.allocate(Object::Collection(empty(HASH_MAP))).unwrap();
        state.allocate(Object::Array(vec![Null; MAX_VALUES - 2])).unwrap();
        let add = member(LIST, "add", OBJ_BOOL);
        let put = member(MAP, "put", TWO_OBJ);
        let size = member(MAP, "size", "()I");
        let remove = member(MAP, "remove", OBJ_OBJ);
        let clear = member(LIST, "clear", "()V");

        assert_eq!(state.collection(&list, &add, &[Null]), Ok(Some(Int(1))));
        assert!(state.collection(&map, &put, &[Null, Null]).is_err());
        assert_eq!(state.collection(&map, &size, &[]), Ok(Some(Int(0))));
        assert_eq!(state.collection(&list, &clear, &[]), Ok(None));
        assert_eq!(state.collection(&map, &put, &[Null, Null]), Ok(Some(Null)));
        assert_eq!(state.collection(&map, &put, &[Null, text("Аня")]), Ok(Some(Null)));
        assert!(state.collection(&list, &add, &[Null]).is_err());
        assert!(state.allocate(Object::Array(vec![Null])).is_err());
        assert_eq!(state.collection(&map, &remove, &[Null]), Ok(Some(text("Аня"))));
        state.allocate(Object::Array(vec![Null; 2])).unwrap();
        assert!(state.collection(&list, &add, &[Null]).is_err());
    }

    #[test]
    fn constructor_is_bounded_and_receiver_specific() {
        let mut list = Collection::new(ARRAY_LIST).unwrap();
        let ctor = member(ARRAY_LIST, "<init>", "(I)V");
        let add = member(ARRAY_LIST, "add", OBJ_BOOL);
        assert!(list.apply(&add, &[Null], 1).is_err());
        for n in [-1, LIMIT as i32 + 1, i32::MAX] {
            assert!(list.apply(&ctor, &[Int(n)], 0).is_err());
        }
        assert!(list.apply(&member(HASH_SET, "<init>", "()V"), &[], 0).is_err());
        assert_eq!(list.apply(&ctor, &[Int(LIMIT as i32)], 0), Ok(None));
        assert!(list.apply(&ctor, &[Int(0)], 0).is_err());
        assert!(list.apply(&member(SET, "add", OBJ_BOOL), &[Null], 1).is_err());
        assert!(list.apply(&add, &[Null], 0).is_err());
        assert_eq!(list.slots(), 0);
        assert_eq!(list.data.capacity(), 0);
    }
}
