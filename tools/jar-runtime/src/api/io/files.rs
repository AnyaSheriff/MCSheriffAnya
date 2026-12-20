//! Только лексические операции Path. Разрешение ссылок и проверка прав
//! остаются у хоста, в том числе для абсолютных путей и компонентов "..".
use std::path::{MAIN_SEPARATOR, Path, is_separator};

use super::{ATTR, LINK, MAX_STRING, Method, OPEN, Object, Resource, Run, RuntimeResult, State, Text,
    Value, access, allocate, diagnostic, resource, response};

const INVALID: &str = "неверные аргументы java.nio.file";
const LONG: &str = "слишком длинный путь JAR";

fn native(text: &str) -> RuntimeResult<Text> {
    if text.len() > MAX_STRING { return Err(LONG.into()); }
    if text.contains('\0') { return Err("недопустимый нулевой символ в пути".into()); }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_separator(c) {
            if !out.ends_with(MAIN_SEPARATOR) || (cfg!(windows) && out.len() == 1) {
                out.push(MAIN_SEPARATOR);
            }
        } else {
            out.push(c);
        }
    }
    let drive_root = cfg!(windows) && out.len() == 3 && out.as_bytes()[1] == b':';
    if out.len() > 1 && out.ends_with(MAIN_SEPARATOR) && !drive_root { out.pop(); }
    Ok(out.into())
}

fn path(state: &State, value: &Value) -> RuntimeResult<Text> {
    let Resource::Path(name) = resource(state, value)? else { return Err(INVALID.into()); };
    Ok(name.clone())
}

// У Path.of(first, more) аргументы соединяются разделителем, а у resolve
// абсолютный путь заменяет исходный. Никакого обращения к рабочему каталогу.
fn join(first: &str, more: &[Value]) -> RuntimeResult<Text> {
    let mut text = first.to_owned();
    for piece in more {
        let part = piece.string()?;
        if part.is_empty() { continue; }
        if !text.is_empty() { text.push(MAIN_SEPARATOR); }
        if text.len() + part.len() > MAX_STRING { return Err(LONG.into()); }
        text.push_str(part);
    }
    native(&text)
}

fn empty(state: &State, value: &Value, ty: &str) -> RuntimeResult<()> {
    match state.get(value)? {
        Object::GuestArray { element, items } if element.as_ref() == ty && items.is_empty() => Ok(()),
        _ => Err(format!("ожидается пустой массив {ty}")),
    }
}

pub(super) fn apply(run: &mut Run<'_>, method: Method, this: &Value, args: &[Value]) -> RuntimeResult<Option<Value>> {
    use Method::*;
    let result = match (method,args) {
        (PathOf, [Value::Str(first), more]) => {
            let Object::StringArray(parts) = run.state.get(more)? else { return Err(INVALID.into()); };
            let name = join(first, parts)?;
            run.charge(parts.len() + name.len() / 8)?;
            allocate(run.state, Resource::Path(name))?
        }
        (ResolveString | ResolvePath, [arg]) => {
            let base = path(run.state, this)?;
            let child = if method == ResolveString { native(arg.string()?)? } else { path(run.state,arg)? };
            run.charge((base.len() + child.len()) / 8)?;
            if child.is_empty() { return Ok(Some(this.clone())); }
            if method == ResolvePath && (base.is_empty() || Path::new(&*child).is_absolute()) {
                return Ok(Some(arg.clone()));
            }
            let joined = Path::new(&*base).join(&*child);
            let name = native(joined.to_str().ok_or(INVALID)?)?;
            allocate(run.state, Resource::Path(name))?
        }
        (PathString, []) => Value::Str(path(run.state, this)?),
        (Read, [p]) => {
            let name = path(run.state,p)?;
            let io = access(run, 1024 + (name.len() + MAX_STRING) / 8)?;
            Value::Str(response(io.read_text(&name).map_err(diagnostic)?)?)
        }
        (Write, [p, text, options]) => {
            empty(run.state, options, OPEN)?;
            let name = path(run.state,p)?;
            let content = crate::api::strings::sequence(run.state,text)?.to_owned();
            let io = access(run, 1024 + (name.len() + content.len()) / 8)?;
            io.write_text(&name, &content).map_err(diagnostic)?;
            p.clone()
        }
        (Exists | Directory, [p, options]) => {
            empty(run.state, options, LINK)?;
            let name = path(run.state,p)?;
            let io = access(run, 1024 + name.len() / 8)?;
            let present = if method == Exists { io.exists(&name) } else { io.is_directory(&name) };
            Value::Int(i32::from(present.map_err(diagnostic)?))
        }
        (Create, [p, attrs]) => {
            empty(run.state, attrs, ATTR)?;
            let name = path(run.state,p)?;
            let io = access(run, 1024 + name.len() / 8)?;
            io.create_dirs(&name).map_err(diagnostic)?;
            p.clone()
        }
        (Delete | DeleteIfExists, [p]) => {
            let name = path(run.state,p)?;
            let io = access(run, 1024 + name.len() / 8)?;
            let deleted = io.delete(&name).map_err(diagnostic)?;
            if method == Delete {
                if !deleted { return Err("Files.delete не нашёл указанный путь".into()); }
                return Ok(None);
            }
            Value::Int(i32::from(deleted))
        }
        _ => return Err(INVALID.into()),
    };
    Ok(Some(result))
}
