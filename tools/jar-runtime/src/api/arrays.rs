//! Java SE 25, System.arraycopy, члены массивов (JLS §10.7), Arrays и String.
//! Работа ограничена теми же размерами и бюджетом, что и newarray.
use std::ops::Range;

use crate::Result;
use crate::arrays::{MAX_LENGTH, OUT_OF_BOUNDS, Primitive, PrimitiveArray, WRONG_COMPONENT};
use crate::class::Member;
use crate::runtime::{Object, Program, Run, State, Value};
use crate::translate::Mode;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Method {
    ArrayCopy, Clone, ToChars, GetChars, StringOf,
    Fill(Primitive), Equal(Primitive), Hash(Primitive), Copy(Primitive),
}

fn primitive(tag: u8) -> Option<Primitive> {
    use Primitive::*;
    Some(match tag {
        b'B' => Byte, b'Z' => Boolean, b'C' => Char, b'S' => Short,
        b'I' => Int, b'J' => Long, _ => return None,
    })
}

// Владелец clone определяется типом переменной. У String[] это может
// быть, например, CharSequence[]. Для самого Object этот вызов недоступен.
pub(super) fn supported_type(ty: &str) -> bool {
    ty.starts_with('[') && (super::string_array_type(ty)
        || matches!(ty.as_bytes(), [b'[', tag] if primitive(*tag).is_some()))
}

pub(super) fn resolve(key: &Member, mode: Mode) -> Option<Method> {
    use Method::*;
    use Mode::{Static, Virtual};
    Some(match (mode, key.owner.as_ref(), key.name.as_ref(), key.desc.as_ref()) {
        (Static, "java/lang/System", "arraycopy", "(Ljava/lang/Object;ILjava/lang/Object;II)V") => ArrayCopy,
        (Virtual, a, "clone", "()Ljava/lang/Object;") if supported_type(a) => Clone,
        (Virtual, "java/lang/String", "toCharArray", "()[C") => ToChars,
        (Virtual, "java/lang/String", "getChars", "(II[CI)V") => GetChars,
        (Static, "java/lang/String", "valueOf"|"copyValueOf", "([C)Ljava/lang/String;"|"([CII)Ljava/lang/String;") => StringOf,
        (Static, "java/util/Arrays", name, desc) => {
            let [b'(', b'[', t, tail @ ..] = desc.as_bytes() else { return None };
            let kind = primitive(*t)?;
            match (name, tail) {
                ("fill", [v, b')', b'V'] | [b'I', b'I', v, b')', b'V']) if v == t => Fill(kind),
                ("equals", [b'[', v, b')', b'Z']) if v == t => Equal(kind),
                ("hashCode", b")I") => Hash(kind),
                ("copyOf", [b'I', b')', b'[', v]) if v == t => Copy(kind),
                ("copyOfRange", [b'I', b'I', b')', b'[', v]) if v == t => Copy(kind),
                _ => return None,
            }
        }
        _ => return None,
    })
}

fn index(v: &Value) -> Result<usize> {
    usize::try_from(v.int()?).map_err(|_| OUT_OF_BOUNDS.into())
}

fn range(at: usize, n: usize, len: usize) -> Result<Range<usize>> {
    let end = at.checked_add(n).filter(|&x| x <= len).ok_or(OUT_OF_BOUNDS)?;
    Ok(at..end)
}

fn elements<'a>(state: &'a State, array: &Value, kind: Primitive) -> Result<&'a [i64]> {
    match state.get(array)? {
        Object::PrimitiveArray(a) if a.kind == kind => Ok(&a.data),
        _ => Err(WRONG_COMPONENT.into()),
    }
}

fn elements_mut<'a>(state: &'a mut State, array: &Value, kind: Primitive) -> Result<&'a mut [i64]> {
    match state.get_mut(array)? {
        Object::PrimitiveArray(a) if a.kind == kind => Ok(&mut a.data),
        _ => Err(WRONG_COMPONENT.into()),
    }
}

// Здесь известен полный набор классов мода и его библиотек. Чужое имя
// в дескрипторе не должно само по себе разрешать вызов clone.
pub(crate) fn guest_clone(program: &Program, key: &Member, mode: Mode) -> Option<super::Builtin> {
    let element = crate::arrays::component(&key.owner)?;
    (mode == Mode::Virtual && key.name.as_ref() == "clone" && key.desc.as_ref() == "()Ljava/lang/Object;"
        && super::guest_component(program,element))
        .then_some(super::Builtin::Arrays(Method::Clone))
}

// JVMS §6.5, aastore. Один и тот же контроль присваивания для прямой
// записи и System.arraycopy. Тип переменной не меняет тип массива.
pub(crate) fn array_access(run: &mut Run<'_>, id: &Value, at: usize, write: Option<Value>) -> Result<Option<Value>> {
    let array = run.state.get(id)?;
    let (Object::Array(items) | Object::StringArray(items) | Object::GuestArray { items, .. }) = array else {
        return Err(WRONG_COMPONENT.into());
    };
    let slot = items.get(at).ok_or(OUT_OF_BOUNDS)?;
    let Some(value) = write else { return Ok(Some(slot.clone())); };
    value.check(crate::class::Type::Ref)?;
    match array {
        Object::StringArray(_) if !matches!(value, Value::Str(_) | Value::Null) =>
            return Err(WRONG_COMPONENT.into()),
        // Константы EnvType представлены встроенными объектами, а не ссылками на кучу мода.
        Object::GuestArray { element, .. } if element.as_ref() == "net/fabricmc/api/EnvType" => {
            use crate::runtime::Handle;
            if !matches!(value, Value::Null | Value::Host(Handle::Dedicated | Handle::ClientEnvironment)) {
                return Err(WRONG_COMPONENT.into());
            }
        }
        Object::GuestArray { element, .. } if value != Value::Null
            && (!matches!(value, Value::Ref(_)) || !super::instance(run, &value, element)?) =>
                return Err(WRONG_COMPONENT.into()),
        _ => (),
    }
    let (Object::Array(items) | Object::StringArray(items) | Object::GuestArray { items, .. }) =
        run.state.get_mut(id)? else { return Err(WRONG_COMPONENT.into()); };
    items[at] = value;
    Ok(None)
}

fn clone_array(run: &mut Run<'_>, this: &Value, class: &str) -> Result<Value> {
    if !super::instance(run, this, class)? { return Err(WRONG_COMPONENT.into()); }
    let len = run.state.get(this)?.array_len()?;
    run.charge(len)?;
    run.state.check_capacity(len)?;
    let copy = match run.state.get(this)? {
        Object::PrimitiveArray(a) => Object::PrimitiveArray(a.clone()),
        Object::Array(a) => Object::Array(a.clone()),
        Object::StringArray(a) => Object::StringArray(a.clone()),
        Object::GuestArray { element, items } =>
            Object::GuestArray { element: element.clone(), items: items.clone() },
        _ => return Err(WRONG_COMPONENT.into()),
    };
    run.state.allocate(copy)
}

// Оба диапазона проверяем целиком до записи. Для ссылок System.arraycopy
// оставляет уже скопированную часть перед первым несовместимым элементом.
// Снимок нужен и при сдвиге в том же массиве.
fn arraycopy(run: &mut Run<'_>, args: &[Value]) -> Result<()> {
    let [source, from, dest, to, count] = args else { return Err(WRONG_COMPONENT.into()) };
    let n = index(count)?;
    let src = range(index(from)?, n, run.state.get(source)?.array_len()?)?;
    let dst = range(index(to)?, n, run.state.get(dest)?.array_len()?)?;
    run.charge(n)?;
    match run.state.get(source)? {
        Object::PrimitiveArray(a) => {
            let kind = a.kind;
            if source == dest {
                elements_mut(run.state, dest, kind)?.copy_within(src, dst.start);
            } else {
                let snapshot = a.data[src].to_vec();
                elements_mut(run.state, dest, kind)?[dst].copy_from_slice(&snapshot);
            }
        }
        Object::Array(a) | Object::StringArray(a) | Object::GuestArray { items: a, .. } => {
            let snapshot = a[src].to_vec();
            match run.state.get_mut(dest)? {
                Object::Array(items) => items[dst].clone_from_slice(&snapshot),
                Object::StringArray(_) | Object::GuestArray { .. } => {
                    for (at, value) in dst.zip(snapshot) {
                        array_access(run, dest, at, Some(value))?;
                    }
                }
                _ => return Err(WRONG_COMPONENT.into()),
            }
        }
        _ => return Err(WRONG_COMPONENT.into()),
    }
    Ok(())
}

fn chars(run: &mut Run<'_>, this: &Value, args: &[Value]) -> Result<Option<Value>> {
    let s = this.string()?;
    run.charge(s.len())?;
    let size = s.encode_utf16().count();
    let (begin, output) = match args {
        [] => {
            let mut a = PrimitiveArray::new(Primitive::Char, size)?;
            for (dst, c) in a.data.iter_mut().zip(s.encode_utf16()) { *dst = i64::from(c); }
            return run.state.allocate(Object::PrimitiveArray(a)).map(Some);
        }
        [start, end, dest, at] => {
            let begin = index(start)?;
            let finish = index(end)?;
            if begin > finish || finish > size { return Err(OUT_OF_BOUNDS.into()); }
            let dest = elements_mut(run.state, dest, Primitive::Char)?;
            let copy = range(index(at)?, finish - begin, dest.len())?;
            (begin, &mut dest[copy])
        }
        _ => return Err(WRONG_COMPONENT.into()),
    };
    for (dst, c) in output.iter_mut().zip(s.encode_utf16().skip(begin)) { *dst = i64::from(c); }
    Ok(None)
}

fn subarray(run: &mut Run<'_>, source: &Value, kind: Primitive, bounds: &[Value]) -> Result<Value> {
    let (from, to) = match bounds {
        [size] => (0, index(size)?),
        [start, end] => (index(start)?, index(end)?),
        _ => return Err(WRONG_COMPONENT.into()),
    };
    let len = to.checked_sub(from).filter(|&n| n <= MAX_LENGTH).ok_or(OUT_OF_BOUNDS)?;
    run.charge(len)?;
    run.state.check_capacity(len)?;
    let data = elements(run.state, source, kind)?;
    let input = data.get(from..to.min(data.len())).ok_or(OUT_OF_BOUNDS)?;
    let mut result = PrimitiveArray::new(kind, len)?;
    result.data[..input.len()].copy_from_slice(input);
    run.state.allocate(Object::PrimitiveArray(result))
}

// Arrays.hashCode определяется через хеши упакованных элементов в порядке списка.
fn hash_code(kind: Primitive, data: &[i64]) -> i32 {
    data.iter().fold(1i32, |hash, &v| {
        let term = match kind {
            Primitive::Long => (v ^ (v >> 32)) as i32,
            Primitive::Boolean => if v != 0 { 1231 } else { 1237 },
            _ => v as i32,
        };
        hash.wrapping_mul(31).wrapping_add(term)
    })
}

pub(super) fn invoke(run: &mut Run<'_>, key: &Member, op: Method, this: &Value, args: &[Value]) -> Result<Option<Value>> {
    use Method::*;
    Ok(Some(match (op, args) {
        (ArrayCopy, _) => { arraycopy(run, args)?; return Ok(None); }
        (Clone, []) => clone_array(run, this, &key.owner)?,
        (ToChars|GetChars, _) => return chars(run, this, args),
        (StringOf, [array, bounds @ ..]) => {
            let size = elements(run.state, array, Primitive::Char)?.len();
            let slice = match bounds {
                [] => 0..size,
                [at, n] => range(index(at)?, index(n)?, size)?,
                _ => return Err(WRONG_COMPONENT.into()),
            };
            run.charge(slice.len())?;
            let units = &elements(run.state, array, Primitive::Char)?[slice];
            let out: std::result::Result<String, _> = char::decode_utf16(units.iter().map(|&v| v as u16)).collect();
            Value::text(out.map_err(|_| "непарный суррогат в результате")?)?
        }
        (Fill(kind), [array, bounds @ .., value]) => {
            let v = kind.narrow(value)?;
            let len = elements(run.state, array, kind)?.len();
            let slice = match bounds {
                [] => 0..len,
                [from, to] => index(from)?..index(to)?,
                _ => return Err(WRONG_COMPONENT.into()),
            };
            if slice.start > slice.end || slice.end > len { return Err(OUT_OF_BOUNDS.into()); }
            run.charge(slice.len())?;
            elements_mut(run.state, array, kind)?[slice].fill(v);
            return Ok(None);
        }
        (Equal(kind), [a, b]) => {
            let len = |v: &Value| if *v == Value::Null { Ok(0) } else { elements(run.state, v, kind).map(<[i64]>::len) };
            run.charge(len(a)?.min(len(b)?))?;
            let equal = if *a == Value::Null || *b == Value::Null { a == b }
                else { elements(run.state, a, kind)? == elements(run.state, b, kind)? };
            Value::Int(i32::from(equal))
        }
        (Hash(_), [Value::Null]) => Value::Int(0),
        (Hash(kind), [array]) => {
            run.charge(elements(run.state, array, kind)?.len())?;
            Value::Int(hash_code(kind, elements(run.state, array, kind)?))
        }
        (Copy(kind), [array, bounds @ ..]) => subarray(run, array, kind, bounds)?,
        _ => return Err(WRONG_COMPONENT.into()),
    }))
}
