//! Доверенный Bukkit работает в процессе, который уже запустил server.jar.
//! В этом режиме Java имеет права владельца сервера. Это не песочница.
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use aws_lc_rs::digest;
use mcsa_jar::{Action, Actor, ActorKind, BukkitEvent, BukkitManifest, Output, Priority};

use super::{Host, PLUGINS_DIR, PlayerView};
use crate::plugins::api::PluginCtx;

mod calls;
mod chat;
mod wire;

const TIMEOUT: Duration = Duration::from_secs(3);
const BAD: &str = "неверный результат обработчика JVM";
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

const EVENTS: [&str; 8] = ["join", "quit", "chat", "break", "world", "async_chat", "sync_chat", "pre_command"];

#[derive(Default)]
struct Listeners([u8; EVENTS.len()]);

impl Listeners {
    fn index(kind: &str) -> Option<usize> {
        EVENTS.iter().position(|k| *k == kind)
    }

    fn parse(reply: &[String]) -> Result<Self, String> {
        let mut result = Self::default();
        for subscription in reply {
            let (kind, priority) = subscription.split_once(':').ok_or(BAD)?;
            let index = Self::index(kind).ok_or(BAD)?;
            let priority: usize = priority.parse().map_err(|_| BAD)?;
            if priority >= Priority::ALL.len() { return Err(BAD.into()); }
            result.0[index] |= 1 << priority;
        }
        Ok(result)
    }

    fn any(&self, kind: &str) -> bool {
        Self::index(kind).is_some_and(|i| self.0[i] != 0)
    }

    fn observes(&self, kind: &str, priority: Priority) -> bool {
        Self::index(kind).is_some_and(|i| self.0[i] & (1 << priority as usize) != 0)
    }
}

pub(in crate::plugins) struct Jvm {
    pub manifest: BukkitManifest,
    ctx: PluginCtx,
    wire: wire::Wire,
    listeners: Listeners,
    stopping: bool,
}

impl Drop for Jvm {
    fn drop(&mut self) {
        // Новый экземпляр при reload уже мог показать своё меню. Не снимаем его.
        crate::presentation::release(&self.ctx.shared, &self.ctx.name);
        Host::release_instance(&self.ctx.shared, &self.ctx.name);
    }
}

impl Jvm {
    pub fn load(host: &Host, file: &str, bytes: &[u8], manifest: BukkitManifest) -> Result<(Box<Self>, Output), String> {
        let wire = wire::Wire::connect()?;
        let owner = format!("jvm@{}/{}", NEXT_OWNER.fetch_add(1, Ordering::Relaxed), manifest.info.name);
        let mut ctx = host.plugin_context(owner, host.root.join(PLUGINS_DIR).join(&manifest.display_name),
            false, Default::default(), crate::plugins::network::Access::new(&[], &[]).with_full_network(true),
            super::super::PLUGIN_LIMITS)?;
        ctx.tick = host.shared_tick();

        let mut request = vec!["MCSA-JVM-1".into(), file.to_owned(), hex(digest::digest(&digest::SHA256, bytes).as_ref()),
            "enable".into(), manifest.display_name.clone(), manifest.info.version.clone(), manifest.main.clone(),
            manifest.description.clone().unwrap_or_default()];
        for command in &manifest.commands {
            request.extend([command.name.clone(), command.primary().to_owned(), command.description.clone(),
                command.usage.clone(), command.level.to_string(), command.permission().unwrap_or_default().into()]);
        }
        let mut plugin = Box::new(Self { manifest, ctx, wire, listeners: Listeners::default(), stopping: false });
        let mut out = Output::default();
        let reply = plugin.exchange(&request, &mut out, None, Duration::from_secs(15))?;
        plugin.listeners = Listeners::parse(&reply)?;
        Ok((plugin, out))
    }

    fn exchange(&mut self, request: &[String], out: &mut Output, actor: Option<&Actor>,
                timeout: Duration) -> Result<Vec<String>, String> {
        let complete = request[0] == "complete";
        let reply = !complete && actor.is_some_and(|a| !matches!(a.kind, ActorKind::Player(_)));
        let mut api = calls::Calls {
            ctx: &mut self.ctx, actions: &mut out.actions, commands: &self.manifest.commands, reply,
        };
        self.wire.exchange(request, timeout, |op, args| {
            // /execute as сохраняет права источника, но не меняет их для остальных игроков.
            if let (Some(sender), Some(uuid)) = (actor, args.first())
                && matches!(&sender.kind, ActorKind::Player(id) if id == uuid) {
                match (op, args) {
                    (10, [_]) => return Ok(vec![sender.level.to_string()]),
                    // Ответ /execute as принадлежит источнику команды. Обычный
                    // sendMessage другому игроку по-прежнему адресуется по UUID.
                    (2, [_, text]) if !text.contains('\0') => {
                        api.actions.push(Action::Reply(text.clone()));
                        return Ok(vec![calls::bit(true)]);
                    }
                    _ => {}
                }
            }
            // Подсказка не должна запускать задачу или менять мир. Сообщения
            // попадают во временный Output, который complete не применяет.
            if complete && !completion_allowed(op) {
                return Err("нельзя менять состояние игры из подсказки JVM".into());
            }
            if op == 65000 {
                // Регистрация и снятие слушателей возможны и после onEnable.
                self.listeners = Listeners::parse(args)?;
                return Ok(Vec::new());
            }
            if let (65001, [name, op, assigned]) = (op, args) {
                let level = if parse_bit(op)? { 4 } else { 0 };
                return Ok(vec![calls::bit(self.manifest.has_permission(name, level, parse_bit(assigned)?))]);
            }
            api.call(op, args)
        })
    }

    pub fn snapshot(&mut self, now: u64) { self.ctx.tick = now; }

    pub fn begin_stopping(&mut self) {
        self.stopping = true;
        self.ctx.tasks.clear();
    }

    pub fn disable(&mut self) -> Result<Output, String> {
        // При unload и остановке нет внешнего call_jar. Если onDisable запросит
        // незагруженный чанк, populate не должен ждать свой же поток плагинов.
        let _inside = super::InsideGuard::enter();
        self.begin_stopping();
        let mut out = Output::default();
        if !self.exchange(&["disable".into()], &mut out, None, TIMEOUT)?.is_empty() { return Err(BAD.into()); }
        Ok(out)
    }

    pub fn due(&self, now: u64) -> bool {
        !self.stopping && self.ctx.tasks.iter().any(|t| t.due <= now)
    }

    pub fn tasks(&mut self, now: u64) -> Result<Output, String> {
        let end = Instant::now() + TIMEOUT;
        let mut out = Output::default();
        for key in self.ctx.due_tasks(now) {
            let remaining = end.checked_duration_since(Instant::now()).ok_or("время задач JVM вышло")?;
            if !self.exchange(&["task".into(), key.to_string()], &mut out, None, remaining)?.is_empty() {
                return Err(BAD.into());
            }
        }
        Ok(out)
    }

    fn request(kind: &str, actor: &Actor, name: &str, args: &[String]) -> Vec<String> {
        let (sender, uuid) = match &actor.kind {
            ActorKind::Player(id) => ("0", id.clone()),
            ActorKind::Console => ("1", String::new()),
            ActorKind::CommandBlock => ("2", String::new()),
        };
        let mut fields = vec![kind.into(), sender.into(), uuid, actor.name.clone(), name.into()];
        fields.extend_from_slice(args);
        fields
    }

    pub fn command(&mut self, actor: Actor, name: &str, args: &[String]) -> Result<Output, String> {
        let request = Self::request("command", &actor, name, args);
        let mut out = Output::default();
        let response = self.exchange(&request, &mut out, Some(&actor), TIMEOUT)?;
        let [status] = response.as_slice() else { return Err(BAD.into()) };
        out.success = parse_bit(status)?;
        if !out.success && let Some(spec) = self.manifest.commands.iter()
            .find(|cmd| !cmd.usage.is_empty() && cmd.name.eq_ignore_ascii_case(name)) {
            out.actions.push(Action::Reply(spec.usage.replace("<command>", name)));
        }
        Ok(out)
    }

    pub fn complete(&mut self, actor: Actor, name: &str, args: &[String]) -> Result<Option<Vec<String>>, String> {
        if !mcsa_jar::valid_completion_parts(args) { return Ok(Some(Vec::new())); }
        let request = Self::request("complete", &actor, name, args);
        let response = self.exchange(&request, &mut Output::default(), Some(&actor), TIMEOUT)?;
        match response.as_slice() {
            [tag] if tag == "default" => Ok(None),
            [tag, items @ ..] if tag == "list" && mcsa_jar::valid_completion_parts(items) =>
                Ok(Some(response.into_iter().skip(1).collect())),
            [tag, ..] if tag == "list" => Ok(Some(Vec::new())),
            _ => Err(BAD.into()),
        }
    }

    pub fn observes(&self, event: &BukkitEvent, priority: Priority) -> bool {
        self.listeners.observes(event.name(), priority)
    }

    pub fn observes_priority(&self, kind: &str, priority: Priority) -> bool {
        self.listeners.observes(kind, priority)
    }

    pub fn subscribed(&self, kind: &str) -> bool { self.listeners.any(kind) }

    pub fn preprocess(&mut self, view: &PlayerView, line: &mut String, cancelled: &mut bool, priority: Priority)
        -> Result<Output, String>
    {
        let mut request = vec!["event".into(), "pre_command".into(), (priority as u8).to_string(), calls::bit(*cancelled)];
        request.extend(calls::player(view.to_wit()));
        request.extend([format!("/{line}"), String::new(), String::new(), String::new(), String::new()]);
        let mut out = Output::default();
        let reply = self.exchange(&request, &mut out, None, TIMEOUT)?;
        let [status, message] = reply.as_slice() else { return Err(BAD.into()) };
        let next = checked_command(message).ok_or(BAD)?;
        *cancelled = parse_bit(status)?;
        if next != line { next.clone_into(line); }
        Ok(out)
    }

    pub fn world(&mut self, view: &PlayerView, from: super::wit::Dimension, priority: Priority) -> Result<Output, String> {
        let mut request = vec!["event".into(), "world".into(), (priority as u8).to_string(), "0".into()];
        request.extend(calls::player(view.to_wit()));
        request.extend([String::new(), (from as u8).to_string(), String::new(), String::new(), String::new()]);
        let mut out = Output::default();
        let response = self.exchange(&request, &mut out, None, TIMEOUT)?;
        if response != ["0", ""] { return Err(BAD.into()); }
        Ok(out)
    }

    pub fn observes_break(&self) -> bool { self.subscribed("break") }

    pub fn event(&mut self, view: &PlayerView, event: &mut BukkitEvent, priority: Priority, viewers: &mut String)
        -> Result<Output, String>
    {
        let mut request = vec!["event".into(), event.name().into(), (priority as u8).to_string(), calls::bit(event.cancelled())];
        request.extend(calls::player(view.to_wit()));
        request.push(event.message().into());
        if let Some(block) = event.block() {
            request.extend(block.pos.map(|x| x.to_string()));
            request.push(block.material.clone());
        } else {
            request.extend([viewers.clone(), String::new(), String::new(), String::new()]);
        }
        let mut out = Output::default();
        let response = self.exchange(&request, &mut out, None, TIMEOUT)?;
        let (status, message) = match (event.name(), response.as_slice()) {
            ("chat", [status, message, selected]) => {
                if selected.contains('\0') || (viewers != "*" && selected == "*") { return Err(BAD.into()); }
                viewers.clone_from(selected);
                (status, message)
            }
            ("chat", _) => return Err(BAD.into()),
            (_, [status, message]) => (status, message),
            _ => return Err(BAD.into()),
        };
        let cancelled = parse_bit(status)?;
        if message.contains('\0') { return Err(BAD.into()); }
        event.apply_external(cancelled, message.clone())?;
        Ok(out)
    }
}

// Проверяем результат каждого обработчика до передачи следующему плагину.
// Команды авторизации проходят мимо всех обработчиков, включая замены.
fn checked_command(message: &str) -> Option<&str> {
    let line = message.strip_prefix('/')?;
    valid_command_line(line).then_some(line)
}

pub(super) fn valid_command_line(line: &str) -> bool {
    !line.trim().is_empty() && line.encode_utf16().take(32_768).count() <= 32_767
        && !line.chars().any(char::is_control) && !crate::auth::sensitive_command(line)
}

// Только чтение API и сообщения во временный Output. Опрос HTTP, запуск задач,
// изменение подписок, перемещение и любые изменения мира сюда не входят.
fn completion_allowed(op: u16) -> bool {
    matches!(op, 0..=2 | 10 | 12 | 13 | 15 | 16 | 18 | 23 | 32 | 37 | 39 | 42 | 52 | 55 | 57
        | 60..=63 | 65 | 69 | 72..=74 | 76 | 80 | 82 | 84 | 88 | 89 | 91 | 92 | 94..=97 | 104
        | 111 | 114..=116 | 118 | 122 | 161 | 164..=166 | 176 | 65001)
}

fn parse_bit(status: &str) -> Result<bool, String> {
    match status { "1" => Ok(true), "0" => Ok(false), _ => Err(BAD.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jvm_completion_reads_without_writing() {
        for op in [1, 10, 12, 13, 16, 18, 37, 39, 62, 65, 72, 89, 92, 94, 122, 161, 164, 165, 166, 176, 65001] {
            assert!(completion_allowed(op), "{op}");
        }
        for op in [3, 5, 6, 7, 11, 14, 17, 19, 20, 27, 38, 40, 41, 43, 53, 64, 66, 75, 90, 93, 98, 167, 65000] {
            assert!(!completion_allowed(op), "{op}");
        }
    }

    #[test]
    fn jvm_command_replacement_preserves_slash_and_excludes_auth() {
        assert_eq!(checked_command("/say Привет"), Some("say Привет"));
        assert_eq!(checked_command("//wand"), Some("/wand"));
        for bad in ["say", "/", "/ ", "/login", "/ AUTH", "//Register", "/ChangePassword", "/say a\nsay b", "/\0"] {
            assert_eq!(checked_command(bad), None);
        }
        assert!(checked_command(&format!("/{}", "x".repeat(32_767))).is_some());
        assert!(checked_command(&format!("/{}", "x".repeat(32_768))).is_none());
    }

    #[test]
    fn jvm_listener_masks_follow_bukkit_order() {
        let mask = Listeners::parse(&["join:0".into(), "break:2".into(), "break:5".into(), "world:4".into(),
                                     "async_chat:2".into(), "sync_chat:5".into(), "pre_command:3".into()]).unwrap();
        for (i, priority) in Priority::ALL.into_iter().enumerate() {
            assert_eq!(i, priority as usize);
            assert_eq!(mask.observes("break", priority), i == 2 || i == 5);
            assert_eq!(mask.observes("join", priority), i == 0);
            assert!(!mask.observes("quit", priority));
            assert_eq!(mask.observes("world", priority), i == 4);
            assert_eq!(mask.observes("async_chat", priority), i == 2);
            assert_eq!(mask.observes("sync_chat", priority), i == 5);
            assert_eq!(mask.observes("pre_command", priority), i == 3);
        }
        for bad in ["join:-1", "break:6", "quit", "chat:9999", "other:0"] {
            assert!(Listeners::parse(&[bad.into()]).is_err());
        }
    }
}
