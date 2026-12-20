//! Только текстовые операции. Гость не получает дескрипторов ОС или путей
//! к служебным файлам. Даже две копии библиотеки работают с правами своего мода.
use std::sync::Arc;

use crate::class::Member;
use crate::runtime::{MAX_STRING, Object, Run, State, Value};
use crate::translate::Mode;
use crate::{Result as RuntimeResult, Text};

mod files;
mod http;

/// Политика и исполнение операций для одного экземпляра мода или плагина.
/// Хост проверяет каждый путь, адрес и перенаправление, ограничивает время
/// и объём ответа (до 4096 байт UTF-8). Текст ошибки попадает в журнал.
/// Обработчика по умолчанию нет.
pub trait GuestIo: Send + Sync {
    fn read_text(&self, path: &str) -> Result<String, String>;
    fn write_text(&self, path: &str, text: &str) -> Result<(), String>;
    fn exists(&self, path: &str) -> Result<bool, String>;
    fn is_directory(&self, path: &str) -> Result<bool, String>;
    fn create_dirs(&self, path: &str) -> Result<(), String>;
    fn delete(&self, path: &str) -> Result<bool, String>;
    fn request(&self, method: &str, url: &str, body: &str) -> Result<(u16, String), String>;
}

const PATH: &str = "java/nio/file/Path";
const FILES: &str = "java/nio/file/Files";
const OPEN: &str = "java/nio/file/OpenOption";
const LINK: &str = "java/nio/file/LinkOption";
const ATTR: &str = "java/nio/file/attribute/FileAttribute";
const URI: &str = "java/net/URI";
const CLIENT: &str = "java/net/http/HttpClient";
const REQUEST: &str = "java/net/http/HttpRequest";
const BUILDER: &str = "java/net/http/HttpRequest$Builder";
const PUBLISHER: &str = "java/net/http/HttpRequest$BodyPublisher";
const RESPONSE: &str = "java/net/http/HttpResponse";
const HANDLER: &str = "java/net/http/HttpResponse$BodyHandler";

// javac создаёт типизированные массивы даже при отсутствии необязательных аргументов.
pub(super) fn option_type(name: &str) -> bool { matches!(name, OPEN | LINK | ATTR) }

pub(crate) enum Resource {
    Path(Text),
    Uri(Text),
    Client,
    Builder { url: Text, post: Option<Text> },
    Request { url: Text, post: Option<Text> },
    Publisher(Text),
    Handler,
    Response(u16, Text),
}

impl Resource {
    pub(super) fn instance(&self, ty: &str) -> bool {
        match self {
            Self::Path(_) => matches!(ty, PATH | "java/lang/Comparable" | "java/lang/Iterable" | "java/nio/file/Watchable"),
            Self::Uri(_) => matches!(ty, URI | "java/lang/Comparable" | "java/io/Serializable"),
            Self::Client => ty == CLIENT,
            Self::Builder { .. } => ty == BUILDER,
            Self::Request { .. } => ty == REQUEST,
            Self::Publisher(_) => ty == PUBLISHER,
            Self::Handler => ty == HANDLER,
            Self::Response(..) => ty == RESPONSE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    PathOf, ResolveString, ResolvePath, PathString,
    Read, Write, Exists, Directory, Create, Delete, DeleteIfExists,
    Uri, Client, Builder, Get, Post, Build, Publisher, Handler, Send, Status, Body,
}

// https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/nio/file/Files.html
// https://docs.oracle.com/en/java/javase/25/docs/api/java.net.http/java/net/http/HttpClient.html
pub(super) fn resolve(key: &Member, mode: Mode) -> Option<Method> {
    use Method::*;
    use Mode::{Static, Virtual};
    Some(match (mode, key.owner.as_ref(), key.name.as_ref(), key.desc.as_ref()) {
        (Static, PATH, "of", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/nio/file/Path;") |
        (Static, "java/nio/file/Paths", "get", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/nio/file/Path;") => PathOf,
        (Virtual, PATH, "resolve", "(Ljava/lang/String;)Ljava/nio/file/Path;") => ResolveString,
        (Virtual, PATH, "resolve", "(Ljava/nio/file/Path;)Ljava/nio/file/Path;") => ResolvePath,
        (Virtual, PATH, "toString", "()Ljava/lang/String;") => PathString,
        (Static, FILES, "readString", "(Ljava/nio/file/Path;)Ljava/lang/String;") => Read,
        (Static, FILES, "writeString", "(Ljava/nio/file/Path;Ljava/lang/CharSequence;[Ljava/nio/file/OpenOption;)Ljava/nio/file/Path;") => Write,
        (Static, FILES, "exists", "(Ljava/nio/file/Path;[Ljava/nio/file/LinkOption;)Z") => Exists,
        (Static, FILES, "isDirectory", "(Ljava/nio/file/Path;[Ljava/nio/file/LinkOption;)Z") => Directory,
        (Static, FILES, "createDirectories", "(Ljava/nio/file/Path;[Ljava/nio/file/attribute/FileAttribute;)Ljava/nio/file/Path;") => Create,
        (Static, FILES, "delete", "(Ljava/nio/file/Path;)V") => Delete,
        (Static, FILES, "deleteIfExists", "(Ljava/nio/file/Path;)Z") => DeleteIfExists,
        (Static, URI, "create", "(Ljava/lang/String;)Ljava/net/URI;") => Uri,
        (Static, CLIENT, "newHttpClient", "()Ljava/net/http/HttpClient;") => Client,
        (Static, REQUEST, "newBuilder", "(Ljava/net/URI;)Ljava/net/http/HttpRequest$Builder;") => Builder,
        (Virtual, BUILDER, "GET", "()Ljava/net/http/HttpRequest$Builder;") => Get,
        (Virtual, BUILDER, "POST", "(Ljava/net/http/HttpRequest$BodyPublisher;)Ljava/net/http/HttpRequest$Builder;") => Post,
        (Virtual, BUILDER, "build", "()Ljava/net/http/HttpRequest;") => Build,
        (Static, "java/net/http/HttpRequest$BodyPublishers", "ofString", "(Ljava/lang/String;)Ljava/net/http/HttpRequest$BodyPublisher;") => Publisher,
        (Static, "java/net/http/HttpResponse$BodyHandlers", "ofString", "()Ljava/net/http/HttpResponse$BodyHandler;") => Handler,
        (Virtual, CLIENT, "send", "(Ljava/net/http/HttpRequest;Ljava/net/http/HttpResponse$BodyHandler;)Ljava/net/http/HttpResponse;") => Send,
        (Virtual, RESPONSE, "statusCode", "()I") => Status,
        (Virtual, RESPONSE, "body", "()Ljava/lang/Object;") => Body,
        _ => return None,
    })
}

fn resource<'a>(state: &'a State, value: &Value) -> RuntimeResult<&'a Resource> {
    let Object::Io(object) = state.get(value)? else { return Err("неверный объект файлового или сетевого API".into()); };
    Ok(object)
}

fn allocate(state: &mut State, object: Resource) -> RuntimeResult<Value> {
    state.allocate(Object::Io(object))
}

// Списываем стоимость до обращения к хосту, включая отказы. Подсказки
// команды, как и для планировщика, не могут запускать внешние операции.
fn access(run: &mut Run<'_>, cost: usize) -> RuntimeResult<Arc<dyn GuestIo>> {
    if run.completing { return Err("подсказкам недоступны файлы и сеть".into()); }
    run.charge(cost)?;
    run.state.io.clone().ok_or_else(|| "для этого JAR доступ к файлам и сети не разрешён".into())
}

fn diagnostic(message: String) -> String {
    if message.len() > MAX_STRING || message.chars().any(char::is_control) {
        "ошибка файловой или сетевой операции JAR".into()
    } else { message }
}

fn response(body: String) -> RuntimeResult<Text> {
    if body.len() > MAX_STRING { return Err("ответ превышает лимит строки JAR".into()); }
    Ok(body.into())
}

pub(super) fn apply(run: &mut Run<'_>, method: Method, this: &Value, args: &[Value]) -> RuntimeResult<Option<Value>> {
    use Method::*;
    match method {
        PathOf | ResolveString | ResolvePath | PathString | Read | Write | Exists | Directory | Create |
        Delete | DeleteIfExists => files::apply(run, method, this, args),
        Uri | Client | Builder | Get | Post | Build | Publisher | Handler | Send | Status | Body =>
            http::apply(run, method, this, args).map(Some),
    }
}
