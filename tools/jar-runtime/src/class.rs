//! Чтение class-файла по JVM Specification, глава 4. Ссылки на таблицу
//! констант нужны только переводчику. Исполнитель индексов из JAR не видит.
use std::collections::BTreeSet;

use crate::{Result, Text};
use crate::translate::{self, Op};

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
pub(crate) enum Literal { Integer(i32), Long(i64), String(Text) }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Type { Int, Long, Ref, Void }

impl Type {
    pub fn width(self) -> usize {
        match self { Type::Void => 0, Type::Long => 2, _ => 1 }
    }
}

fn next_type(bytes: &mut &[u8]) -> Result<Type> {
    let (&tag, tail) = bytes.split_first().ok_or("оборван тип")?;
    *bytes = tail;
    Ok(match tag {
        b'B'|b'C'|b'I'|b'S'|b'Z' => Type::Int,
        b'J' => Type::Long,
        b'V' => Type::Void,
        b'L' => {
            let end = bytes.iter().position(|c| *c == b';').filter(|&n| n != 0).ok_or("неверный тип ссылки")?;
            *bytes = &bytes[end + 1..];
            Type::Ref
        }
        b'[' => match bytes.first() {
            Some(b'L') => next_type(bytes)?,
            Some(b'[') => return Err("многомерные массивы не поддерживаются".into()),
            Some(b'B' | b'C' | b'I' | b'J' | b'S' | b'Z') => {
                *bytes = &bytes[1..];
                Type::Ref
            }
            Some(b'F' | b'D') => return Err("массивы float и double не поддерживаются".into()),
            _ => return Err("неверный тип элемента массива".into()),
        },
        _ => return Err(format!("неподдерживаемый тип 0x{tag:02x}")),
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

pub(crate) struct Class {
    pub name: Text,
    pub public: bool,
    pub parent: Text,
    pub interfaces: Vec<Text>,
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
    Empty, Utf(Text), Integer(i32), Long(i64), Class(u16), String(u16),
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
                5 => Constant::Long(i64::from_be_bytes(r.take(8)?.try_into().unwrap())),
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
            if tag == 5 { table.push(Constant::Empty); }
        }
        if table.len() != count { return Err("оборванный long".into()); }
        Ok(Self { table, boot: Vec::new() })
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

pub(crate) fn parse(bytes: &[u8], budget: &mut usize) -> Result<Class> {
    let mut r = Reader::new(bytes);
    if r.u32()? != 0xcafebabe { return Err("нет заголовка class".into()); }
    let minor = r.u16()?;
    let major = r.u16()?;
    if minor != 0 || !(52..=69).contains(&major) {
        return Err(format!("версия class {major}.{minor} вне Java 8–25"));
    }
    let mut p = Pool::parse(&mut r)?;
    let access = r.u16()?;
    if access & (0x0200|0x0400|0x8000) != 0 { return Err("ожидается конкретный класс".into()); }
    let name = p.class(r.u16()?)?;
    let parent = p.class(r.u16()?)?;
    let interfaces = p.interfaces(&mut r)?;
    let mut fields = Vec::new();
    let mut seen = BTreeSet::new();
    for _ in 0..r.u16()? {
        let flags = r.u16()?;
        let key = Member { owner: name.clone(), name: p.symbol(r.u16()?)?, desc: p.symbol(r.u16()?)? };
        if fields.len() >= 128 || !seen.insert(key.clone()) { return Err("слишком много или повтор поля".into()); }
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
                    ("J", Literal::Long(_)) | ("Ljava/lang/String;", Literal::String(_))) {
                    return Err(format!("неверный тип ConstantValue для {key}"));
                }
                initial = Some(value);
            }
        }
        // JVMS §4.7.2. У полей экземпляра значение задаёт код конструктора.
        let static_ = flags & 8 != 0;
        if !static_ { initial = None; }
        fields.push(Field { key, static_, ty, initial });
    }
    let mut raw = Vec::new();
    for _ in 0..r.u16()? {
        let flags = r.u16()?;
        let key = Member { owner: name.clone(), name: p.symbol(r.u16()?)?, desc: p.symbol(r.u16()?)? };
        if raw.len() >= 256 || !seen.insert(key.clone()) { return Err("слишком много или повтор метода".into()); }
        if flags & (0x0100|0x0400|0x0020) != 0 { return Err(format!("недопустимый метод {key}")); }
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
        let event = annotations.map(|v| p.annotations(v)).transpose()?.flatten();
        raw.push((key, flags, event, code.ok_or("нет тела метода")?));
    }
    for (attr,bytes) in p.attributes(&mut r)? {
        if attr.as_ref() != "BootstrapMethods" { continue; }
        let mut b = Reader::new(bytes);
        for _ in 0..b.u16()? {
            let handle = b.u16()?;
            let n = b.u16()?;
            if n > 64 { return Err("слишком много параметров bootstrap".into()); }
            let arguments = (0..n).map(|_| b.u16()).collect::<Result<Vec<_>>>()?;
            p.boot.push(Bootstrap { handle, arguments });
        }
        b.done()?;
    }
    r.done()?;
    let mut methods = Vec::with_capacity(raw.len());
    for (key, flags, event, bytes) in raw {
        let static_ = flags & 8 != 0;
        let public = flags & 1 != 0;
        let signature = Signature::parse(&key.desc)?;
        if (key.name.as_ref() == "<clinit>" && (!static_ || key.desc.as_ref() != "()V"))
            || (key.name.as_ref() == "<init>" && (static_ || signature.result != Type::Void)) {
            return Err(format!("неверная сигнатура инициализатора {key}"));
        }
        let mut r = Reader::new(bytes);
        let stack = usize::from(r.u16()?);
        let locals = usize::from(r.u16()?);
        let len = r.u32()? as usize;
        let needed = signature.args.iter().map(|t| t.width()).sum::<usize>() + usize::from(!static_);
        if locals < needed || locals > 256 || stack > 256 || !(1..=65535).contains(&len) {
            return Err(format!("неверные размеры кадра {key}"));
        }
        let code = r.take(len)?;
        if r.u16()? != 0 { return Err(format!("{key} требует обработчиков исключений")); }
        p.attributes(&mut r)?;
        r.done()?;
        let ops = translate::code(code, &p, locals, &signature, budget).map_err(|e| format!("{key} ({e})"))?;
        translate::check_flow(&ops, stack).map_err(|e| format!("{key} ({e})"))?;
        methods.push(Method { key, signature, public, static_, event, locals, stack, ops });
    }
    Ok(Class { name, public: access & 1 != 0, parent, interfaces, fields, methods })
}

#[cfg(test)]
mod tests {
    use super::*;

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
                Constant::Utf("[I".into()), Constant::Class(5)],
            boot: vec![],
        };
        let sig = Signature::parse("()V").unwrap();
        let decode = |bytes: &[u8]| translate::code(bytes, &p, 0, &sig, &mut 16);
        let ops = decode(&[0xbd, 0, 2, 0xbd, 0, 4]).unwrap();
        assert!(matches!(ops.as_slice(), [Op::StringArrayNew, Op::ArrayNew]));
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
        for d in ["(I)V!", "(V)V", "(L;)V", "(I", "(Lx)V", "([V)V", "(F)Z", "()"] {
            assert!(Signature::parse(d).is_err(), "{d}");
        }
        let sig = Signature::parse("([Ljava/lang/String;JZ)Ljava/lang/Object;").unwrap();
        assert_eq!(sig.args.as_ref(), [Type::Ref, Type::Long, Type::Int]);
        assert_eq!(sig.result, Type::Ref);
    }
}
