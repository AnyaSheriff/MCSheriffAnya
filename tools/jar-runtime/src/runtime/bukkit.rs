//! Общий порядок приоритетов для всех Bukkit-плагинов.
//! https://jd.papermc.io/paper/1.21.11/org/bukkit/event/EventHandler.html
//! https://jd.papermc.io/paper/1.21.11/org/bukkit/event/Cancellable.html
use super::{Action, Actor, Block, Budget, Hook, Input, Kind, Output, Plugin, Priority, Result};

impl Priority {
    pub const ALL: [Self; 6] = [
        Self::Lowest, Self::Low, Self::Normal, Self::High, Self::Highest, Self::Monitor,
    ];
}

/// Одно событие на всех слушателей. Внутренние ссылки гостя принадлежат
/// только его экземпляру, между плагинами переходят флаг отмены и текст.
pub struct BukkitEvent {
    hook: Hook,
    input: Input,
    cancelled: bool,
}

/// На один плагин в пределах одного события. Для следующего события нужен
/// новый экземпляр, даже если подписаны те же плагины.
#[derive(Default)]
pub struct Dispatch {
    budget: Budget,
    completed_actions: Vec<Action>,
}

impl Dispatch {
    /// При ошибке вызывающий забирает действия уже завершившихся слушателей
    /// этого приоритета. При успехе они возвращаются только в Output.
    pub fn take_completed_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.completed_actions)
    }
}

impl BukkitEvent {
    pub fn connection(actor: Actor, joined: bool) -> Self {
        Self {
            hook: if joined { Hook::Join } else { Hook::Quit },
            input: Input { actor: Some(actor), ..Input::default() },
            cancelled: false,
        }
    }

    pub fn chat(actor: Actor, message: String) -> Self {
        Self {
            hook: Hook::Chat,
            input: Input { actor: Some(actor), message, ..Input::default() },
            cancelled: false,
        }
    }

    pub fn block_break(actor: Actor, block: Block) -> Self {
        Self {
            hook: Hook::Break,
            input: Input { actor: Some(actor), block: Some(block), ..Input::default() },
            cancelled: false,
        }
    }

    pub fn cancelled(&self) -> bool { self.cancelled }
    pub fn message(&self) -> &str { &self.input.message }

    /// Значения для внешнего обработчика. Внутренние ссылки не покидают движок.
    pub fn name(&self) -> &'static str {
        match self.hook {
            Hook::Join => "join",
            Hook::Quit => "quit",
            Hook::Chat => "chat",
            Hook::Break => "break",
            _ => unreachable!("других видов BukkitEvent нет"),
        }
    }

    pub fn block(&self) -> Option<&Block> { self.input.block.as_ref() }

    pub fn apply_external(&mut self, cancelled: bool, message: String) -> Result<()> {
        if self.hook != Hook::Chat && self.input.message != message {
            return Err("текст можно менять только у события чата".into());
        }
        if cancelled && !matches!(self.hook, Hook::Chat | Hook::Break) {
            return Err("это событие нельзя отменить".into());
        }
        self.cancelled = cancelled;
        self.input.message = message;
        Ok(())
    }

    pub fn observes(&self, plugin: &Plugin, priority: Priority) -> bool {
        plugin.info().kind == Kind::Bukkit && plugin.state.listeners.iter()
            .any(|l| l.hook == self.hook && l.handler.priority == priority)
    }

    pub fn dispatch(&mut self, plugin: &mut Plugin, priority: Priority,
                    dispatch: &mut Dispatch) -> Result<Output> {
        dispatch.completed_actions.clear();
        if plugin.info().kind != Kind::Bukkit { return Err("нужен плагин Bukkit".into()); }
        let mut output = Output { cancelled: self.cancelled, success: true, ..Output::default() };
        let handlers: Vec<_> = plugin.state.listeners.iter()
            .filter(|l| l.hook == self.hook && l.handler.priority == priority)
            .map(|l| (l.callback.clone(), l.handler.ignore_cancelled)).collect();
        for (callback, ignore_cancelled) in handlers {
            if ignore_cancelled && self.cancelled { continue; }
            // Бюджет и номер события общие для всех приоритетов плагина.
            // Изменения каждого слушателя видны только после проверки лимита.
            let part = plugin.run_part(self.input.clone(), &mut dispatch.budget, |run| {
                run.output.cancelled = self.cancelled;
                run.fire_listener(self.hook, &callback)
            });
            let part = match part {
                Ok(part) => part,
                Err(error) => {
                    dispatch.completed_actions = output.actions;
                    return Err(error);
                }
            };
            self.cancelled = part.cancelled;
            output.cancelled = part.cancelled;
            if let Some(message) = part.replacement {
                self.input.message.clone_from(&message);
                output.replacement = Some(message);
            }
            output.actions.extend(part.actions);
        }
        Ok(output)
    }
}
