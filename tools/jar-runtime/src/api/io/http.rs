//! Поддерживаем текстовые GET и POST. Подготовка URI, клиента и запроса
//! не затрагивает сеть. Только send передаёт данные обработчику текущего мода.
use super::{MAX_STRING, Method, Object, Resource, Run, RuntimeResult, Value, access, allocate, diagnostic,
    resource, response};

const INVALID: &str = "неверные аргументы java.net.http";

// Узкий синтаксический фильтр до передачи исходной строки хосту.
// Разбор адреса, проверка разрешений, таймауты и TLS выполняются у хоста.
fn http_uri(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else { return false; };
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") { return false; }
    if rest.is_empty() || rest.starts_with(['/', '?', '#'])
        || value.contains(['\\', '<', '>', '"', '{', '}', '|', '^', '`'])
        || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    value.match_indices('%').all(|(at,_)| value.as_bytes().get(at + 1..at + 3)
        .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit)))
}

pub(super) fn apply(run: &mut Run<'_>, method: Method, this: &Value, args: &[Value]) -> RuntimeResult<Value> {
    use Method::*;
    let next = match (method, args) {
        (Uri, [Value::Str(url)]) => {
            run.charge(url.len() / 8)?;
            if !http_uri(url) { return Err("ожидается URI HTTP или HTTPS".into()); }
            Resource::Uri(url.clone())
        }
        (Client, []) => Resource::Client,
        (Builder, [uri]) => {
            let Resource::Uri(url) = resource(run.state,uri)? else { return Err(INVALID.into()); };
            Resource::Builder { url:url.clone(), post:None }
        }
        (Get, []) | (Post, [_]) => {
            let body = if let [publisher] = args {
                let Resource::Publisher(body) = resource(run.state,publisher)? else { return Err(INVALID.into()); };
                Some(body.clone())
            } else { None };
            let Object::Io(Resource::Builder { post, .. }) = run.state.get_mut(this)? else {
                return Err(INVALID.into());
            };
            *post = body;
            return Ok(this.clone());
        }
        (Build, []) => {
            let Resource::Builder { url, post } = resource(run.state,this)? else { return Err(INVALID.into()); };
            // Повторное использование Builder не меняет уже построенный запрос.
            Resource::Request { url:url.clone(), post:post.clone() }
        }
        (Publisher, [Value::Str(body)]) => Resource::Publisher(body.clone()),
        (Handler, []) => Resource::Handler,
        (Send, [request, handler]) => {
            if !matches!(resource(run.state,this)?, Resource::Client)
                || !matches!(resource(run.state,handler)?, Resource::Handler) {
                return Err(INVALID.into());
            }
            let Resource::Request { url, post } = resource(run.state,request)? else { return Err(INVALID.into()); };
            let (url, post) = (url.clone(),post.clone());
            let (verb, payload) = if let Some(text) = &post { ("POST",text.as_ref()) } else { ("GET","") };
            // Проверяем место для ответа до отправки, особенно для POST.
            run.state.check_allocation(1)?;
            let io = access(run, 8192 + (url.len() + payload.len() + MAX_STRING) / 8)?;
            let (status, body) = io.request(verb, &url, payload).map_err(diagnostic)?;
            Resource::Response(status, response(body)?)
        }
        (Status, []) => {
            let Resource::Response(status, _) = resource(run.state,this)? else { return Err(INVALID.into()); };
            return Ok(Value::Int(i32::from(*status)));
        }
        (Body, []) => {
            let Resource::Response(_, body) = resource(run.state,this)? else { return Err(INVALID.into()); };
            return Ok(Value::Str(body.clone()));
        }
        _ => return Err(INVALID.into()),
    };
    allocate(run.state, next)
}
