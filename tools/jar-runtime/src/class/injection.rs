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
    let limit = if kind == INJECT { 7 } else { 4 };
    if !(1..=limit).contains(&count) { return Err("Mixin: неверное число параметров".into()); }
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
            // У наблюдателя одна цель и одна точка вызова выбранной фазы.
            (INJECT, "require" | "expect" | "allow") => {
                if r.u8()? != b'I' || !matches!(p.get(r.u16()?)?, Constant::Integer(1)) {
                    return Err(format!("Inject: допустимо только {name}=1"));
                }
            }
            (INJECT, "method") => {
                single(r, b's')?;
                if !matches!(p.symbol(r.u16()?)?.as_ref(), TICK | "tickServer") { return Err("Inject: другой метод".into()); }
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

// JVMS §4.7.4. Только same_frame и same_frame_extended: стек пуст,
// локальные переменные совпадают с начальным кадром обработчика.
pub(super) fn frames(data: &[u8], len: usize) -> Result<Vec<usize>> {
    let mut r = Reader::new(data);
    let count = usize::from(r.u16()?);
    if count > 4096 { return Err("Mixin: слишком много кадров".into()); }
    let mut result = Vec::with_capacity(count);
    let mut base = 0;
    for _ in 0..count {
        let delta = match r.u8()? {
            n @ 0..=63 => usize::from(n),
            251 => usize::from(r.u16()?),
            _ => return Err("Mixin: ожидается кадр с пустым стеком и прежними переменными".into()),
        };
        let offset = base + delta;
        if offset >= len { return Err("Mixin: кадр вне Code".into()); }
        result.push(offset);
        base = offset + 1;
    }
    r.done()?;
    Ok(result)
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
        // Сами кадры сверяются с адресами переходов при переводе метода.
        if name.as_ref() == "StackMapTable" && !ctor && locals == 2 { continue; }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_annotation(kind: &str, data: &[u8]) -> Result<Option<bool>> {
        use Constant::{Empty, Integer, Utf};
        let p = Pool { table: vec![
            Empty, Utf(INJECT.into()), Utf("method".into()), Utf(TICK.into()),
            Utf("at".into()), Utf(AT.into()), Utf("value".into()), Utf("HEAD".into()),
            Utf("require".into()), Utf("expect".into()), Utf("allow".into()), Integer(1),
            Integer(0), Integer(-1), Integer(2), Utf("remap".into()), Utf("cancellable".into()),
            Utf(MIXIN.into()), Utf(SERVER.into()), Utf("require".into()), Utf("RETURN".into()),
        ], boot: vec![] };
        let mut r = Reader::new(data);
        let phase = annotation(&p, &mut r, kind)?;
        r.done()?;
        Ok(phase)
    }

    fn inject(extra: &[[u8; 5]], phase: u8) -> Vec<u8> {
        let mut data = vec![0, 1, 0, 1, 0, 2 + extra.len() as u8,
            0, 2, b'[', 0, 1, b's', 0, 3,
            0, 4, b'[', 0, 1, b'@', 0, 5, 0, 1, 0, 6, b's', 0, phase];
        for pair in extra { data.extend_from_slice(pair); }
        data
    }

    #[test]
    fn inject_accepts_optional_single_site_counts() {
        for key in 8..=10 {
            assert_eq!(parse_annotation(INJECT, &inject(&[[0, key, b'I', 0, 11]], 7)), Ok(Some(true)));
        }
        let all = [[0, 8, b'I', 0, 11], [0, 9, b'I', 0, 11], [0, 10, b'I', 0, 11],
                   [0, 15, b'Z', 0, 12], [0, 16, b'Z', 0, 12]];
        assert_eq!(parse_annotation(INJECT, &inject(&all, 20)), Ok(Some(false)));
    }

    #[test]
    fn inject_rejects_bad_counts_and_wrong_levels() {
        for key in 8..=10 {
            for (tag, index) in [(b'I', 12), (b'I', 13), (b'I', 14), (b'I', 7), (b'Z', 11), (b'B', 11)] {
                assert!(parse_annotation(INJECT, &inject(&[[0, key, tag, 0, index]], 7)).is_err());
            }
            let pair = [0, key, b'I', 0, 11];
            assert!(parse_annotation(INJECT, &inject(&[pair, pair], 7)).is_err());
            let mut nested = inject(&[], 7);
            nested[23] = 2; // Два параметра у At.
            nested.extend_from_slice(&pair);
            assert!(parse_annotation(INJECT, &nested).is_err());
            let mut class = vec![0, 1, 0, 17, 0, 2, 0, 6, b'[', 0, 1, b'c', 0, 18];
            class.extend_from_slice(&pair);
            assert!(parse_annotation(MIXIN, &class).is_err());
        }
        let aliases = [[0, 8, b'I', 0, 11], [0, 19, b'I', 0, 11]];
        assert!(parse_annotation(INJECT, &inject(&aliases, 7)).is_err());
    }

    #[test]
    fn same_frames_use_relative_offsets_and_exact_lengths() {
        assert_eq!(frames(&[0, 3, 5, 0, 251, 0, 70], 78).unwrap(), [5, 6, 77]);
        for bad in [&[0, 1, 64][..], &[0, 1, 251, 0], &[0, 1, 12], &[0, 2, 10, 1],
                    &[0, 0, 1], &[0, 1, 255], &[16, 1]] {
            assert!(frames(bad, 12).is_err());
        }
    }
}
