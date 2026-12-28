//! Узкий формат наблюдателей тика. Разбираем только известные уровни
//! аннотаций (JVMS §4.7.16), без рекурсивного обхода произвольных значений.
use super::{Constant, Member, Pool, Reader, FINAL, PRIVATE, PUBLIC};
use crate::Result;

const MIXIN: &str = "Lorg/spongepowered/asm/mixin/Mixin;";
const INJECT: &str = "Lorg/spongepowered/asm/mixin/injection/Inject;";
const AT: &str = "Lorg/spongepowered/asm/mixin/injection/At;";
const SERVER: &str = "Lnet/minecraft/server/MinecraftServer;";
const TICK: &str = "tickServer(Ljava/util/function/BooleanSupplier;)V";
const CALLBACK: &str = "(Lorg/spongepowered/asm/mixin/injection/callback/CallbackInfo;)V";
const OBJECT: &str = "java/lang/Object";

fn single(r: &mut Reader<'_>, tag: u8) -> Result<()> {
    if r.u8()? != b'[' || r.u16()? != 1 || r.u8()? != tag {
        return Err("Mixin: ожидается массив с одной целью".into());
    }
    Ok(())
}

// Имена сравниваем по содержимому: разные индексы пула могут быть синонимами.
fn pairs(p: &Pool, r: &mut Reader<'_>, kind: &str,
         mut value: impl FnMut(&str, &mut Reader<'_>) -> Result<()>) -> Result<()> {
    let count = r.u16()?;
    if !(1..=4).contains(&count) { return Err("Mixin: неверное число параметров".into()); }
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..count {
        let name = p.symbol(r.u16()?)?;
        if !seen.insert(name.clone()) { return Err(format!("Mixin: повтор {name}")); }
        if name.as_ref() == "remap" || (kind == INJECT && name.as_ref() == "cancellable") {
            if r.u8()? != b'Z' || !matches!(p.get(r.u16()?)?, Constant::Integer(0)) {
                return Err(format!("Mixin: допустимо только {name}=false"));
            }
        } else {
            value(&name, r)?;
        }
    }
    let required = if kind == INJECT { &["method", "at"][..] } else { &["value"][..] };
    if !required.iter().all(|&key| seen.contains(key)) {
        return Err(format!("Mixin: отсутствует обязательный параметр {kind}"));
    }
    Ok(())
}

fn annotation(p: &Pool, r: &mut Reader<'_>, kind: &str) -> Result<Option<bool>> {
    if r.u16()? != 1 || p.symbol(r.u16()?)?.as_ref() != kind {
        return Err(format!("Mixin: ожидается единственная аннотация {kind}"));
    }
    let mut head = None;
    pairs(p, r, kind, |name, r| {
        match (kind, name) {
            (MIXIN, "value") => {
                single(r, b'c')?;
                if p.symbol(r.u16()?)?.as_ref() != SERVER { return Err("Mixin: другая цель".into()); }
            }
            (INJECT, "method") => {
                single(r, b's')?;
                if p.symbol(r.u16()?)?.as_ref() != TICK { return Err("Inject: другой метод".into()); }
            }
            (INJECT, "at") => {
                single(r, b'@')?;
                if p.symbol(r.u16()?)?.as_ref() != AT { return Err("Inject: ожидается At".into()); }
                pairs(p, r, AT, |key, r| {
                    if key != "value" || r.u8()? != b's' { return Err("At: ожидается строка value".into()); }
                    head = Some(match p.symbol(r.u16()?)?.as_ref() {
                        "HEAD" => true,
                        "RETURN" => false,
                        _ => return Err("At: допустимы только HEAD и RETURN".into()),
                    });
                    Ok(())
                })?;
            }
            _ => return Err(format!("Mixin: неизвестный параметр {name}")),
        }
        Ok(())
    })?;
    Ok(head)
}

fn code(p: &Pool, r: &mut Reader<'_>, ctor: bool) -> Result<()> {
    let stack = r.u16()?;
    let locals = r.u16()?;
    let len = r.u32()? as usize;
    if stack > 256 || !(1..=256).contains(&locals) || (!ctor && locals < 2)
        || !(1..=65535).contains(&len) { return Err("Mixin: неверные размеры Code".into()); }
    let body = r.take(len)?;
    if ctor {
        let [0x2a, 0xb7, hi, lo, 0xb1] = body else { return Err("Mixin: непростой конструктор".into()); };
        let index = u16::from_be_bytes([*hi, *lo]);
        let target = p.member(index, false)?;
        if stack == 0 || !matches!(p.get(index)?, Constant::Ref(10, ..))
            || target.owner.as_ref() != OBJECT || target.name.as_ref() != "<init>" || target.desc.as_ref() != "()V" {
            return Err("Mixin: ожидается вызов Object.<init>()V".into());
        }
    }
    if r.u16()? != 0 { return Err("Mixin: обработчики исключений не поддерживаются".into()); }
    let mut seen = std::collections::BTreeSet::new();
    for (name, data) in p.attributes(r)? {
        if !seen.insert(name.clone()) { return Err(format!("Mixin: повтор {name}")); }
        let mut debug = Reader::new(data);
        let count = debug.u16()?;
        if count > 4096 { return Err("Mixin: слишком большая отладочная таблица".into()); }
        match name.as_ref() {
            "LineNumberTable" => for _ in 0..count {
                if usize::from(debug.u16()?) >= len { return Err("Mixin: строка вне Code".into()); }
                debug.u16()?;
            },
            "LocalVariableTable" => for _ in 0..count {
                let start = usize::from(debug.u16()?);
                let span = usize::from(debug.u16()?);
                super::member_name(&p.symbol(debug.u16()?)?, false)?;
                let desc = p.symbol(debug.u16()?)?;
                super::field_descriptor(&desc)?;
                let width = if matches!(desc.as_ref(), "J" | "D") { 2 } else { 1 };
                if start >= len || start + span > len || usize::from(debug.u16()?) + width > usize::from(locals) {
                    return Err("Mixin: неверная область локальной переменной".into());
                }
            },
            _ => return Err(format!("Mixin: неподдерживаемый атрибут Code {name}")),
        }
        debug.done()?;
    }
    Ok(())
}

fn attributes(p: &Pool, r: &mut Reader<'_>, method: Option<&Member>) -> Result<Option<bool>> {
    let ctor = method.is_some_and(|m| m.name.as_ref() == "<init>");
    let mut annotated = false;
    let mut head = None;
    let mut seen = std::collections::BTreeSet::new();
    for (name, data) in p.attributes(r)? {
        if !seen.insert(name.clone()) { return Err(format!("Mixin: повтор {name}")); }
        let mut attr = Reader::new(data);
        match name.as_ref() {
            "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations" if !ctor && !annotated => {
                head = annotation(p, &mut attr, if method.is_some() { INJECT } else { MIXIN })?;
                annotated = true;
            }
            "SourceFile" if method.is_none() => { p.symbol(attr.u16()?)?; }
            "Code" if method.is_some() => code(p, &mut attr, ctor)?,
            "MethodParameters" if method.is_some() && !ctor => {
                if attr.u8()? != 1 { return Err("Mixin: ожидается один параметр".into()); }
                let index = attr.u16()?;
                if index != 0 { super::member_name(&p.symbol(index)?, false)?; }
                if attr.u16()? & !FINAL != 0 { return Err("Mixin: неверные флаги параметра".into()); }
            }
            _ => return Err(format!("Mixin: неподдерживаемый атрибут {name}")),
        }
        attr.done()?;
    }
    if (!ctor && !annotated) || (method.is_some() && !seen.contains("Code")) {
        return Err("Mixin: нет обязательной аннотации или Code".into());
    }
    Ok(head)
}

/// Возвращает обработчики в порядке объявления: true — HEAD, false — RETURN.
/// Тела обработчиков затем проходят обычный перевод и проверку потока команд.
pub(crate) fn observers(bytes: &[u8], owner: &str) -> Result<Vec<(Member, bool)>> {
    if bytes.len() > crate::MAX_CLASS { return Err("слишком большой class-файл Mixin".into()); }
    let mut r = Reader::new(bytes);
    if r.u32()? != 0xcafebabe || r.u16()? != 0 || !(52..=69).contains(&r.u16()?) {
        return Err("Mixin: ожидается class Java 8–25".into());
    }
    let p = Pool::parse(&mut r)?;
    p.validate()?;
    const SUPER: u16 = 0x0020;
    const ABSTRACT: u16 = 0x0400;
    let flags = r.u16()?;
    let class = p.class(r.u16()?)?;
    super::class_name(&class)?;
    if flags & !(PUBLIC | FINAL | SUPER | ABSTRACT) != 0 || flags & (FINAL | ABSTRACT) == (FINAL | ABSTRACT)
        || class.as_ref() != owner || owner == OBJECT || p.class(r.u16()?)?.as_ref() != OBJECT
        || r.u16()? != 0 || r.u16()? != 0 {
        return Err("Mixin: ожидается класс без полей и интерфейсов с родителем Object".into());
    }
    let count = r.u16()?;
    if !(2..=3).contains(&count) { return Err("Mixin: ожидается конструктор и 1–2 обработчика".into()); }
    let mut ctor = false;
    let mut result: Vec<(Member, bool)> = Vec::new();
    for _ in 0..count {
        let access = r.u16()?;
        let key = Member { owner: class.clone(), name: p.symbol(r.u16()?)?, desc: p.symbol(r.u16()?)? };
        super::member_name(&key.name, true)?;
        if key.name.as_ref() == "<init>" && !ctor && key.desc.as_ref() == "()V" && matches!(access, 0 | PUBLIC | PRIVATE | 4) {
            attributes(&p, &mut r, Some(&key))?;
            ctor = true;
        } else if access == PRIVATE && !key.name.starts_with('<') && key.desc.as_ref() == CALLBACK {
            let head = attributes(&p, &mut r, Some(&key))?.ok_or("Mixin: нет At")?;
            if result.iter().any(|(other, phase)| other == &key || *phase == head) {
                return Err("Mixin: повтор метода или фазы".into());
            }
            result.push((key, head));
        } else { return Err(format!("Mixin: недопустимый метод {key}")); }
    }
    if !ctor { return Err("Mixin: нет конструктора".into()); }
    attributes(&p, &mut r, None)?;
    r.done()?;
    Ok(result)
}
