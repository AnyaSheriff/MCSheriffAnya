//! Подсказки Bukkit. Порядок вызовов — PluginCommand.tabComplete в API 1.21.11.
//! https://jd.papermc.io/paper/1.21.11/org/bukkit/command/PluginCommand.html
use super::{Actor, Callback, Command, Handle, Input, JAVA_PLUGIN, Kind, MAX_STRING, Member,
    Object, Plugin, Result, Run, Type, Value};

const TAB_COMPLETER: &str = "org/bukkit/command/TabCompleter";
const TAB_EXECUTOR: &str = "org/bukkit/command/TabExecutor";
const ON_TAB_COMPLETE: &str = "(Lorg/bukkit/command/CommandSender;Lorg/bukkit/command/Command;Ljava/lang/String;[Ljava/lang/String;)Ljava/util/List;";
const MAX_PARTS: usize = 256;
const MAX_BYTES: usize = 32 * 1024;

/// Общий предел для входа и ответа обработчиков Bukkit в ядре и в JVM.
pub fn valid_arguments(args: &[String]) -> bool {
    args.len() <= MAX_PARTS
        && args.iter().all(|s| s.len() <= MAX_STRING && !s.chars().any(char::is_control))
        && args.iter().map(String::len).sum::<usize>() <= MAX_BYTES
}

// Копируем только строки до сборки мусора. Возвращать ссылки на коллекцию
// плагина или вызывать произвольный toString при обработке ввода нельзя.
fn copy_suggestions(items: &[Value]) -> Result<Vec<String>> {
    if items.len() > MAX_PARTS { return Err("слишком много подсказок команды".into()); }
    let mut room = MAX_BYTES;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        let text = item.string()?;
        if text.len() > MAX_STRING || text.chars().any(char::is_control) {
            return Err("недопустимый текст подсказки команды".into());
        }
        room = room.checked_sub(text.len()).ok_or("слишком большой список подсказок команды")?;
        result.push(text.to_owned());
    }
    Ok(result)
}

impl Plugin {
    /// Последний аргумент — набранная часть слова, после пробела это "".
    /// None разрешает обычные подсказки имён игроков, Some([]) запрещает их.
    pub fn complete(&mut self, actor: Actor, name: &str, args: &[String]) -> Result<Option<Vec<String>>> {
        if self.info().kind != Kind::Bukkit || !self.state.enabled || !valid_arguments(args) {
            return Ok(Some(Vec::new()));
        }
        // Проверка доступа выполняется до обращения к коду плагина, включая
        // короткие имена. В callback передаём то имя, которое набрал игрок.
        let Some(spec) = self.state.commands.iter().find(|c| c.name.eq_ignore_ascii_case(name)) else {
            return Ok(Some(Vec::new()));
        };
        if !spec.allows(actor.level) { return Ok(Some(Vec::new())); }
        let spec = spec.clone();
        let input = Input { actor: Some(actor), command: name.to_owned(), args: args.to_vec(), ..Input::default() };
        let mut suggestions = None;
        self.run(input, |run| {
            run.completing = true;
            suggestions = run.complete_command(&spec)?;
            Ok(())
        })?;
        Ok(suggestions)
    }
}

impl Run<'_> {
    pub(super) fn bukkit_arguments(&mut self, spec: &Command) -> Result<Vec<Value>> {
        let array = self.input.args.iter().map(|s| Value::text(s.as_str())).collect::<Result<Vec<_>>>()?;
        Ok(vec![
            Value::Host(Handle::Actor(self.state.serial)),
            Value::Host(Handle::Command(spec.primary.as_str().into())),
            Value::text(self.input.command.as_str())?,
            self.state.allocate(Object::StringArray(array))?,
        ])
    }

    pub(crate) fn tab_completer(&self, command: &str) -> Value {
        self.state.completers.get(command).map_or(Value::Null, |cb| cb.receiver.clone())
    }

    pub(crate) fn set_tab_completer(&mut self, command: &str, receiver: &Value) -> Result<()> {
        if !self.enabling || self.completing || self.program.descriptor.info.kind != Kind::Bukkit {
            return Err("setTabCompleter доступен при включении плагина".into());
        }
        if !self.state.commands.iter().any(|c| c.primary == command) {
            return Err("команда не зарегистрирована".into());
        }
        if *receiver == Value::Null {
            self.state.completers.remove(command);
        } else {
            let cb = self.completion_callback(receiver)?.ok_or("ожидается TabCompleter")?;
            self.state.completers.insert(command.to_owned(), cb);
        }
        Ok(())
    }

    fn completion_callback(&self, receiver: &Value) -> Result<Option<Callback>> {
        match self.state.get(receiver)? {
            Object::Instance { class, .. } => {
                let def = self.program.classes.get(class).ok_or("не найден класс обработчика подсказок")?;
                let plugin = def.parent.as_ref() == JAVA_PLUGIN;
                if !plugin && !def.interfaces.iter().any(|i| matches!(i.as_ref(), TAB_COMPLETER | TAB_EXECUTOR)) {
                    return Ok(None);
                }
                let key = Member { owner: class.clone(), name: "onTabComplete".into(), desc: ON_TAB_COMPLETE.into() };
                match self.program.method(&key) {
                    Some(method) if !method.static_ => (),
                    None if plugin => (), // Унаследованный JavaPlugin.onTabComplete вернёт null.
                    _ => return Err(format!("нужен метод экземпляра {key}")),
                }
                Ok(Some(Callback { receiver: receiver.clone(), method: Some(key) }))
            }
            Object::Lambda { site, .. } if site.interface.as_ref() == TAB_COMPLETER => {
                if site.name.as_ref() != "onTabComplete" || site.descriptor.as_ref() != ON_TAB_COMPLETE
                    || site.params != 4 || site.target.sig.result != Type::Ref {
                    return Err("неверная сигнатура лямбды TabCompleter".into());
                }
                Ok(Some(Callback::function(receiver)))
            }
            _ => Ok(None),
        }
    }

    fn complete_command(&mut self, spec: &Command) -> Result<Option<Vec<String>>> {
        let args = self.bukkit_arguments(spec)?;
        if let Some(cb) = self.state.completers.get(&spec.primary).cloned()
            && let Some(words) = self.complete_with(&cb, args.clone())? {
            return Ok(Some(words));
        }
        // Только null или отсутствие обработчика разрешает обратиться к
        // исполнителю команды. Передаём ему тот же Java-массив аргументов.
        let executor = self.state.executors.get(&spec.primary).ok_or("нет исполнителя команды")?;
        let Some(cb) = self.completion_callback(&executor.receiver)? else { return Ok(None); };
        self.complete_with(&cb, args)
    }

    fn complete_with(&mut self, cb: &Callback, args: Vec<Value>) -> Result<Option<Vec<String>>> {
        if cb.method.as_ref().is_some_and(|key| self.program.method(key).is_none()) { return Ok(None); }
        let value = self.callback(cb, args)?.ok_or("onTabComplete не вернул результат")?;
        if value == Value::Null { return Ok(None); }
        let Object::Collection(collection) = self.state.get(&value)? else {
            return Err("ожидается список подсказок команды".into());
        };
        let items = collection.list().ok_or("onTabComplete должен вернуть List<String>")?;
        copy_suggestions(items).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_arguments_include_empty_final_word_and_have_a_total_limit() {
        assert!(valid_arguments(&["команда".into(), String::new()]));
        assert!(valid_arguments(&vec![String::new(); MAX_PARTS]));
        assert!(!valid_arguments(&vec![String::new(); MAX_PARTS + 1]));
        assert!(!valid_arguments(&["bad\narg".into()]));
        assert!(!valid_arguments(&["x".repeat(MAX_STRING + 1)]));
        assert!(!valid_arguments(&vec!["x".repeat(MAX_STRING); MAX_BYTES / MAX_STRING + 1]));
    }

    #[test]
    fn completion_list_rejects_non_strings_and_never_partially_returns_bad_input() {
        let word = Value::text("ёж").unwrap();
        assert_eq!(copy_suggestions(&[word.clone(), word.clone()]).unwrap(), ["ёж", "ёж"]);
        assert!(copy_suggestions(&[]).unwrap().is_empty());
        for bad in [Value::Null, Value::Int(1), Value::text("line\nnext").unwrap()] {
            assert!(copy_suggestions(&[word.clone(), bad]).is_err());
        }
        assert!(copy_suggestions(&vec![word; MAX_PARTS + 1]).is_err());
        let long = Value::text("x".repeat(MAX_STRING)).unwrap();
        assert!(copy_suggestions(&vec![long.clone(); MAX_BYTES / MAX_STRING]).is_ok());
        assert!(copy_suggestions(&vec![long; MAX_BYTES / MAX_STRING + 1]).is_err());
    }
}
