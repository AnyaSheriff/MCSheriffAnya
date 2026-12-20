//! Чистые операции из Java SE 25. Сигнатуры и ссылки в contracts/java.json.
//! Индексы Java считаются в UTF-16. В строке ядра нельзя хранить одиночный
//! суррогат, но charAt и поиск по числовому коду различают обе части пары.
use crate::Result;
use crate::class::Member;
use crate::runtime::{Handle, MAX_STRING, Object, State, Value};
use crate::translate::Mode;

const STRING: &str = "java/lang/String";
const BUILDER: &str = "java/lang/StringBuilder";
const SEQUENCE: &str = "java/lang/CharSequence";
const UUID: &str = "java/util/UUID";
const INTEGER: &str = "java/lang/Integer";
const LONG: &str = "java/lang/Long";
const BOOLEAN: &str = "java/lang/Boolean";
const INDEX: &str = "индекс за границами строки";
const SURROGATE: &str = "непарный суррогат в результате";
const TOO_LONG: &str = "слишком длинная строка";

pub(super) fn resolve(k: &Member, mode: Mode) -> bool {
    let (owner, name, desc) = (k.owner.as_ref(), k.name.as_ref(), k.desc.as_ref());
    match mode {
        Mode::Virtual => matches!((owner, name, desc),
            (STRING | SEQUENCE | UUID, "toString", "()Ljava/lang/String;") |
            (STRING | BUILDER | SEQUENCE, "isEmpty", "()Z") |
            (STRING | BUILDER | SEQUENCE, "length", "()I") |
            (STRING, "isBlank", "()Z") |
            (STRING, "hashCode", "()I") |
            (STRING, "equals", "(Ljava/lang/Object;)Z") |
            (STRING, "contains", "(Ljava/lang/CharSequence;)Z") |
            (STRING, "equalsIgnoreCase" | "startsWith" | "endsWith", "(Ljava/lang/String;)Z") |
            (STRING, "startsWith", "(Ljava/lang/String;I)Z") |
            (STRING, "compareTo", "(Ljava/lang/String;)I") |
            (STRING, "trim" | "strip" | "stripLeading" | "stripTrailing" |
                "toLowerCase" | "toUpperCase", "()Ljava/lang/String;") |
            (STRING, "concat", "(Ljava/lang/String;)Ljava/lang/String;") |
            (STRING | BUILDER | SEQUENCE, "charAt", "(I)C") |
            (STRING | BUILDER, "codePointAt", "(I)I") |
            (STRING | BUILDER, "substring", "(I)Ljava/lang/String;" | "(II)Ljava/lang/String;") |
            (STRING | BUILDER | SEQUENCE, "subSequence", "(II)Ljava/lang/CharSequence;") |
            (STRING, "indexOf" | "lastIndexOf", "(I)I" | "(II)I" |
                "(Ljava/lang/String;)I" | "(Ljava/lang/String;I)I") |
            (STRING, "replace", "(CC)Ljava/lang/String;" |
                "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;")
        ),
        Mode::Static => matches!((owner, name, desc),
            (BOOLEAN, "parseBoolean", "(Ljava/lang/String;)Z") |
            (BOOLEAN, "toString", "(Z)Ljava/lang/String;") |
            (INTEGER, "parseInt" | "parseUnsignedInt", "(Ljava/lang/String;)I" | "(Ljava/lang/String;I)I") |
            (LONG, "parseLong" | "parseUnsignedLong", "(Ljava/lang/String;)J" | "(Ljava/lang/String;I)J") |
            (INTEGER, "toString" | "toUnsignedString", "(II)Ljava/lang/String;") |
            (LONG, "toString" | "toUnsignedString", "(JI)Ljava/lang/String;") |
            (INTEGER, "toString" | "toUnsignedString" | "toBinaryString" |
                "toHexString" | "toOctalString", "(I)Ljava/lang/String;") |
            (LONG, "toString" | "toUnsignedString" | "toBinaryString" |
                "toHexString" | "toOctalString", "(J)Ljava/lang/String;")
        ),
        Mode::Special => false,
    }
}

// В перегрузках с CharSequence читаем текущее содержимое StringBuilder
// без копии и вызова гостевого кода. String.equals(Object) сюда не попадает.
pub(super) fn sequence<'a>(state: &'a State, value: &'a Value) -> Result<&'a str> {
    let s = if let Value::Str(s) = value {
        s.as_ref()
    } else {
        let Object::Buffer(s) = state.get(value)? else {
            return Err("ожидается строка или StringBuilder".into());
        };
        s.as_str()
    };
    if s.len() > MAX_STRING { return Err(TOO_LONG.into()); }
    Ok(s)
}

pub(super) fn append_sequence(state: &State, source: &Value, range: &[Value]) -> Result<(String, usize)> {
    let s = if *source == Value::Null { "null" } else { sequence(state, source)? };
    match range {
        [] => Ok((s.to_owned(), 0)),
        [start, end] => {
            // Срез в единицах UTF-16 читается до изменения приёмника, в том числе при append(this, ...).
            let part = substring(s, start.int()?, Some(end.int()?))?;
            Ok((part.string()?.to_owned(), s.len() / 16))
        }
        _ => Err("неверные границы append".into()),
    }
}

pub(super) fn cost(state: &State, k: &Member, this: &Value, args: &[Value]) -> Result<usize> {
    let n = match k.owner.as_ref() {
        BUILDER | SEQUENCE => sequence(state, this)?.len(),
        _ => this.string().map_or(0, str::len),
    };
    if k.desc.starts_with("(Ljava/lang/CharSequence;") {
        let [first, rest @ ..] = args else { return Err("нет аргумента CharSequence".into()) };
        let from = sequence(state, first)?.len();
        let to = rest.first().map(|v| sequence(state, v)).transpose()?.map_or(0, str::len);
        // Пустой шаблон допускает вставку и в конце строки.
        let growth = if to > from {
            ((1 + n / from.max(1)) * to).min(MAX_STRING)
        } else { 0 };
        return Ok((n + from + to + growth) / 16);
    }
    Ok((n + args.iter().map(|v| v.string().map_or(0, str::len)).sum::<usize>()) / 16)
}

fn whitespace(c: char) -> bool {
    // Character.isWhitespace исключает неразрывные пробелы и U+0085.
    matches!(c, '\t'..='\r' | '\u{1c}'..=' ' | '\u{1680}' |
        '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}' |
        '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
}

fn fold(c: char) -> char {
    // equalsIgnoreCase сравнивает по одной кодовой точке, без расширения ß в SS.
    let mut upper = c.to_uppercase();
    let first = upper.next().unwrap_or(c);
    let one = if upper.next().is_none() { first } else { c };
    one.to_lowercase().next().unwrap_or(one)
}

fn compare(s: &str, other: &str) -> i32 {
    for (a, b) in s.encode_utf16().zip(other.encode_utf16()) {
        if a != b { return i32::from(a) - i32::from(b); }
    }
    s.encode_utf16().count() as i32 - other.encode_utf16().count() as i32
}

fn from_units(units: impl Iterator<Item = u16>) -> Result<Value> {
    let mut out = String::new();
    for decoded in char::decode_utf16(units) {
        let c = decoded.map_err(|_| SURROGATE)?;
        if out.len() + c.len_utf8() > MAX_STRING { return Err(TOO_LONG.into()); }
        out.push(c);
    }
    Value::text(out)
}

fn substring(s: &str, begin: i32, end: Option<i32>) -> Result<Value> {
    let len = s.encode_utf16().count() as i32;
    let end = end.unwrap_or(len);
    if begin < 0 || begin > end || end > len { return Err(INDEX.into()); }
    from_units(s.encode_utf16().skip(begin as usize).take((end - begin) as usize))
}

fn replace(s: &str, from: &str, to: &str) -> Result<Value> {
    // Вставка внутрь суррогатной пары дала бы недопустимую строку ядра.
    if from.is_empty() && !to.is_empty() && s.chars().any(|c| c.len_utf16() == 2) {
        return Err(SURROGATE.into());
    }
    if to.len() > from.len() {
        let room = MAX_STRING.checked_sub(s.len()).ok_or(TOO_LONG)?;
        let limit = room / (to.len() - from.len());
        if s.matches(from).count() > limit { return Err(TOO_LONG.into()); }
    }
    Value::text(s.replace(from, to))
}

// При поиске подстроки граница внутри пары сдвигается к следующей
// кодовой точке для начала диапазона и к предыдущей для конца.
fn byte_index(s: &str, offset: i32, round_up: bool) -> usize {
    let mut pos = 0;
    for (i, c) in s.char_indices() {
        let next = pos + c.len_utf16() as i32;
        if pos >= offset || (!round_up && next > offset) { return i; }
        pos = next;
    }
    s.len()
}

fn search(s: &str, target: &Value, offset: Option<i32>, reverse: bool) -> Result<i32> {
    let from = offset.unwrap_or(if reverse { i32::MAX } else { 0 });
    if reverse && from < 0 { return Ok(-1); }
    let from = from.max(0);
    let mut buf = [0; 4];
    let needle = if let Value::Int(code) = target {
        if let Ok(unit) = u16::try_from(*code) {
            let mut found = -1;
            for (i, c) in s.encode_utf16().enumerate() {
                let i = i as i32;
                if reverse && i > from { break; }
                if c == unit && (reverse || i >= from) {
                    found = i;
                    if !reverse { break; }
                }
            }
            return Ok(found);
        }
        let Some(ch) = char::from_u32(*code as u32) else { return Ok(-1) };
        ch.encode_utf8(&mut buf) as &str
    } else {
        target.string()?
    };
    if needle.is_empty() { return Ok(from.min(s.encode_utf16().count() as i32)); }
    let byte = if reverse {
        let end = from.saturating_add(needle.encode_utf16().count() as i32);
        s[..byte_index(s, end, false)].rfind(needle)
    } else {
        let start = byte_index(s, from, true);
        s[start..].find(needle).map(|p| p + start)
    };
    Ok(byte.map_or(-1, |i| s[..i].encode_utf16().count() as i32))
}

// Character.digit(char, radix) работает с 16-битной единицей. Для цифр
// Unicode в основной плоскости указан первый символ каждой десятки.
fn digit(c: char) -> char {
    const ZERO: &[u32] = &[
        0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66,
        0xce6, 0xd66, 0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0,
        0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40,
        0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    ];
    if c.is_ascii() { return c; }
    let code = c as u32;
    if matches!(c, 'Ａ'..='Ｚ' | 'ａ'..='ｚ') {
        return char::from_u32(code - 0xfee0).unwrap_or(c);
    }
    let n = ZERO.partition_point(|z| *z <= code);
    if n > 0 && code - ZERO[n - 1] < 10 {
        char::from(b'0' + (code - ZERO[n - 1]) as u8)
    } else { c }
}

fn parse(name: &str, s: &str, radix: i32) -> Result<Value> {
    if !(2..=36).contains(&radix) { return Err("основание системы счисления вне 2–36".into()); }
    let radix = radix as u32;
    let normalized;
    let s = if s.is_ascii() { s } else {
        normalized = s.chars().map(digit).collect::<String>();
        &normalized
    };
    match name {
        "parseInt" => i32::from_str_radix(s, radix).map(Value::Int),
        "parseLong" => i64::from_str_radix(s, radix).map(Value::Long),
        "parseUnsignedInt" => u32::from_str_radix(s, radix).map(|v| Value::Int(v as i32)),
        "parseUnsignedLong" => u64::from_str_radix(s, radix).map(|v| Value::Long(v as i64)),
        _ => return Err("неизвестный способ чтения числа".into()),
    }.map_err(|_| "неверный формат числа или переполнение".into())
}

fn number(name: &str, value: &Value, radix: i32) -> Result<Value> {
    let base = match name {
        "toBinaryString" => 2,
        "toOctalString" => 8,
        "toHexString" => 16,
        _ if (2..=36).contains(&radix) => radix as u64,
        _ => 10,
    };
    let (signed, unsigned) = match value {
        Value::Int(i) => (i64::from(*i), u64::from(*i as u32)),
        Value::Long(i) => (*i, *i as u64),
        _ => return Err("ожидается целое число".into()),
    };
    let negative = name == "toString" && signed < 0;
    let mut magnitude = if negative { signed.unsigned_abs() } else { unsigned };
    let mut digits = [0; 65];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b"0123456789abcdefghijklmnopqrstuvwxyz"[(magnitude % base) as usize];
        magnitude /= base;
        if magnitude == 0 { break; }
    }
    if negative {
        start -= 1;
        digits[start] = b'-';
    }
    Value::text(std::str::from_utf8(&digits[start..]).map_err(|_| "ошибка записи числа")?)
}

fn boolean(b: bool) -> Value { Value::Int(i32::from(b)) }

pub(super) fn apply(state: &State, k: &Member, this: &Value, args: &[Value]) -> Result<Value> {
    let name = k.name.as_ref();
    match (k.owner.as_ref(), name, args) {
        (UUID, "toString", []) => return match this {
            Value::Host(Handle::Uuid(id)) => Value::text(id.clone()),
            _ => Err("ожидается UUID".into()),
        },
        (BOOLEAN, "parseBoolean", [Value::Null]) => return Ok(boolean(false)),
        (BOOLEAN, "parseBoolean", [a]) => return Ok(boolean(a.string()?.eq_ignore_ascii_case("true"))),
        (BOOLEAN, "toString", [a]) => return Value::text(if a.int()? != 0 { "true" } else { "false" }),
        (INTEGER | LONG, _, [a, rest @ ..]) => {
            let radix = rest.first().map(Value::int).transpose()?.unwrap_or(10);
            return if name.starts_with("parse") { parse(name, a.string()?, radix) }
            else { number(name, a, radix) };
        }
        (STRING | BUILDER | SEQUENCE, _, _) => (),
        _ => return Err("неизвестная операция Java".into()),
    }
    let s = match k.owner.as_ref() {
        STRING => this.string()?,
        BUILDER if !matches!(this, Value::Ref(_)) => return Err("ожидается StringBuilder".into()),
        _ => sequence(state, this)?,
    };
    match (name, args) {
        ("toString", []) if matches!(this, Value::Str(_)) => Ok(this.clone()),
        ("toString", []) => Value::text(s),
        ("equals", [a]) => Ok(boolean(this == a)),
        ("equalsIgnoreCase", [a]) => Ok(boolean(matches!(a, Value::Str(t) if
            t.encode_utf16().count() == s.encode_utf16().count() && s.chars().map(fold).eq(t.chars().map(fold))))),
        ("compareTo", [a]) => Ok(Value::Int(compare(s, a.string()?))),
        ("startsWith", [a]) => Ok(boolean(s.starts_with(a.string()?))),
        ("startsWith", [a, Value::Int(i)]) => {
            let prefix = a.string()?;
            if *i < 0 || *i as usize > s.encode_utf16().count() { return Ok(boolean(false)); }
            let mut chars = s.encode_utf16().skip(*i as usize);
            Ok(boolean(prefix.encode_utf16().all(|c| chars.next() == Some(c))))
        }
        ("endsWith", [a]) => Ok(boolean(s.ends_with(a.string()?))),
        ("contains", [a]) => Ok(boolean(s.contains(sequence(state, a)?))),
        ("trim", []) => Value::text(s.trim_matches(|c| c <= '\u{20}')),
        ("strip", []) => Value::text(s.trim_matches(whitespace)),
        ("stripLeading", []) => Value::text(s.trim_start_matches(whitespace)),
        ("stripTrailing", []) => Value::text(s.trim_end_matches(whitespace)),
        ("isBlank", []) => Ok(boolean(s.chars().all(whitespace))),
        ("isEmpty", []) => Ok(boolean(s.is_empty())),
        ("length", []) => Ok(Value::Int(s.encode_utf16().count() as i32)),
        ("hashCode", []) => Ok(Value::Int(s.encode_utf16().fold(0i32, |h, c|
            h.wrapping_mul(31).wrapping_add(i32::from(c))))),
        ("concat", [a]) => {
            let other = a.string()?;
            if s.len() + other.len() > MAX_STRING { return Err(TOO_LONG.into()); }
            Value::text(format!("{s}{other}"))
        }
        ("toLowerCase", []) => Value::text(s.to_lowercase()),
        ("toUpperCase", []) => Value::text(s.to_uppercase()),
        ("charAt", [a]) => {
            let i = usize::try_from(a.int()?).map_err(|_| INDEX)?;
            Ok(Value::Int(i32::from(s.encode_utf16().nth(i).ok_or(INDEX)?)))
        }
        ("codePointAt", [a]) => {
            let i = usize::try_from(a.int()?).map_err(|_| INDEX)?;
            let c = char::decode_utf16(s.encode_utf16().skip(i)).next().ok_or(INDEX)?;
            Ok(Value::Int(c.map_or_else(|e| i32::from(e.unpaired_surrogate()), |c| c as i32)))
        }
        ("substring" | "subSequence", [a, rest @ ..]) => substring(s, a.int()?, rest.first().map(Value::int).transpose()?),
        ("indexOf" | "lastIndexOf", [a, rest @ ..]) => {
            let from = rest.first().map(Value::int).transpose()?;
            Ok(Value::Int(search(s, a, from, name == "lastIndexOf")?))
        }
        ("replace", [Value::Int(from), Value::Int(to)]) => from_units(s.encode_utf16().map(|u|
            if u == *from as u16 { *to as u16 } else { u })),
        ("replace", [a, b]) => replace(s, sequence(state, a)?, sequence(state, b)?),
        _ => Err("неизвестная строковая операция".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class::{Signature, Type};
    use Value::{Int, Long, Null};

    fn text(s: &str) -> Value { Value::text(s).unwrap() }

    fn call(s: &str, name: &str, args: &[Value]) -> Result<Value> {
        let k = Member { owner: STRING.into(), name: name.into(), desc: "".into() };
        apply(&State::default(), &k, &text(s), args)
    }

    #[test]
    fn contracted_methods_resolve_and_pure_calls_return_the_declared_type() {
        let data: serde_json::Value = serde_json::from_str(include_str!("../../contracts/java.json")).unwrap();
        let rows = data["methods"].as_array().unwrap();
        let sources = data["sources"].as_array().unwrap();
        assert!(!rows.is_empty());
        let mut keys = std::collections::BTreeSet::new();
        for row in rows {
            let k = Member {
                owner: row["owner"].as_str().unwrap().into(),
                name: row["name"].as_str().unwrap().into(),
                desc: row["descriptor"].as_str().unwrap().into(),
            };
            let source = row["source"].as_u64().unwrap() as usize;
            assert!(sources[source].as_str().unwrap().ends_with(&format!("/{}.html", k.owner)), "{k}");
            let mode = if row["static"].as_bool().unwrap() { Mode::Static }
                else if k.name.as_ref() == "<init>" { Mode::Special } else { Mode::Virtual };
            let wrong = if mode == Mode::Static { Mode::Virtual } else { Mode::Static };
            assert!(crate::api::resolve(&k, false, mode).is_some(), "{k}");
            assert!(crate::api::resolve(&k, false, wrong).is_none(), "{k}");
            assert!(keys.insert(k.clone()), "{k}");
            let sig = Signature::parse(&k.desc).unwrap();
            if !resolve(&k, mode) { continue; }
            assert!(!resolve(&k, Mode::Special));
            let mut state = State::default();
            let receiver = match k.owner.as_ref() {
                STRING | SEQUENCE => text("Аня"),
                BUILDER => state.allocate(Object::Buffer("Аня".into())).unwrap(),
                UUID => Value::Host(Handle::Uuid("00000000-0000-0000-0000-000000000001".into())),
                _ => Null,
            };
            let args: Vec<_> = sig.args.iter().map(|arg| match arg {
                Type::Int => Int(2),
                Type::Long => Long(2),
                Type::Float | Type::Double => panic!("нужна отдельная проба вещественного формата"),
                Type::Ref => text("11"),
                Type::Void => unreachable!(),
            }).collect();
            let value = apply(&state, &k, &receiver, &args).unwrap_or_else(|e| panic!("{k} {e}"));
            value.check(sig.result).unwrap();
        }
        let unsupported = Member {
            owner: STRING.into(), name: "replaceAll".into(),
            desc: "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;".into(),
        };
        assert!(!resolve(&unsupported, Mode::Virtual));
    }

    #[test]
    fn utf16_units_survive_as_char_values_but_not_as_malformed_strings() {
        let s = "я😀я";
        assert_eq!(call(s, "length", &[]), Ok(Int(4)));
        assert_eq!(call(s, "charAt", &[Int(1)]), Ok(Int(0xd83d)));
        assert_eq!(call(s, "charAt", &[Int(2)]), Ok(Int(0xde00)));
        assert_eq!(call(s, "codePointAt", &[Int(1)]), Ok(Int(0x1f600)));
        assert_eq!(call(s, "codePointAt", &[Int(2)]), Ok(Int(0xde00)));
        assert_eq!(call(s, "substring", &[Int(1), Int(3)]), Ok(text("😀")));
        assert_eq!(call(s, "substring", &[Int(2), Int(2)]), Ok(text("")));
        assert_eq!(call(s, "substring", &[Int(3)]), Ok(text("я")));
        assert_eq!(call(s, "startsWith", &[text("я"), Int(3)]), Ok(Int(1)));
        assert_eq!(call(s, "startsWith", &[text(""), Int(5)]), Ok(Int(0)));
        assert_eq!(call("😀", "compareTo", &[text("\u{e000}")]), Ok(Int(0xd83d - 0xe000)));
        for (begin, end) in [(-1, 0), (0, 5), (3, 1), (0, 2), (2, 4)] {
            assert!(call(s, "substring", &[Int(begin), Int(end)]).is_err());
        }
        for i in [i32::MIN, -1, 4, i32::MAX] {
            assert!(call(s, "charAt", &[Int(i)]).is_err());
            assert!(call(s, "codePointAt", &[Int(i)]).is_err());
        }
    }

    #[test]
    fn forward_and_reverse_search_agree_with_utf16_positions() {
        for s in ["", "ёж", "аааа", "😀😀я😀", "я😀ab😀я"] {
            let units: Vec<_> = s.encode_utf16().collect();
            for target in ["", "я", "😀", "😀я", "😀😀", "ab😀", "аа", "ааа", "ж"] {
                let pattern: Vec<_> = target.encode_utf16().collect();
                for offset in [i32::MIN, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, i32::MAX] {
                    let from = offset.clamp(0, units.len() as i32);
                    let positions = (0..=units.len() as i32).filter(|i| units[*i as usize..].starts_with(&pattern));
                    let first = positions.clone().find(|i| *i >= from).unwrap_or(-1);
                    let last = positions.rev().find(|i| *i <= offset).unwrap_or(-1);
                    assert_eq!(search(s, &text(target), Some(offset), false), Ok(first));
                    assert_eq!(search(s, &text(target), Some(offset), true), Ok(last));
                }
            }
        }
        assert_eq!(call("😀😀", "indexOf", &[Int(0xde00)]), Ok(Int(1)));
        assert_eq!(call("😀😀", "indexOf", &[Int(0x1f600), Int(1)]), Ok(Int(2)));
        assert_eq!(call("😀😀", "lastIndexOf", &[Int(0x1f600), Int(1)]), Ok(Int(0)));
        assert_eq!(call("😀😀", "lastIndexOf", &[Int(0xd83d)]), Ok(Int(2)));
        assert_eq!(call("😀😀", "indexOf", &[Int(0x110000)]), Ok(Int(-1)));
    }

    #[test]
    fn replacement_is_literal_non_overlapping_and_bounded() {
        assert_eq!(replace("ааа", "аа", "$1"), Ok(text("$1а")));
        assert_eq!(replace("аб", "", "."), Ok(text(".а.б.")));
        assert_eq!(replace("😀", "", ""), Ok(text("😀")));
        assert!(replace("😀", "", ".").is_err());
        assert_eq!(call("😀", "replace", &[Int(0xde00), Int(0xde01)]), Ok(text("😁")));
        assert!(call("😀", "replace", &[Int(0xd83d), Int(33)]).is_err());
        let full = "x".repeat(MAX_STRING);
        assert_eq!(replace("x", "x", &full), Ok(text(&full)));
        assert!(replace(&full, "x", &full).is_err());
        assert!(replace(&full, "", &full).is_err());
        assert!(call(&full, "replace", &[Int(120), Int(0x43f)]).is_err());
        assert!(call(&full, "concat", &[text("x")]).is_err());
        let key = Member { owner: STRING.into(), name: "replace".into(),
            desc: "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;".into() };
        assert!(cost(&State::default(), &key, &text("x"), &[text("x"), text(&full)]).unwrap() >= MAX_STRING / 16);
    }

    #[test]
    fn java_whitespace_and_simple_case_pairs() {
        let s = "\0 \u{2003}я\u{1c} ";
        assert_eq!(call(s, "trim", &[]), Ok(text("\u{2003}я")));
        assert_eq!(call(s, "strip", &[]), Ok(text("\0 \u{2003}я")));
        assert_eq!(call("\u{3000} я ", "stripLeading", &[]), Ok(text("я ")));
        assert_eq!(call(" я \u{3000}", "stripTrailing", &[]), Ok(text(" я")));
        assert_eq!(call("\u{1c}\u{2003}\t", "isBlank", &[]), Ok(Int(1)));
        for c in ["\u{85}", "\u{a0}", "\u{2007}", "\u{202f}"] {
            assert_eq!(call(c, "isBlank", &[]), Ok(Int(0)));
        }
        assert_eq!(call("ЯİΣ", "equalsIgnoreCase", &[text("яıς")]), Ok(Int(1)));
        assert_eq!(call("ß", "equalsIgnoreCase", &[text("ss")]), Ok(Int(0)));
        assert_eq!(call("", "equalsIgnoreCase", &[Null]), Ok(Int(0)));
    }

    #[test]
    fn signed_and_unsigned_round_trips_cover_both_widths() {
        for radix in 2..=36 {
            for (value, ty) in [(Int(i32::MIN), "Int"), (Int(-1), "Int"), (Int(0), "Int"),
                (Int(i32::MAX), "Int"), (Long(i64::MIN), "Long"), (Long(-1), "Long"), (Long(i64::MAX), "Long")] {
                for sign in ["", "Unsigned"] {
                    let out = number(&format!("to{sign}String"), &value, radix).unwrap();
                    let read = parse(&format!("parse{sign}{ty}"), out.string().unwrap(), radix);
                    assert_eq!(read.as_ref(), Ok(&value));
                }
            }
        }
        assert_eq!(parse("parseInt", "+١２३", 10), Ok(Int(123)));
        assert_eq!(parse("parseLong", "-Ｆf", 16), Ok(Long(-255)));
        assert_eq!(number("toString", &Int(-10), 37), Ok(text("-10")));
        assert_eq!(number("toHexString", &Int(-1), 10), Ok(text("ffffffff")));
        assert_eq!(number("toOctalString", &Long(64), 10), Ok(text("100")));
        assert_eq!(number("toBinaryString", &Long(-1), 10), Ok(text(&"1".repeat(64))));
        for s in ["", " ", "++1", "+", " 12", "12 ", "0x12", "2147483648", "-2147483649", "𝟛"] {
            assert!(parse("parseInt", s, 10).is_err());
        }
        assert!(parse("parseLong", "-9223372036854775809", 10).is_err());
        assert!(parse("parseUnsignedLong", "18446744073709551616", 10).is_err());
        assert!(parse("parseUnsignedInt", "-0", 10).is_err());
        for radix in [i32::MIN, 0, 1, 37, i32::MAX] {
            assert!(parse("parseLong", "1", radix).is_err());
        }
    }

    #[test]
    fn boolean_parsing_has_no_implicit_trim() {
        let k = Member {
            owner: BOOLEAN.into(), name: "parseBoolean".into(), desc: "(Ljava/lang/String;)Z".into(),
        };
        for (input, output) in [(Null, 0), (text("TrUe"), 1), (text(" true"), 0), (text("1"), 0)] {
            assert_eq!(apply(&State::default(), &k, &Null, &[input]), Ok(Int(output)));
        }
    }
}
