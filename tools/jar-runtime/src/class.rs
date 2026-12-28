//! Чтение class-файла по JVM Specification, глава 4. Ссылки на таблицу
//! констант нужны только переводчику. Исполнитель индексов из JAR не видит.
use std::collections::{BTreeMap, BTreeSet};

use crate::{Result, Text};
use crate::translate::{self, Op};

pub(crate) mod record;
mod injection;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Member {
    pub owner: Text,
    pub name: Text,
    pub desc: Text,
}

impl std::fmt::Display for Member {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}{}", self.owner, self.name, self.desc)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Literal { Integer(i32), Long(i64), Float(u32), Double(u64), String(Text), Class(Text) }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Type { Int, Long, Float, Double, Ref, Void }

impl Type {
    pub fn width(self) -> usize {
        match self { Type::Void => 0, Type::Long | Type::Double => 2, _ => 1 }
    }
}

// JVMS §4.2 и §4.3. Проверка структуры видит и те типы, которые
// исполнитель не поддерживает. При переводе действуют ограничения next_type.
fn unqualified(name: &str) -> bool {
    !name.is_empty() && !name.contains(['.', ';', '[', '/']) && !name.chars().any(char::is_control)
}

fn class_name(name: &str) -> Result<()> {
    if name.split('/').all(unqualified) { Ok(()) } else { Err("неверное имя класса".into()) }
}

fn member_name(name: &str, method: bool) -> Result<()> {
    if !unqualified(name)
        || (method && name.contains(['<','>']) && !matches!(name, "<init>" | "<clinit>")) {
        return Err("неверное имя члена класса".into());
    }
    Ok(())
}

fn descriptor_type(bytes: &mut &[u8]) -> Result<(u8, usize)> {
    let dimensions = bytes.iter().take_while(|&&c| c == b'[').count();
    if dimensions > 255 { return Err("слишком много измерений массива".into()); }
    let (&tag, tail) = bytes[dimensions..].split_first().ok_or("оборван тип")?;
    *bytes = tail;
    match tag {
        b'B' | b'C' | b'I' | b'S' | b'Z' | b'J' | b'F' | b'D' => (),
        b'V' if dimensions == 0 => (),
        b'L' => {
            let end = tail.iter().position(|c| *c == b';').ok_or("неверный тип ссылки")?;
            class_name(std::str::from_utf8(&tail[..end]).map_err(|_| "неверное имя типа")?)?;
            *bytes = &tail[end + 1..];
        }
        _ => return Err(format!("неверный тип 0x{tag:02x}")),
    }
    Ok((tag, dimensions))
}

fn field_descriptor(desc: &str) -> Result<()> {
    let mut bytes = desc.as_bytes();
    if descriptor_type(&mut bytes)?.0 == b'V' || !bytes.is_empty() {
        return Err("неверный тип поля".into());
    }
    Ok(())
}

fn argument_slots(desc: &str) -> Result<usize> {
    let mut bytes = desc.as_bytes().strip_prefix(b"(").ok_or("ожидается сигнатура метода")?;
    let mut slots = 0;
    while bytes.first() != Some(&b')') {
        let (tag, dimensions) = descriptor_type(&mut bytes)?;
        if tag == b'V' { return Err("void среди параметров метода".into()); }
        slots += if dimensions == 0 && matches!(tag, b'J' | b'D') { 2 } else { 1 };
        if slots > 255 { return Err("слишком много параметров метода".into()); }
    }
    bytes = &bytes[1..];
    descriptor_type(&mut bytes)?;
    if !bytes.is_empty() { return Err("лишние данные в сигнатуре метода".into()); }
    Ok(slots)
}

fn next_type(bytes: &mut &[u8]) -> Result<Type> {
    let (tag, dimensions) = descriptor_type(bytes)?;
    if dimensions > 1 { return Err("многомерные массивы не поддерживаются".into()); }
    if dimensions != 0 && matches!(tag, b'F' | b'D') {
        return Err("массивы float и double не поддерживаются".into());
    }
    Ok(match (tag, dimensions) {
        (b'L', _) | (_, 1) => Type::Ref,
        (b'V', _) => Type::Void,
        (b'J', _) => Type::Long,
        (b'F', _) => Type::Float,
        (b'D', _) => Type::Double,
        _ => Type::Int,
    })
}

pub(crate) fn field_type(desc: &str) -> Result<Type> {
    let mut bytes = desc.as_bytes();
    let t = next_type(&mut bytes)?;
    if t == Type::Void || !bytes.is_empty() { return Err("неверный тип поля".into()); }
    Ok(t)
}

#[derive(Debug, Clone)]
pub(crate) struct Signature {
    pub args: std::sync::Arc<[Type]>,
    pub result: Type,
}

impl Signature {
    pub fn parse(desc: &str) -> Result<Self> {
        Self::with_tags(desc, |_| ())
    }

    pub fn with_tags(desc: &str, mut tag: impl FnMut(u8)) -> Result<Self> {
        let mut bytes = desc.as_bytes().strip_prefix(b"(").ok_or("ожидается сигнатура метода")?;
        let mut args = Vec::new();
        while bytes.first() != Some(&b')') {
            tag(*bytes.first().ok_or("оборвана сигнатура")?);
            let t = next_type(&mut bytes)?;
            if args.len() >= 32 || t == Type::Void { return Err("неверные параметры метода".into()); }
            args.push(t);
        }
        bytes = &bytes[1..];
        let result = next_type(&mut bytes)?;
        if !bytes.is_empty() { return Err("лишние символы в сигнатуре".into()); }
        Ok(Self { args: args.into(), result })
    }
}

pub(crate) struct Field {
    pub key: Member,
    pub static_: bool,
    pub ty: Type,
    pub initial: Option<Literal>,
}

/// Порядок вызова и значения по умолчанию заданы в Bukkit API 1.21.11.
/// https://jd.papermc.io/paper/1.21.11/org/bukkit/event/EventHandler.html
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Priority {
    Lowest,
    Low,
    #[default]
    Normal,
    High,
    Highest,
    Monitor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct EventHandler {
    pub priority: Priority,
    pub ignore_cancelled: bool,
}

pub(crate) struct Method {
    pub key: Member,
    pub signature: Signature,
    pub public: bool,
    pub static_: bool,
    pub event: Option<EventHandler>,
    pub locals: usize,
    pub stack: usize,
    pub ops: Vec<Op>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Concrete,
    Abstract,
    Interface { has_default: bool },
}

pub(crate) struct Class {
    pub name: Text,
    pub form: Form,
    // Объявленный метод → действительный класс получателя → тело.
    pub dispatch: BTreeMap<Member,BTreeMap<Text,Member>>,
    pub public: bool,
    pub parent: Text,
    pub interfaces: Vec<Text>,
    // Интерфейсы с предками в порядке инициализации, без повторов.
    pub ancestors: Vec<Text>,
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    pub at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self { Self { bytes, at: 0 } }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).ok_or("переполнение смещения")?;
        let span = self.bytes.get(self.at..end).ok_or("оборван class-файл")?;
        self.at = end;
        Ok(span)
    }
    pub fn u8(&mut self) -> Result<u8> { Ok(self.take(1)?[0]) }
    pub fn u16(&mut self) -> Result<u16> { Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap())) }
    pub fn u32(&mut self) -> Result<u32> { Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap())) }
    pub fn done(&self) -> Result<()> {
        if self.at == self.bytes.len() { Ok(()) } else { Err("лишние байты в структуре class-файла".into()) }
    }
}

// JVMS §4.4.7. В Modified UTF-8 нуль кодируется двумя байтами, а например
// эмодзи состоят из двух суррогатных парных кодов по три байта.
fn utf(bytes: &[u8]) -> Result<Text> {
    let mut units = Vec::with_capacity(bytes.len());
    let mut r = Reader::new(bytes);
    while r.at < bytes.len() {
        let first = r.u8()?;
        let mut extra = || -> Result<u16> {
            let b = r.u8()?;
            if b >> 6 != 2 { return Err("неверное продолжение Modified UTF-8".into()); }
            Ok(u16::from(b & 63))
        };
        let unit = match first {
            1..=127 => u16::from(first),
            0xc0..=0xdf => {
                let v = (u16::from(first & 31) << 6) | extra()?;
                if (1..128).contains(&v) { return Err("избыточная пара UTF-8".into()); }
                v
            }
            0xe0..=0xef => {
                let v = (u16::from(first & 15) << 12) | (extra()? << 6) | extra()?;
                if v < 2048 { return Err("избыточная тройка UTF-8".into()); }
                v
            }
            _ => return Err("неверный Modified UTF-8".into()),
        };
        units.push(unit);
    }
    String::from_utf16(&units).map(Text::from).map_err(|_| "оборванная суррогатная пара".to_string())
}

#[derive(Debug)]
enum Constant {
    Empty, Utf(Text), Integer(i32), Long(i64), Float(u32), Double(u64), Class(u16), String(u16),
    Ref(u8,u16,u16), Pair(u16,u16), Handle(u8,u16), MethodType(u16), Dynamic(u16,u16),
}

#[derive(Debug)]
struct Bootstrap { handle: u16, arguments: Vec<u16> }

pub(crate) struct Pool {
    table: Vec<Constant>,
    boot: Vec<Bootstrap>,
}

pub(crate) struct Dynamic<'a> {
    pub bootstrap: Member,
    pub args: &'a [u16],
    pub name: Text,
    pub desc: Text,
}

impl Pool {
    fn parse(r: &mut Reader<'_>) -> Result<Self> {
        let count = usize::from(r.u16()?);
        if !(1..=8192).contains(&count) { return Err("превышен размер таблицы констант".into()); }
        let mut table = vec![Constant::Empty];
        while table.len() < count {
            let tag = r.u8()?;
            let c = match tag {
                1 => { let n = usize::from(r.u16()?); Constant::Utf(utf(r.take(n)?)?) }
                3 => Constant::Integer(r.u32()? as i32),
                4 => Constant::Float(r.u32()?),
                5 => Constant::Long(i64::from_be_bytes(r.take(8)?.try_into().unwrap())),
                6 => Constant::Double(u64::from_be_bytes(r.take(8)?.try_into().unwrap())),
                7 => Constant::Class(r.u16()?),
                8 => Constant::String(r.u16()?),
                9..=11 => Constant::Ref(tag, r.u16()?, r.u16()?),
                12 => Constant::Pair(r.u16()?,r.u16()?),
                15 => Constant::Handle(r.u8()?,r.u16()?),
                16 => Constant::MethodType(r.u16()?),
                18 => Constant::Dynamic(r.u16()?,r.u16()?),
                _ => return Err(format!("неподдерживаемый вид константы {tag}")),
            };
            table.push(c);
            if matches!(tag, 5 | 6) { table.push(Constant::Empty); }
        }
        if table.len() != count { return Err("оборванная двухместная константа".into()); }
        Ok(Self { table, boot: Vec::new() })
    }

    // JVMS §4.4 и §4.7.23. Даже у отложенного метода индекс в пуле
    // должен ссылаться на запись правильного вида. Здесь нет поиска API.
    fn validate(&self) -> Result<()> {
        for entry in &self.table {
            match entry {
                Constant::Class(i) => {
                    let name = self.symbol(*i)?;
                    if name.starts_with('[') { field_descriptor(&name)?; } else { class_name(&name)?; }
                }
                Constant::String(i) => { self.text(*i)?; }
                Constant::Pair(n, d) => {
                    let (name, desc) = (self.symbol(*n)?, self.symbol(*d)?);
                    let method = desc.starts_with('(');
                    member_name(&name, method)?;
                    if method {
                        argument_slots(&desc)?;
                        if name.as_ref() == "<clinit>" || (name.as_ref() == "<init>" && !desc.ends_with(")V")) {
                            return Err("неверная ссылка на инициализатор".into());
                        }
                    } else { field_descriptor(&desc)?; }
                }
                Constant::Ref(tag, owner, pair) => {
                    self.class(*owner)?;
                    let (name, desc) = self.pair(*pair)?;
                    if (*tag == 9) == desc.starts_with('(') || (*tag == 11 && name.as_ref() == "<init>") {
                        return Err("сигнатура не соответствует виду ссылки".into());
                    }
                }
                Constant::Handle(kind, index) => {
                    let Constant::Ref(tag, _, pair) = self.get(*index)? else {
                        return Err("ожидается ссылка для MethodHandle".into());
                    };
                    if !matches!((*kind, *tag), (1..=4, 9) | (5 | 8, 10) | (6 | 7, 10 | 11) | (9, 11))
                        || (*kind >= 5 && (*kind == 8) != (self.pair(*pair)?.0.as_ref() == "<init>")) {
                        return Err("неверный вид MethodHandle".into());
                    }
                }
                Constant::MethodType(i) => { argument_slots(&self.symbol(*i)?)?; }
                Constant::Dynamic(index, pair) => {
                    let (name, desc) = self.pair(*pair)?;
                    if usize::from(*index) >= self.boot.len() || !desc.starts_with('(') || name.starts_with('<') {
                        return Err("неверная ссылка InvokeDynamic".into());
                    }
                }
                Constant::Empty | Constant::Utf(_) | Constant::Integer(_) | Constant::Long(_) | Constant::Float(_) | Constant::Double(_) => (),
            }
        }
        for item in &self.boot {
            if !matches!(self.get(item.handle)?, Constant::Handle(6 | 8, _)) {
                return Err("неверная ссылка на bootstrap-метод".into());
            }
            for &arg in &item.arguments {
                if !matches!(self.get(arg)?, Constant::Class(_) | Constant::String(_) | Constant::Integer(_)
                    | Constant::Long(_) | Constant::Float(_) | Constant::Double(_) | Constant::Handle(..) | Constant::MethodType(_)) {
                    return Err("неверный аргумент bootstrap-метода".into());
                }
            }
        }
        Ok(())
    }

    fn get(&self, i: u16) -> Result<&Constant> {
        self.table.get(usize::from(i)).ok_or_else(|| format!("нет константы {i}"))
    }

    fn text(&self, i: u16) -> Result<Text> {
        let Constant::Utf(v) = self.get(i)? else { return Err("ожидается UTF-8".into()) };
        Ok(v.clone())
    }

    fn symbol(&self, i: u16) -> Result<Text> {
        let s = self.text(i)?;
        if s.is_empty() || s.len() > 512 || s.chars().any(char::is_control) { return Err("недопустимое имя в классе".into()); }
        Ok(s)
    }

    pub fn class(&self, i: u16) -> Result<Text> {
        let Constant::Class(name) = self.get(i)? else { return Err("ожидается имя класса".into()) };
        self.symbol(*name)
    }

    fn interfaces(&self, r: &mut Reader<'_>) -> Result<Vec<Text>> {
        // Проверка instanceof просматривает этот список при каждом вызове.
        let count = usize::from(r.u16()?);
        if count > 128 { return Err("слишком много интерфейсов класса".into()); }
        let mut names = Vec::with_capacity(count);
        let mut seen = BTreeSet::new();
        for _ in 0..count {
            let name = self.class(r.u16()?)?;
            class_name(&name)?;
            if !seen.insert(name.clone()) { return Err("повтор интерфейса класса".into()); }
            names.push(name);
        }
        Ok(names)
    }

    fn pair(&self, i: u16) -> Result<(Text,Text)> {
        let Constant::Pair(n,d) = self.get(i)? else { return Err("ожидается сигнатура".into()) };
        Ok((self.symbol(*n)?, self.symbol(*d)?))
    }

    pub fn member(&self, i: u16, field: bool) -> Result<Member> {
        let Constant::Ref(tag, class, key) = self.get(i)? else { return Err("нет ссылки на член класса".into()) };
        if (*tag == 9) != field { return Err("несовместимая ссылка на член класса".into()); }
        let (name, desc) = self.pair(*key)?;
        Ok(Member { owner: self.class(*class)?, name, desc })
    }

    pub fn literal(&self, i: u16) -> Result<Literal> {
        match self.get(i)? {
            Constant::Integer(v) => Ok(Literal::Integer(*v)),
            Constant::Long(v) => Ok(Literal::Long(*v)),
            Constant::String(key) => Ok(Literal::String(self.text(*key)?)),
            Constant::Class(_) => {
                let name = self.class(i)?;
                if name.starts_with('[') { field_type(&name)?; } else { class_name(&name)?; }
                Ok(Literal::Class(name))
            }
            Constant::Float(v) => Ok(Literal::Float(*v)),
            Constant::Double(v) => Ok(Literal::Double(*v)),
            _ => Err("ожидается строка или целое число".into()),
        }
    }

    pub fn handle(&self, i: u16) -> Result<(u8,Member)> {
        let Constant::Handle(tag,key) = self.get(i)? else { return Err("неверный MethodHandle".into()) };
        Ok((*tag,self.member(*key,false)?))
    }

    pub fn method_descriptor(&self, i: u16) -> Result<Text> {
        let Constant::MethodType(key) = self.get(i)? else { return Err("неверный MethodType".into()) };
        self.symbol(*key)
    }

    pub fn dynamic(&self, i: u16) -> Result<Dynamic<'_>> {
        let Constant::Dynamic(index,key) = self.get(i)? else { return Err("ожидается InvokeDynamic".into()) };
        let b = self.boot.get(usize::from(*index)).ok_or("не найден bootstrap-метод")?;
        let (tag, bootstrap) = self.handle(b.handle)?;
        if tag != 6 { return Err("неподдерживаемый вызов bootstrap".into()); }
        let (name,desc) = self.pair(*key)?;
        Ok(Dynamic { bootstrap, args: &b.arguments, name, desc })
    }

    fn attributes<'a>(&self, r: &mut Reader<'a>) -> Result<Vec<(Text, &'a [u8])>> {
        let n = r.u16()?;
        if n > 128 { return Err("слишком много атрибутов".into()); }
        (0..n).map(|_| {
            let name = self.symbol(r.u16()?)?;
            let len = r.u32()? as usize;
            Ok((name, r.take(len)?))
        }).collect()
    }

    fn event_handler(&self, r: &mut Reader<'_>) -> Result<EventHandler> {
        let mut priority = None;
        let mut ignore_cancelled = None;
        for _ in 0..r.u16()? {
            let key = self.symbol(r.u16()?)?;
            match (key.as_ref(), r.u8()?) {
                ("priority", b'e') if priority.is_none() => {
                    if self.symbol(r.u16()?)?.as_ref() != "Lorg/bukkit/event/EventPriority;" {
                        return Err("неверный тип EventHandler.priority".into());
                    }
                    priority = Some(match self.symbol(r.u16()?)?.as_ref() {
                        "LOWEST" => Priority::Lowest,
                        "LOW" => Priority::Low,
                        "NORMAL" => Priority::Normal,
                        "HIGH" => Priority::High,
                        "HIGHEST" => Priority::Highest,
                        "MONITOR" => Priority::Monitor,
                        _ => return Err("неизвестный EventPriority".into()),
                    });
                }
                ("ignoreCancelled", b'Z') if ignore_cancelled.is_none() => {
                    ignore_cancelled = Some(match self.get(r.u16()?)? {
                        Constant::Integer(0) => false,
                        Constant::Integer(1) => true,
                        _ => return Err("неверное значение EventHandler.ignoreCancelled".into()),
                    });
                }
                _ => return Err(format!("неверное или повторное поле EventHandler.{key}")),
            }
        }
        Ok(EventHandler { priority: priority.unwrap_or_default(), ignore_cancelled: ignore_cancelled.unwrap_or_default() })
    }

    fn annotations(&self, bytes: &[u8]) -> Result<Option<EventHandler>> {
        let mut r = Reader::new(bytes);
        let mut event = None;
        for _ in 0..r.u16()? {
            if self.symbol(r.u16()?)?.as_ref() == "Lorg/bukkit/event/EventHandler;" {
                if event.is_some() { return Err("повтор аннотации EventHandler".into()); }
                event = Some(self.event_handler(&mut r)?);
                continue;
            }
            // Посторонние аннотации не влияют на порядок и отмену событий.
            for _ in 0..r.u16()? {
                self.symbol(r.u16()?)?;
                match r.u8()? {
                    b'e' => { self.symbol(r.u16()?)?; self.symbol(r.u16()?)?; }
                    b'Z' => { self.literal(r.u16()?)?; }
                    b's'|b'c'|b'I'|b'B'|b'C'|b'J'|b'S' => { r.u16()?; }
                    _ => return Err("неподдерживаемый формат аннотации метода".into()),
                }
            }
        }
        r.done()?;
        Ok(event)
    }
}

const PUBLIC: u16 = 0x0001;
const PRIVATE: u16 = 0x0002;
const STATIC: u16 = 0x0008;
const FINAL: u16 = 0x0010;
const SYNCHRONIZED: u16 = 0x0020;

struct MethodInfo {
    flags: u16,
    event: Option<EventHandler>,
    locals: usize,
    stack: usize,
    handlers: bool,
    observer_frames: Option<Vec<usize>>,
}

impl MethodInfo {
    // Здесь проверяем границы Code и таблицы исключений, не читая инструкции.
    fn read<'a>(key: &Member, flags: u16, event: Option<EventHandler>, pool: &Pool,
                bytes: &'a [u8], observer: bool) -> Result<(Self, &'a [u8])> {
        let static_ = flags & STATIC != 0;
        let needed = argument_slots(&key.desc)? + usize::from(!static_);
        if (key.name.as_ref() == "<clinit>" && (!static_ || key.desc.as_ref() != "()V"))
            || (key.name.as_ref() == "<init>" && (!key.desc.ends_with(")V")
                || flags & (STATIC | FINAL | SYNCHRONIZED | 0x0040) != 0)) {
            return Err(format!("неверная сигнатура инициализатора {key}"));
        }
        let mut r = Reader::new(bytes);
        let stack = usize::from(r.u16()?);
        let locals = usize::from(r.u16()?);
        let len = r.u32()? as usize;
        if needed > 255 || locals < needed || locals > 256 || stack > 256 || !(1..=65535).contains(&len) {
            return Err(format!("неверные размеры кадра {key}"));
        }
        let code = r.take(len)?;
        let handlers = r.u16()?;
        for _ in 0..handlers {
            let from = usize::from(r.u16()?);
            let end = usize::from(r.u16()?);
            let target = usize::from(r.u16()?);
            let catch = r.u16()?;
            if from >= end || end > len || target >= len {
                return Err(format!("неверная таблица исключений {key}"));
            }
            if catch != 0 { class_name(&pool.class(catch)?)?; }
        }
        let attrs = pool.attributes(&mut r)?;
        let observer_frames = if observer {
            let data = attrs.iter().find(|(name, _)| name.as_ref() == "StackMapTable");
            Some(match data {
                Some((_, bytes)) => injection::frames(bytes, len)?,
                None => vec![],
            })
        } else { None };
        r.done()?;
        Ok((Self { flags, event, locals, stack, handlers: handlers != 0, observer_frames }, code))
    }

    fn translate(&self, key: &Member, code: &[u8], pool: &Pool, budget: &mut usize) -> Result<Method> {
        if self.handlers { return Err(format!("{key} требует обработчиков исключений")); }
        if self.flags & SYNCHRONIZED != 0 { return Err(format!("синхронизированный метод {key}")); }
        let signature = Signature::parse(&key.desc).map_err(|e| format!("{key} ({e})"))?;
        let ops = translate::code(code, pool, self.locals, &signature, budget, self.observer_frames.as_deref()).map_err(|e| format!("{key} ({e})"))?;
        translate::flow(&ops, self.stack, self.observer_frames.is_some()).map_err(|e| format!("{key} ({e})"))?;
        Ok(Method { key: key.clone(), signature, public: self.flags & PUBLIC != 0,
            static_: self.flags & STATIC != 0, event: self.event, locals: self.locals, stack: self.stack, ops })
    }
}

struct Deferred {
    info: MethodInfo,
    code: Box<[u8]>,
}

/// Индекс одного класса библиотеки. Владеет пулом и телами методов до
/// завершения связывания. В Class попадают только переведённые методы.
pub(crate) struct LibraryClass {
    name: Text,
    public: bool,
    pool: Pool,
    fields: BTreeMap<Member, u16>,
    methods: BTreeMap<Member, Deferred>,
    abstract_methods: BTreeSet<Member>,
    canonical: Option<Text>,
    form: Form,
}

fn package(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(prefix, _)| prefix)
}

impl Class {
    pub(crate) fn check_class(&self, caller: &str) -> Result<()> {
        if !self.public && package(caller) != package(&self.name) {
            return Err(format!("класс {} недоступен из {caller}", self.name));
        }
        Ok(())
    }

    /// JVMS §5.3.5 и §5.4.4. Одного имени в implements недостаточно.
    pub(crate) fn check_interfaces(&self, classes: &BTreeMap<Text, Class>) -> Result<()> {
        for name in &self.interfaces {
            if crate::api::host_interface(name) { continue; }
            let class = classes.get(name)
                .ok_or_else(|| format!("нет интерфейса {name} для {}", self.name))?;
            if !matches!(class.form, Form::Interface { .. }) { return Err(format!("{name} не является интерфейсом")); }
            if !class.public && package(&self.name) != package(name) {
                return Err(format!("интерфейс {name} недоступен из {}", self.name));
            }
        }
        Ok(())
    }
}

impl LibraryClass {
    pub(crate) fn parse(bytes: &[u8]) -> Result<(Class, Self)> {
        read_class(bytes, None, false)
    }

    pub(crate) fn has_method(&self, key: &Member) -> bool {
        self.methods.contains_key(key)
    }

    pub(crate) fn abstract_method(&self, key: &Member) -> bool {
        self.abstract_methods.contains(key)
    }

    pub(crate) fn public_instance(&self, key: &Member) -> bool {
        self.methods.get(key).is_some_and(|m| m.info.flags & (PUBLIC | STATIC) == PUBLIC)
    }

    pub(crate) fn check_new(&self, caller: &str) -> Result<()> {
        self.check_class(caller)?;
        if self.form != Form::Concrete { return Err(format!("нельзя создать экземпляр интерфейса или абстрактного класса {}", self.name)); }
        Ok(())
    }

    pub(crate) fn check_class(&self, caller: &str) -> Result<()> {
        class_name(caller)?;
        if !self.public && package(caller) != package(&self.name) {
            return Err(format!("класс {} недоступен из {caller}", self.name));
        }
        Ok(())
    }

    /// JVMS §5.4.4. Без наследования между классами гостя protected
    /// доступен только в том же пакете. Доступ private ограничен самим
    /// классом, межклассовые обращения через NestHost не поддерживаются.
    pub(crate) fn check_access(&self, key: &Member, caller: &str, static_: bool) -> Result<()> {
        self.check_class(caller)?;
        if self.form == Form::Abstract && !static_ {
            return Err(format!("доступны только статические члены абстрактного класса ({key})"));
        }
        let flags = if let Some(method) = self.methods.get(key) {
            if key.name.as_ref() == "<clinit>" { return Err("прямой вызов инициализатора класса".into()); }
            method.info.flags
        } else {
            *self.fields.get(key).ok_or_else(|| format!("нет члена библиотеки {key}"))?
        };
        if (flags & STATIC != 0) != static_ { return Err(format!("неверный вид обращения к {key}")); }
        if flags & PUBLIC == 0 && caller != self.name.as_ref()
            && (flags & PRIVATE != 0 || package(caller) != package(&self.name)) {
            return Err(format!("{key} недоступен из {caller}"));
        }
        Ok(())
    }

    /// JVMS §6.5 putfield, putstatic. Запись final разрешена только
    /// в собственном конструкторе или статическом инициализаторе соответственно.
    pub(crate) fn check_field(&self, key: &Member, caller: &Member, static_: bool, write: bool) -> Result<()> {
        let flags = self.fields.get(key).ok_or_else(|| format!("нет поля библиотеки {key}"))?;
        self.check_access(key, &caller.owner, static_)?;
        if write && flags & FINAL != 0 {
            let initializer = if static_ { "<clinit>" } else { "<init>" };
            if caller.name.as_ref() != initializer || !self.has_method(caller) {
                return Err(format!("запись final вне инициализатора {key}"));
            }
        }
        Ok(())
    }

    /// Вызывающий проверяет доступ из каждого места вызова и переводит
    /// каждый ключ один раз. При активном использовании класса он также
    /// добавляет существующий <clinit>()V без прямого вызова из гостя.
    pub(crate) fn translate(&self, key: &Member, budget: &mut usize) -> Result<Method> {
        let method = self.methods.get(key).ok_or_else(|| format!("нет метода библиотеки {key}"))?;
        let mut body = method.info.translate(key, &method.code, &self.pool, budget)?;
        if key.name.as_ref() == "<init>" && let Some(signature) = &self.canonical {
            record::constructor(&mut body, signature)?;
        }
        Ok(body)
    }
}

/// Все методы основного мода проверяются сразу, в порядке объявления.
/// При этом тела читаются прямо из входного среза без копирования.
pub(crate) fn parse(bytes: &[u8], budget: &mut usize) -> Result<Class> {
    Ok(read_class(bytes, Some(budget), false)?.0)
}

pub(crate) fn parse_observer(bytes: &[u8], owner: &str, budget: &mut usize,
                             observers: &mut Vec<(Member, bool)>) -> Result<Class> {
    let hooks = injection::observers(bytes, owner)?;
    let class = read_class(bytes, Some(budget), true)?.0;
    // У наблюдателя нет своего состояния. Объект сервера и CallbackInfo
    // недоступны даже через копирование или перезапись локальных переменных.
    for (key, _) in &hooks {
        let method = class.methods.iter().find(|m| m.key == *key).ok_or("нет обработчика Mixin")?;
        if method.ops.iter().any(|op| matches!(op, Op::Load(0..=1, _) | Op::Store(0..=1, _) | Op::Increment(0..=1, _))) {
            return Err("Mixin: доступ к this и CallbackInfo пока не поддерживается".into());
        }
    }
    observers.extend(hooks);
    Ok(class)
}

fn read_class(bytes: &[u8], mut eager: Option<&mut usize>, observer: bool) -> Result<(Class, LibraryClass)> {
    if bytes.len() > crate::MAX_CLASS { return Err("слишком большой class-файл".into()); }
    let mut r = Reader::new(bytes);
    if r.u32()? != 0xcafebabe { return Err("нет заголовка class".into()); }
    let minor = r.u16()?;
    let major = r.u16()?;
    if minor != 0 || !(52..=69).contains(&major) {
        return Err(format!("версия class {major}.{minor} вне Java 8–25"));
    }
    let mut p = Pool::parse(&mut r)?;
    let access = r.u16()?;
    // JVMS §4.1. В основном моде разрешаем интерфейсы-маркеры.
    // В библиотеке статические члены переводятся по достижимости.
    const INTERFACE: u16 = 0x0200;
    const ABSTRACT: u16 = 0x0400;
    const SYNTHETIC: u16 = 0x1000;
    let interface = access & INTERFACE != 0;
    // У абстрактного класса библиотеки можно вызвать собственную статическую
    // функцию. Создание экземпляра и виртуальные вызовы по-прежнему запрещены.
    let abstract_class = !interface && eager.is_none() && access & ABSTRACT != 0;
    if interface {
        if access & ABSTRACT == 0 || access & !(PUBLIC | INTERFACE | ABSTRACT | SYNTHETIC) != 0 {
            return Err("неподдерживаемые флаги интерфейса".into());
        }
    } else if abstract_class {
        if access & !(PUBLIC | 0x0020 | ABSTRACT | SYNTHETIC) != 0 {
            return Err("недопустимые флаги абстрактного класса".into());
        }
    } else if !observer && access & (ABSTRACT | 0x8000) != 0 {
        return Err("ожидается конкретный класс".into());
    }
    let name = p.class(r.u16()?)?;
    let parent = p.class(r.u16()?)?;
    class_name(&name)?;
    class_name(&parent)?;
    if name == parent { return Err("класс не может быть собственным родителем".into()); }
    let interfaces = p.interfaces(&mut r)?;
    if abstract_class && parent.as_ref() != "java/lang/Object" {
        return Err(format!("неподдерживаемый родитель абстрактного класса {name}"));
    }
    if interface && (parent.as_ref() != "java/lang/Object" || (eager.is_some() && !interfaces.is_empty())) {
        return Err(format!("неподдерживаемое наследование интерфейса {name}"));
    }
    let mut fields = Vec::new();
    let mut field_flags = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let field_count = r.u16()?;
    if interface && eager.is_some() && field_count != 0 { return Err(format!("поля интерфейса {name} пока не поддерживаются")); }
    for _ in 0..field_count {
        let flags = r.u16()?;
        let key = Member { owner: name.clone(), name: p.symbol(r.u16()?)?, desc: p.symbol(r.u16()?)? };
        if interface && flags & !SYNTHETIC != (PUBLIC | STATIC | FINAL) {
            return Err(format!("недопустимые флаги поля интерфейса {key}"));
        }
        if fields.len() >= 128 || !seen.insert(key.clone()) { return Err("слишком много или повтор поля".into()); }
        member_name(&key.name, false)?;
        if (flags & 7).count_ones() > 1 || flags & (FINAL | 0x0040) == (FINAL | 0x0040) {
            return Err(format!("несовместимые флаги поля {key}"));
        }
        let ty = field_type(&key.desc)?;
        let mut initial = None;
        for (attr, v) in p.attributes(&mut r)? {
            if attr.as_ref() == "ConstantValue" {
                if initial.is_some() { return Err("повтор ConstantValue".into()); }
                let mut cv = Reader::new(v);
                let value = p.literal(cv.u16()?)?;
                cv.done()?;
                if !matches!((key.desc.as_ref(), &value),
                    ("B" | "C" | "I" | "S" | "Z", Literal::Integer(_)) |
                    ("F", Literal::Float(_)) | ("D", Literal::Double(_)) |
                    ("J", Literal::Long(_)) | ("Ljava/lang/String;", Literal::String(_))) {
                    return Err(format!("неверный тип ConstantValue для {key}"));
                }
                initial = Some(value);
            }
        }
        // JVMS §4.7.2. У полей экземпляра значение задаёт код конструктора.
        let static_ = flags & STATIC != 0;
        if !static_ { initial = None; }
        if eager.is_none() { field_flags.insert(key.clone(), flags); }
        fields.push(Field { key, static_, ty, initial });
    }
    let mut raw = Vec::new();
    let method_count = r.u16()?;
    if method_count > 256 { return Err("слишком много методов".into()); }
    let mut has_default = false;
    let mut abstract_methods = BTreeSet::new();
    if interface && eager.is_some() && method_count != 0 { return Err(format!("методы интерфейса {name} пока не поддерживаются")); }
    for _ in 0..method_count {
        let flags = r.u16()?;
        let key = Member { owner: name.clone(), name: p.symbol(r.u16()?)?, desc: p.symbol(r.u16()?)? };
        if !seen.insert(key.clone()) { return Err("повтор метода".into()); }
        member_name(&key.name, true)?;
        // JVMS §4.6. Не допускаем конструктор, protected, native,
        // final или synchronized. Для <clinit> действуют отдельные флаги.
        if interface && key.name.as_ref() != "<clinit>" {
            if key.name.as_ref() == "<init>" || flags & (PUBLIC | PRIVATE) == 0
                || flags & (FINAL | SYNCHRONIZED | 0x0004) != 0 {
                return Err(format!("недопустимый метод интерфейса {key}"));
            }
            has_default |= flags & (STATIC | ABSTRACT) == 0;
        }
        if flags & 0x0100 != 0 || (flags & 7).count_ones() > 1 {
            return Err(format!("недопустимый метод {key}"));
        }
        let mut code = None;
        let mut annotations = None;
        for (attr,v) in p.attributes(&mut r)? {
            match attr.as_ref() {
                "Code" if code.is_none() => code = Some(v),
                "Code" => return Err("два тела метода".into()),
                "RuntimeVisibleAnnotations" if annotations.is_none() => annotations = Some(v),
                "RuntimeVisibleAnnotations" => return Err("повтор RuntimeVisibleAnnotations".into()),
                _ => (),
            }
        }
        // У наблюдателя все аннотации уже разобраны в injection::observers.
        let event = if observer { None } else { annotations.map(|v| p.annotations(v)).transpose()?.flatten() };
        // JVMS §4.6. Абстрактное объявление не содержит Code. Не помещаем
        // его в таблицу доступных тел и не создаём вместо него заглушку.
        if flags & ABSTRACT != 0 {
            if (!abstract_class && !interface) || code.is_some() || key.name.starts_with('<') || argument_slots(&key.desc)? >= 255
                || flags & !(PUBLIC | 0x0004 | ABSTRACT | 0x0040 | 0x0080 | SYNTHETIC) != 0 {
                return Err(format!("недопустимый абстрактный метод {key}"));
            }
            abstract_methods.insert(key);
            continue;
        }
        raw.push((key, flags, event, code.ok_or("нет тела метода")?));
    }
    let mut components = None;
    let mut has_bootstrap = false;
    for (attr,bytes) in p.attributes(&mut r)? {
        if attr.as_ref() == "Record" {
            if components.replace(bytes).is_some() { return Err("повтор Record".into()); }
            continue;
        }
        if attr.as_ref() != "BootstrapMethods" { continue; }
        if has_bootstrap { return Err("повтор BootstrapMethods".into()); }
        has_bootstrap = true;
        let mut b = Reader::new(bytes);
        let count = b.u16()?;
        if count > 8192 { return Err("слишком много bootstrap-методов".into()); }
        for _ in 0..count {
            let handle = b.u16()?;
            let n = b.u16()?;
            if n > 64 { return Err("слишком много параметров bootstrap".into()); }
            let arguments = (0..n).map(|_| b.u16()).collect::<Result<Vec<_>>>()?;
            p.boot.push(Bootstrap { handle, arguments });
        }
        b.done()?;
    }
    r.done()?;
    p.validate()?;
    if components.is_some() != (parent.as_ref() == record::PARENT)
        || (components.is_some() && (major < 60 || access & FINAL == 0
            || access & !(PUBLIC | FINAL | 0x0020 | SYNTHETIC) != 0)) {
        return Err(format!("неверная форма Record {name}"));
    }
    if components.is_some() && eager.is_some() {
        return Err(format!("Record {name} поддерживается только во внешней библиотеке"));
    }
    let mut methods = Vec::new();
    let mut deferred = BTreeMap::new();
    for (key, flags, event, bytes) in raw {
        let (info, code) = MethodInfo::read(&key, flags, event, &p, bytes, observer)?;
        if let Some(budget) = eager.as_deref_mut() {
            methods.push(info.translate(&key, code, &p, budget)?);
        } else {
            deferred.insert(key, Deferred { info, code: code.into() });
        }
    }
    let public = access & PUBLIC != 0;
    let canonical = components.map(|data| record::validate(data, &p, &name, public, &field_flags, &deferred)).transpose()?;
    let form = if interface { Form::Interface { has_default } }
        else if abstract_class { Form::Abstract } else { Form::Concrete };
    let index = LibraryClass { name: name.clone(), public, pool: p, fields: field_flags, methods: deferred, abstract_methods, canonical, form };
    Ok((Class { name, form, public, parent, interfaces, fields, methods, ancestors: Vec::new(), dispatch: BTreeMap::new() }, index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str, desc: &str) -> Member {
        Member { owner: "probe/Library".into(), name: name.into(), desc: desc.into() }
    }

    // Собственный минимальный класс 52. Первые четыре метода постоянны,
    // пятый позволяет проверить отложенные ошибки без компилятора Java.
    fn library_bytes(public: bool, flags: u16, desc: &str, code: &[u8]) -> Vec<u8> {
        let mut out = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52, 0, 18];
        for symbol in ["probe/Library", "java/lang/Object", "Code", "()V", "<init>", "<clinit>",
                       "work", "secret", "extra", "I", "shared", "local", desc] {
            out.push(1);
            out.extend((symbol.len() as u16).to_be_bytes());
            out.extend_from_slice(symbol.as_bytes());
        }
        // 14 — класс, 15 — Object, 16–17 — ссылка на конструктор Object.
        out.extend([7,0,1, 7,0,2, 12,0,5,0,4, 10,0,15,0,16]);
        out.extend([0,32 + u8::from(public), 0,14, 0,15, 0,0, 0,2]);
        for (access, field) in [(PUBLIC | STATIC | FINAL, 11), (PRIVATE | FINAL, 12)] {
            out.extend(access.to_be_bytes());
            out.extend([0,field, 0,10, 0,0]);
        }
        out.extend([0,5]);
        for (access, name, signature, body) in [
            (PUBLIC, 5, 4, &[0x2a, 0xb7, 0, 17, 0xb1][..]),
            (STATIC, 6, 4, &[0xb1][..]),
            (PUBLIC | STATIC, 7, 4, &[0xb1][..]),
            (PRIVATE | STATIC, 8, 4, &[0xb1][..]),
            (flags, 9, 13, code),
        ] {
            out.extend(access.to_be_bytes());
            out.extend([0,name, 0,signature, 0,1, 0,3]);
            out.extend((12 + body.len() as u32).to_be_bytes());
            out.extend([0,2, 0,2]);
            out.extend((body.len() as u32).to_be_bytes());
            out.extend_from_slice(body);
            out.extend([0,0, 0,0]);
        }
        out.extend([0,0]);
        out
    }

    #[test]
    fn abstract_library_exposes_only_static_members_and_checks_declarations() {
        const ABSTRACT: u16 = 0x0400;
        // Флаги и Code меняем только в собственном тестовом классе.
        let make = |flags, has_code: bool| {
            let mut bytes = library_bytes(true, flags, "()V", &[0xb1]);
            let i = bytes.windows(10).position(|v| v == [0,33, 0,14, 0,15, 0,0, 0,2]).unwrap();
            bytes[i] = 4;
            if !has_code {
                // У пятого метода остаются заголовок, ноль атрибутов и конец класса.
                bytes.truncate(bytes.len() - (2 + 19 + 2));
                bytes.extend([0,0, 0,0]);
            }
            bytes
        };
        let ok = make(PUBLIC | ABSTRACT, false);
        assert!(parse(&ok, &mut 256).is_err());
        let (_, library) = LibraryClass::parse(&ok).unwrap();
        let caller = "probe/Library";
        library.check_class(caller).unwrap();
        library.check_access(&key("work", "()V"), caller, true).unwrap();
        library.check_access(&key("shared", "I"), caller, true).unwrap();
        assert!(library.check_new(caller).is_err());
        assert!(!library.has_method(&key("extra", "()V")));
        for (name, desc) in [("<init>", "()V"), ("extra", "()V"), ("local", "I")] {
            assert!(library.check_access(&key(name, desc), caller, false).is_err(), "{name}");
        }
        assert!(LibraryClass::parse(&make(ABSTRACT, true)).is_err());
        for flags in [PUBLIC, ABSTRACT | PRIVATE, ABSTRACT | FINAL, ABSTRACT | STATIC,
                      ABSTRACT | PUBLIC | 0x0004] {
            assert!(LibraryClass::parse(&make(flags, false)).is_err(), "{flags}");
        }
    }

    #[test]
    fn library_only_translates_selected_bodies_with_the_shared_budget() {
        let (skeleton, library) = {
            // Многомерный массив остаётся недоступным при обращении к extra.
            let bytes = library_bytes(true, STATIC, "()V", &[0xc5, 0,14, 2, 0x57, 0xb1]);
            assert!(parse(&bytes, &mut 64).is_err());
            LibraryClass::parse(&bytes).unwrap()
        };
        assert_eq!(skeleton.name.as_ref(), "probe/Library");
        assert!(skeleton.methods.is_empty());
        assert_eq!(skeleton.fields.len(), 2);
        let mut budget = 5;
        let constructor = library.translate(&key("<init>", "()V"), &mut budget).unwrap();
        assert_eq!(constructor.ops.len(), 3);
        assert!(constructor.public && !constructor.static_);
        let init = key("<clinit>", "()V");
        assert!(library.has_method(&init));
        assert!(library.check_access(&init, "probe/Library", true).is_err());
        assert!(library.translate(&init, &mut budget).unwrap().static_);
        let work = key("work", "()V");
        assert!(library.translate(&work, &mut budget).unwrap().public);
        assert_eq!(budget, 0);
        assert!(library.translate(&work, &mut budget).is_err());
        assert!(library.translate(&key("extra", "()V"), &mut 64).is_err());
        let other_owner = Member { owner: "probe/Other".into(), ..work };
        for missing in [other_owner, key("work", "(I)V"), key("absent", "()V"), key("shared", "I")] {
            assert!(!library.has_method(&missing));
            assert!(library.translate(&missing, &mut 1).is_err());
        }
    }

    #[test]
    fn eager_methods_keep_the_original_declaration_order() {
        let bytes = library_bytes(true, STATIC, "()V", &[0xb1]);
        let class = parse(&bytes, &mut 7).unwrap();
        let names: Vec<_> = class.methods.iter().map(|m| m.key.name.as_ref()).collect();
        assert_eq!(names, ["<init>", "<clinit>", "work", "secret", "extra"]);
        assert!(parse(&bytes, &mut 6).is_err());
    }

    #[test]
    fn library_checks_caller_package_member_visibility_and_invocation_kind() {
        let work = key("work", "()V");
        for public in [false, true] {
            let bytes = library_bytes(public, STATIC, "()V", &[0xb1]);
            let (_, library) = LibraryClass::parse(&bytes).unwrap();
            assert!(library.check_class("probe/Caller").is_ok());
            assert_eq!(library.check_class("other/Caller").is_ok(), public);
            assert_eq!(library.check_access(&work, "other/Caller", true).is_ok(), public);
            assert!(library.check_access(&work, "probe/Caller", true).is_ok());
            assert!(library.check_access(&work, "probe/Caller", false).is_err());
            assert!(library.check_access(&key("extra", "()V"), "probe/Caller", true).is_ok());
            assert!(library.check_access(&key("extra", "()V"), "probe/sub/Caller", true).is_err());
            assert!(library.check_access(&key("secret", "()V"), "probe/Library", true).is_ok());
            assert!(library.check_access(&key("secret", "()V"), "probe/Caller", true).is_err());
            assert!(library.check_access(&key("work", "(I)V"), "probe/Caller", true).is_err());
            assert!(library.check_access(&key("<init>", "()V"), "probe/Caller", true).is_err());
        }
    }

    #[test]
    fn library_final_writes_require_the_exact_declaring_initializer() {
        let (_, library) = LibraryClass::parse(&library_bytes(true, STATIC, "()V", &[0xb1])).unwrap();
        let init = key("<init>", "()V");
        let clinit = key("<clinit>", "()V");
        let other_init = Member { owner: "probe/Other".into(), ..init.clone() };
        let shared = key("shared", "I");
        let local = key("local", "I");
        assert!(library.check_field(&shared, &clinit, true, true).is_ok());
        assert!(library.check_field(&shared, &other_init, true, false).is_ok());
        assert!(library.check_field(&local, &init, false, true).is_ok());
        assert!(library.check_field(&local, &other_init, false, false).is_err());
        assert!(library.check_field(&shared, &init, true, true).is_err());
        assert!(library.check_field(&shared, &clinit, false, true).is_err());
        assert!(library.check_field(&local, &clinit, false, true).is_err());
        assert!(library.check_field(&local, &key("<init>", "(I)V"), false, true).is_err());
        assert!(library.check_field(&shared, &key("work", "()V"), true, true).is_err());
        assert!(library.check_field(&key("work", "()V"), &init, true, false).is_err());
    }

    #[test]
    fn library_rejects_malformed_structure_even_in_unrequested_methods() {
        for desc in ["", "()VV", "(Lbad.name;)V", "(Lx//y;)V", "([V)V", "(V)V", "(JJ)V"] {
            assert!(LibraryClass::parse(&library_bytes(true, STATIC, desc, &[0xb1])).is_err(), "{desc}");
        }
        for flags in [PUBLIC | PRIVATE, 0x0100, 0x0400] {
            assert!(LibraryClass::parse(&library_bytes(true, flags, "()V", &[0xb1])).is_err());
        }
        assert!(LibraryClass::parse(&library_bytes(true, STATIC, "()V", &[])).is_err());
        let bytes = library_bytes(true, STATIC, "()V", &[0xb1]);
        for n in 0..bytes.len() {
            assert!(LibraryClass::parse(&bytes[..n]).is_err());
        }
    }

    #[test]
    fn scalar_float_and_double_identity_fit_both_translation_paths() {
        for (desc, body) in [("(D)D", &[0x26, 0xaf][..]), ("(F)F", &[0x22, 0xae][..])] {
            let bytes = library_bytes(true, STATIC, desc, body);
            let (_, library) = LibraryClass::parse(&bytes).unwrap();
            library.translate(&key("extra",desc), &mut 32).unwrap();
            parse(&bytes, &mut 32).unwrap();
        }
    }

    #[test]
    fn unsupported_method_features_and_bad_flow_fail_when_selected() {
        for (flags, desc, body) in [
            (STATIC, "(D)D", &[0x27, 0xaf][..]), // dload_1 выходит за два слота
            (STATIC, "(D)F", &[0x26, 0xaf][..]), // dreturn вместо freturn
            (STATIC, "([D)V", &[0xb1][..]),
            (STATIC | SYNCHRONIZED, "()V", &[0xb1][..]),
            (STATIC, "()V", &[0x57, 0xb1][..]),
            (STATIC, "()V", &[0xa7, 0, 1, 0xb1][..]),
        ] {
            let bytes = library_bytes(true, flags, desc, body);
            let (_, library) = LibraryClass::parse(&bytes).unwrap();
            assert!(library.translate(&key("work", "()V"), &mut 1).is_ok());
            assert!(library.translate(&key("extra", desc), &mut 32).is_err());
            assert!(parse(&bytes, &mut 32).is_err());
        }
    }

    #[test]
    fn library_checks_bootstrap_and_pool_links_before_selecting_bodies() {
        let mut pool = Pool {
            table: vec![
                Constant::Empty, Constant::Utf("probe/Library".into()), Constant::Class(1),
                Constant::Utf("bootstrap".into()), Constant::Utf("()V".into()),
                Constant::Pair(3, 4), Constant::Ref(10, 2, 5), Constant::Handle(6, 6),
                Constant::Dynamic(0, 5), Constant::MethodType(4),
            ],
            boot: vec![Bootstrap { handle: 7, arguments: vec![9] }],
        };
        assert!(pool.validate().is_ok());
        pool.boot[0].arguments[0] = 3;
        assert!(pool.validate().is_err());
        pool.boot[0].arguments.clear();
        pool.boot[0].handle = 6;
        assert!(pool.validate().is_err());
        pool.boot[0].handle = 7;
        for bad in [Constant::Handle(9, 6), Constant::Dynamic(1, 5), Constant::Class(99),
                    Constant::MethodType(1), Constant::Ref(9, 2, 5)] {
            pool.table[9] = bad;
            assert!(pool.validate().is_err());
        }
    }

    #[test]
    fn valid_exception_tables_can_be_indexed_but_not_executed() {
        let pool = Pool { table: vec![Constant::Empty], boot: vec![] };
        let key = key("extra", "()V");
        let mut bytes = [
            0,1, 0,0, 0,0,0,3, 0xb1,0x57,0xb1, 0,1,
            0,0, 0,1, 0,1, 0,0, 0,0,
        ];
        let (info, code) = MethodInfo::read(&key, STATIC, None, &pool, &bytes, false).unwrap();
        assert!(info.translate(&key, code, &pool, &mut 32).is_err());
        for (index, bad) in [(14, 1), (16, 4), (18, 3), (20, 1)] {
            let original = bytes[index];
            bytes[index] = bad;
            assert!(MethodInfo::read(&key, STATIC, None, &pool, &bytes, false).is_err());
            bytes[index] = original;
        }
    }

    fn event_pool() -> Pool {
        let name = |s: &str| Constant::Utf(s.into());
        // 1–4 обозначают аннотацию и её поля, 5–7 — числа, 8–9 — чужие
        // имена, 10–15 — все допустимые приоритеты по порядку.
        Pool { table: vec![
            Constant::Empty, name("Lorg/bukkit/event/EventHandler;"), name("priority"),
            name("Lorg/bukkit/event/EventPriority;"), name("ignoreCancelled"),
            Constant::Integer(0), Constant::Integer(1), Constant::Integer(2),
            name("Lprobe/Other;"), name("LAST"),
            name("LOWEST"), name("LOW"), name("NORMAL"), name("HIGH"), name("HIGHEST"), name("MONITOR"),
        ], boot: vec![] }
    }

    #[test]
    fn event_handler_defaults_are_distinct_from_an_unannotated_method() {
        let p = event_pool();
        assert_eq!(p.annotations(&[0,0]).unwrap(), None);
        assert_eq!(p.annotations(&[0,1, 0,8, 0,1, 0,4,b'Z',0,6]).unwrap(), None);
        let default = Some(EventHandler { priority: Priority::Normal, ignore_cancelled: false });
        assert_eq!(Some(EventHandler::default()), default);
        assert_eq!(p.annotations(&[0,1, 0,1, 0,0]).unwrap(), default);
        assert_eq!(p.annotations(&[0,1, 0,1, 0,1, 0,4,b'Z',0,5]).unwrap(), default);
        // Посторонние аннотации с обеих сторон не должны сбить обработчик.
        assert_eq!(p.annotations(&[0,3, 0,8, 0,0, 0,1, 0,0, 0,8, 0,1, 0,2,b'e',0,8,0,9]).unwrap(), default);
    }

    #[test]
    fn event_handler_accepts_six_priorities_and_either_field_order() {
        let p = event_pool();
        let ordered = [Priority::Lowest, Priority::Low, Priority::Normal, Priority::High, Priority::Highest, Priority::Monitor];
        for (index, priority) in (10..=15).zip(ordered) {
            let priority_only = [0,1, 0,1, 0,1, 0,2,b'e',0,3,0,index];
            assert_eq!(p.annotations(&priority_only).unwrap(), Some(EventHandler { priority, ignore_cancelled: false }));
            for encoded in [
                [0,1, 0,1, 0,2, 0,2,b'e',0,3,0,index, 0,4,b'Z',0,6],
                [0,1, 0,1, 0,2, 0,4,b'Z',0,6, 0,2,b'e',0,3,0,index],
            ] {
                assert_eq!(p.annotations(&encoded).unwrap(), Some(EventHandler { priority, ignore_cancelled: true }));
            }
        }
        let ignore = [0,1, 0,1, 0,1, 0,4,b'Z',0,6];
        assert_eq!(p.annotations(&ignore).unwrap(), Some(EventHandler { priority: Priority::Normal, ignore_cancelled: true }));
    }

    #[test]
    fn malformed_event_handlers_are_rejected_before_registration() {
        let p = event_pool();
        let bad: &[&[u8]] = &[
            &[0,2, 0,1, 0,0, 0,1, 0,0], // Две аннотации на одном методе.
            &[0,1, 0,1, 0,2, 0,2,b'e',0,3,0,10, 0,2,b'e',0,3,0,12],
            &[0,1, 0,1, 0,2, 0,4,b'Z',0,5, 0,4,b'Z',0,6],
            &[0,1, 0,1, 0,1, 0,2,b'e',0,8,0,10], // Чужое перечисление с тем же именем константы.
            &[0,1, 0,1, 0,1, 0,2,b'e',0,3,0,9],
            &[0,1, 0,1, 0,1, 0,2,b'Z',0,6],
            &[0,1, 0,1, 0,1, 0,4,b'e',0,3,0,12],
            &[0,1, 0,1, 0,1, 0,4,b'Z',0,7], // У boolean допустимы только 0 и 1.
            &[0,1, 0,1, 0,1, 0,4,b'Z',0,9],
            &[0,1, 0,1, 0,1, 0,4,b'I',0,6],
            &[0,1, 0,1, 0,1, 0,9,b'Z',0,6],
            &[0,1, 0,1, 0,1, 0,2,b'e',0,3,0],
            &[0,1, 0,1, 0,0, 0],
        ];
        for bytes in bad { assert!(p.annotations(bytes).is_err(), "{bytes:?}"); }
    }

    #[test]
    fn modified_utf8_keeps_nuls_cyrillic_and_supplementary_characters() {
        assert_eq!(utf(&[0xc0,0x80,0xd0,0xaf,0xed,0xa0,0xbd,0xed,0xb8,0x80]).unwrap().as_ref(), "\0Я😀");
        for bad in [&[0][..], &[0xc0,0x81], &[0xed,0xa0,0xbd], &[0xf0,0x9f,0x98,0x80], &[0xe0,0]] {
            assert!(utf(bad).is_err());
        }
    }

    #[test]
    fn interface_list_is_bounded_and_unique_by_name() {
        let p = Pool {
            table: vec![Constant::Empty, Constant::Utf("A".into()), Constant::Class(1),
                Constant::Utf("B".into()), Constant::Class(3), Constant::Class(1)],
            boot: vec![],
        };
        let names = p.interfaces(&mut Reader::new(&[0, 2, 0, 4, 0, 2])).unwrap();
        assert_eq!(names, [Text::from("B"), Text::from("A")]);
        assert!(p.interfaces(&mut Reader::new(&[0, 2, 0, 2, 0, 5])).is_err());
        assert!(p.interfaces(&mut Reader::new(&[0, 129])).unwrap_err().contains("много"));
    }

    #[test]
    fn anewarray_preserves_string_and_object_allocations() {
        let p = Pool {
            table: vec![Constant::Empty, Constant::Utf("java/lang/String".into()), Constant::Class(1),
                Constant::Utf("java/lang/Object".into()), Constant::Class(3),
                Constant::Utf("[I".into()), Constant::Class(5),
                Constant::Utf("test/Thing".into()), Constant::Class(7)],
            boot: vec![],
        };
        let sig = Signature::parse("()V").unwrap();
        let decode = |bytes: &[u8]| translate::code(bytes, &p, 0, &sig, &mut 16, None);
        let ops = decode(&[0xbd, 0, 2, 0xbd, 0, 4]).unwrap();
        assert!(matches!(ops.as_slice(), [Op::StringArrayNew, Op::ArrayNew]));
        assert!(matches!(decode(&[0xbd, 0, 8]).unwrap().as_slice(),
            [Op::GuestArrayNew(name)] if name.as_ref() == "test/Thing"));
        assert!(decode(&[0xbd, 0, 6]).unwrap_err().contains("многомерные"));
        assert!(matches!(decode(&[0xc0, 0, 6]).unwrap().as_slice(), [Op::Cast(ty)] if ty.as_ref() == "[I"));
        use crate::arrays::Primitive::*;
        for (code,kind) in [(4,Boolean), (5,Char), (8,Byte), (9,Short), (10,Int), (11,Long)] {
            assert!(matches!(decode(&[0xbc, code]).unwrap().as_slice(), [Op::PrimitiveNew(k)] if *k == kind));
        }
        for code in [0, 3, 6, 7, 12, 255] { assert!(decode(&[0xbc, code]).is_err()); }
        assert!(decode(&[0xbc]).is_err());
        assert!(decode(&[0xc5, 0, 6, 1]).unwrap_err().contains("многомерные"));
    }

    #[test]
    fn array_descriptors_accept_one_dimension_of_supported_types() {
        for desc in ["[I", "[B", "[J", "[C", "[Z", "[S"] {
            assert_eq!(field_type(desc), Ok(Type::Ref));
        }
        let sig = Signature::parse("([J[I[BLjava/lang/Object;)[C").unwrap();
        assert_eq!(sig.args.as_ref(), [Type::Ref; 4]);
        assert_eq!(sig.result, Type::Ref);
        for desc in ["[F", "[D", "[", "[V", "[Q", "[II", "[[B"] { assert!(field_type(desc).is_err()); }
        assert!(Signature::parse("([[Ljava/lang/String;)V").unwrap_err().contains("многомерные"));
        assert_eq!(field_type("[Ljava/lang/Object;"), Ok(Type::Ref));
    }

    #[test]
    fn bad_descriptors_fail_before_execution() {
        for d in ["(I)V!", "(V)V", "(L;)V", "(I", "(Lx)V", "([V)V", "([F)Z", "()"] {
            assert!(Signature::parse(d).is_err(), "{d}");
        }
        let sig = Signature::parse("([Ljava/lang/String;JZ)Ljava/lang/Object;").unwrap();
        assert_eq!(sig.args.as_ref(), [Type::Ref, Type::Long, Type::Int]);
        assert_eq!(sig.result, Type::Ref);
    }
}
