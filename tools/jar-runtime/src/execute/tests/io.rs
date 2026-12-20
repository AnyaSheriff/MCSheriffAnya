//! Проверяем реальные сигнатуры и вызовы через исполнитель. Хост хранит
//! данные в памяти, не обращаясь к файлам или сети.
use std::sync::{Arc, Mutex};

use super::*;
use crate::GuestIo;
use Mode::{Static, Virtual};

const PATH: &str = "java/nio/file/Path";
const FILES: &str = "java/nio/file/Files";
const CLIENT: &str = "java/net/http/HttpClient";
const BUILDER: &str = "java/net/http/HttpRequest$Builder";
const RESPONSE: &str = "java/net/http/HttpResponse";
const URL: &str = "https://example.invalid/a%20b?q=1";

#[derive(Default)]
struct Memory {
    calls: Mutex<Vec<String>>,
    data: Mutex<Option<String>>,
}

impl Memory {
    fn mark(&self, action: &str, path: &str) {
        self.calls.lock().unwrap().push(format!("{action} {path}"));
    }
}

impl GuestIo for Memory {
    fn read_text(&self, path: &str) -> Result<String> {
        self.mark("read",path);
        self.data.lock().unwrap().clone().ok_or_else(|| "чтение запрещено хостом".into())
    }
    fn write_text(&self, path: &str, text: &str) -> Result<()> {
        self.mark("write",path);
        *self.data.lock().unwrap() = Some(text.into());
        Ok(())
    }
    fn exists(&self, path: &str) -> Result<bool> {
        self.mark("exists",path);
        Ok(self.data.lock().unwrap().is_some())
    }
    fn is_directory(&self, path: &str) -> Result<bool> {
        self.mark("directory",path);
        Ok(true)
    }
    fn create_dirs(&self, path: &str) -> Result<()> {
        self.mark("create",path);
        Ok(())
    }
    fn delete(&self, path: &str) -> Result<bool> {
        self.mark("delete",path);
        Ok(self.data.lock().unwrap().take().is_some())
    }
    fn request(&self, method: &str, url: &str, body: &str) -> Result<(u16,String)> {
        self.mark(method,url);
        let text = self.data.lock().unwrap().clone().unwrap_or_else(|| format!("{method}/{body}"));
        Ok((if method == "POST" { 201 } else { 200 },text))
    }
}

fn text(s: &str) -> Value { Value::text(s).unwrap() }

fn array(state: &mut State, ty: &str, count: usize) -> Value {
    state.allocate(Object::GuestArray { element: ty.into(), items: vec![Value::Null; count] }).unwrap()
}

fn value(run: &mut Run<'_>, call: &Call, args: Vec<Value>) -> Value {
    run.call(call, args, 0).unwrap().unwrap()
}

fn checked(calls: &[&Call]) -> Program {
    let program = program_with(calls);
    for call in calls {
        for mode in [Virtual,Static,Mode::Special] {
            assert_eq!(api::resolve(&call.member,false,mode).is_some(), mode == call.mode, "{}", call.member);
        }
        let wrong = Member { desc: "()V".into(), ..call.member.clone() };
        assert!(api::resolve(&wrong,false,call.mode).is_none());
    }
    program
}

#[test]
fn nio_paths_typed_varargs_and_deletion_use_only_this_guest() {
    let of = builtin(PATH, "of", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/nio/file/Path;", Static);
    let get = builtin("java/nio/file/Paths", "get", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/nio/file/Path;", Static);
    let resolve = builtin(PATH, "resolve", "(Ljava/lang/String;)Ljava/nio/file/Path;", Virtual);
    let resolve_path = builtin(PATH, "resolve", "(Ljava/nio/file/Path;)Ljava/nio/file/Path;", Virtual);
    let display = builtin(PATH, "toString", "()Ljava/lang/String;", Virtual);
    let create = builtin(FILES, "createDirectories", "(Ljava/nio/file/Path;[Ljava/nio/file/attribute/FileAttribute;)Ljava/nio/file/Path;", Static);
    let directory = builtin(FILES, "isDirectory", "(Ljava/nio/file/Path;[Ljava/nio/file/LinkOption;)Z", Static);
    let exists = builtin(FILES, "exists", "(Ljava/nio/file/Path;[Ljava/nio/file/LinkOption;)Z", Static);
    let read = builtin(FILES, "readString", "(Ljava/nio/file/Path;)Ljava/lang/String;", Static);
    let write = builtin(FILES, "writeString", "(Ljava/nio/file/Path;Ljava/lang/CharSequence;[Ljava/nio/file/OpenOption;)Ljava/nio/file/Path;", Static);
    let delete = builtin(FILES, "delete", "(Ljava/nio/file/Path;)V", Static);
    let remove = builtin(FILES, "deleteIfExists", "(Ljava/nio/file/Path;)Z", Static);
    let program = checked(&[&of,&get,&resolve,&resolve_path,&display,&create,&directory,&exists,&read,&write,&delete,&remove]);
    let host = Arc::new(Memory::default());
    let mut state = State::default();
    let mut run = test_run(&program, &mut state);
    let parts = run.state.allocate(Object::StringArray(vec![text(""), text("scores")])).unwrap();
    let no_parts = run.state.allocate(Object::StringArray(vec![])).unwrap();
    let dir = value(&mut run,&of,vec![text("data"),parts]);
    let basename = value(&mut run,&get,vec![text("тест.txt"),no_parts]);
    let file = value(&mut run,&resolve_path,vec![dir.clone(),basename]);
    let other = value(&mut run,&resolve,vec![dir.clone(),text("тест.txt")]);
    let dir_name = std::path::Path::new("data").join("scores");
    let name = dir_name.join("тест.txt");
    for path in [&file,&other] {
        assert_eq!(value(&mut run,&display,vec![path.clone()]), text(name.to_str().unwrap()));
    }
    let links = array(run.state,"java/nio/file/LinkOption",0);
    let attrs = array(run.state,"java/nio/file/attribute/FileAttribute",0);
    let open = array(run.state,"java/nio/file/OpenOption",0);
    for ty in ["java/nio/file/OpenOption","java/nio/file/LinkOption","java/nio/file/attribute/FileAttribute"] {
        assert!(api::guest_component(&program,ty));
    }
    assert!(run.call(&read,vec![file.clone()],0).is_err());
    run.state.io = Some(host.clone());
    let options = array(run.state,"java/nio/file/OpenOption",1);
    for invalid in [Value::Null, links.clone(), options] {
        assert!(run.call(&write,vec![file.clone(),text("x"),invalid],0).is_err());
    }
    assert!(run.call(&exists,vec![text("fake"),links.clone()],0).is_err());
    assert!(run.call(&create,vec![dir.clone(),open.clone()],0).is_err());
    assert!(host.calls.lock().unwrap().is_empty());
    assert_eq!(value(&mut run,&create,vec![dir.clone(),attrs]),dir);
    assert_eq!(value(&mut run,&directory,vec![dir.clone(),links.clone()]),Value::Int(1));
    let message = "строка\n🦀";
    let buffer = run.state.allocate(Object::Buffer(message.into())).unwrap();
    assert_eq!(value(&mut run,&write,vec![file.clone(),buffer,open.clone()]),file);
    assert_eq!(value(&mut run,&exists,vec![file.clone(),links]),Value::Int(1));
    assert_eq!(value(&mut run,&read,vec![file.clone()]),text(message));
    assert_eq!(run.call(&delete,vec![file.clone()],0).unwrap(),None);
    assert_eq!(value(&mut run,&remove,vec![file.clone()]),Value::Int(0));
    assert!(run.call(&delete,vec![file.clone()],0).is_err());
    assert!(run.call(&read,vec![file.clone()],0).unwrap_err().contains("чтение запрещено хостом"));
    value(&mut run,&write,vec![file.clone(),text("x"),open]);
    assert_eq!(value(&mut run,&remove,vec![file]),Value::Int(1));
    let dir = dir_name.display();
    let file = name.display();
    assert_eq!(*host.calls.lock().unwrap(), [
        format!("create {dir}"), format!("directory {dir}"), format!("write {file}"),
        format!("exists {file}"), format!("read {file}"), format!("delete {file}"),
        format!("delete {file}"), format!("delete {file}"), format!("read {file}"),
        format!("write {file}"), format!("delete {file}"),
    ]);
}

#[test]
fn http_send_is_opt_in_and_each_build_freezes_method_and_body() {
    let uri = builtin("java/net/URI", "create", "(Ljava/lang/String;)Ljava/net/URI;", Static);
    let client = builtin(CLIENT, "newHttpClient", "()Ljava/net/http/HttpClient;", Static);
    let builder = builtin("java/net/http/HttpRequest", "newBuilder", "(Ljava/net/URI;)Ljava/net/http/HttpRequest$Builder;", Static);
    let get = builtin(BUILDER, "GET", "()Ljava/net/http/HttpRequest$Builder;", Virtual);
    let post = builtin(BUILDER, "POST", "(Ljava/net/http/HttpRequest$BodyPublisher;)Ljava/net/http/HttpRequest$Builder;", Virtual);
    let build = builtin(BUILDER, "build", "()Ljava/net/http/HttpRequest;", Virtual);
    let publisher = builtin("java/net/http/HttpRequest$BodyPublishers", "ofString", "(Ljava/lang/String;)Ljava/net/http/HttpRequest$BodyPublisher;", Static);
    let handler = builtin("java/net/http/HttpResponse$BodyHandlers", "ofString", "()Ljava/net/http/HttpResponse$BodyHandler;", Static);
    let send = builtin(CLIENT, "send", "(Ljava/net/http/HttpRequest;Ljava/net/http/HttpResponse$BodyHandler;)Ljava/net/http/HttpResponse;", Virtual);
    let status = builtin(RESPONSE, "statusCode", "()I", Virtual);
    let body = builtin(RESPONSE, "body", "()Ljava/lang/Object;", Virtual);
    let program = checked(&[&uri,&client,&builder,&get,&post,&build,&publisher,&handler,&send,&status,&body]);
    let mut state = State::default();
    let mut run = test_run(&program, &mut state);
    let host = Arc::new(Memory::default());
    for bad in ["file:///tmp/x", "http://", "https:///data", "https://x/%", "http://x/\r\n"] {
        assert!(run.call(&uri,vec![text(bad)],0).is_err());
    }
    let endpoint = value(&mut run,&uri,vec![text(URL)]);
    let client = value(&mut run,&client,vec![]);
    let builder = value(&mut run,&builder,vec![endpoint]);
    let handler = value(&mut run,&handler,vec![]);
    let original = value(&mut run,&build,vec![builder.clone()]);
    let publisher = value(&mut run,&publisher,vec![text("данные")]);
    let alias = value(&mut run,&post,vec![builder.clone(),publisher]);
    assert_eq!(alias,builder);
    let posted = value(&mut run,&build,vec![alias]);
    assert_eq!(value(&mut run,&get,vec![builder.clone()]),builder);
    let reset = value(&mut run,&build,vec![builder.clone()]);
    let get_args = vec![client.clone(),original,handler.clone()];
    let post_args = vec![client.clone(),posted,handler.clone()];
    assert!(run.call(&send,get_args.clone(),0).is_err());
    run.state.io = Some(host.clone());
    assert!(run.call(&send,vec![client.clone(),builder.clone(),handler.clone()],0).is_err());
    assert!(run.call(&send,vec![client.clone(),reset.clone(),builder],0).is_err());
    assert!(run.call(&send,vec![handler.clone(),reset.clone(),handler.clone()],0).is_err());
    run.completing = true;
    assert!(run.call(&send,post_args.clone(),0).is_err());
    run.completing = false;
    assert!(host.calls.lock().unwrap().is_empty());
    for (args, code, message) in [(get_args.clone(),200,"GET/"), (post_args.clone(),201,"POST/данные"),
                                 (vec![client,reset,handler],200,"GET/")] {
        let reply = value(&mut run,&send,args);
        assert!(api::instance(&run,&reply,RESPONSE).unwrap());
        assert_eq!(value(&mut run,&status,vec![reply.clone()]),Value::Int(code));
        let content = value(&mut run,&body,vec![reply]);
        assert!(api::instance(&run,&content,"java/lang/String").unwrap());
        assert_eq!(content,text(message));
    }
    assert_eq!(*host.calls.lock().unwrap(),[format!("GET {URL}"),format!("POST {URL}"),format!("GET {URL}")]);
    *host.data.lock().unwrap() = Some("x".repeat(MAX_STRING+1));
    assert!(run.call(&send,get_args,0).unwrap_err().contains("лимит строки"));
    run.fuel = 100;
    assert!(run.call(&send,post_args.clone(),0).is_err());
    run.fuel = 50_000;
    while run.state.allocate(Object::Buffer(String::new())).is_ok() {}
    assert!(run.call(&send,post_args,0).is_err());
    assert_eq!(host.calls.lock().unwrap().len(),4);
}

#[test]
fn path_length_fuel_and_host_response_bounds_apply_before_guest_use() {
    let of = builtin(PATH, "of", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/nio/file/Path;", Static);
    let read = builtin(FILES, "readString", "(Ljava/nio/file/Path;)Ljava/lang/String;", Static);
    let delete = builtin(FILES, "delete", "(Ljava/nio/file/Path;)V", Static);
    let program = checked(&[&of,&read,&delete]);
    let host = Arc::new(Memory::default());
    let mut state = State::default();
    let mut run = test_run(&program, &mut state);
    run.state.io = Some(host.clone());
    let empty = run.state.allocate(Object::StringArray(vec![])).unwrap();
    let part = run.state.allocate(Object::StringArray(vec![text("x")])).unwrap();
    assert!(run.call(&of,vec![text(&"x".repeat(MAX_STRING)),part],0).is_err());
    assert!(run.call(&of,vec![text("a\0b"),empty.clone()],0).is_err());
    let file = value(&mut run,&of,vec![text("file"),empty]);
    *host.data.lock().unwrap() = Some("ф".repeat(MAX_STRING/2 + 1));
    assert!(run.call(&read,vec![file.clone()],0).unwrap_err().contains("лимит строки"));
    run.fuel = 100;
    assert!(run.call(&delete,vec![file],0).is_err());
    assert_eq!(*host.calls.lock().unwrap(),["read file"]);
}
