//! Синхронные задачи одного расширения. Очередь и счётчик номеров
//! принадлежат экземпляру, между расширениями ссылок нет.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{Callback, MAX_CALLBACKS, Run};
use crate::Result;

// Копии одной ссылки видят отмену даже после удаления из очереди.
// Флаг не удерживает обработчик. После удаления последней ссылки на
// задачу не остаётся ни флага, ни записи о завершении.
#[derive(Clone, Debug)]
pub(crate) struct TaskHandle {
    id: i32,
    cancelled: Arc<AtomicBool>,
}

impl PartialEq for TaskHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cancelled, &other.cancelled)
    }
}

impl Eq for TaskHandle {}

impl TaskHandle {
    pub(crate) fn id(&self) -> i32 { self.id }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

struct Task {
    handle: TaskHandle,
    callback: Callback,
    due: u64,
    period: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Tasks {
    entries: BTreeMap<i32, Task>,
    last_id: i32,
    running: Option<i32>,
}

impl Tasks {
    pub(crate) fn schedule(&mut self, now: u64, callback: Callback, delay: i64, period: Option<i64>) -> Result<TaskHandle> {
        if self.entries.len() >= MAX_CALLBACKS || delay < 0 || period.is_some_and(|p| p <= 0) {
            return Err("неверная задержка, период или превышен лимит задач".into());
        }
        let due = now.checked_add(delay.max(1) as u64).ok_or("слишком большая задержка задачи")?;
        let id = self.last_id.checked_add(1).ok_or("исчерпаны номера задач")?;
        self.last_id = id;
        let handle = TaskHandle { id, cancelled: Arc::new(AtomicBool::new(false)) };
        self.entries.insert(id, Task {
            handle: handle.clone(), callback, due, period: period.map(|p| p as u64),
        });
        Ok(handle)
    }

    pub(crate) fn callbacks(&self) -> impl Iterator<Item = &Callback> {
        self.entries.values().map(|task| &task.callback)
    }

    pub(crate) fn wants_tick(&self, now: u64) -> bool {
        self.entries.iter().any(|(&id, task)| task.due <= now && !self.is_running(id))
    }

    pub(crate) fn is_queued(&self, id: i32) -> bool {
        !self.is_running(id) && self.entries.contains_key(&id)
    }

    pub(crate) fn is_running(&self, id: i32) -> bool {
        self.running == Some(id)
    }

    pub(crate) fn cancel(&mut self, id: i32) {
        if let Some(task) = self.entries.remove(&id) { task.handle.cancel(); }
    }

    pub(crate) fn cancel_all(&mut self) {
        for task in self.entries.values() { task.handle.cancel(); }
        self.entries.clear();
    }

    // Снимок номеров в порядке регистрации. Отмена соседа в этом такте
    // учитывается в begin. Новая задача получит другой номер и следующий такт.
    fn due(&self, now: u64) -> Vec<i32> {
        self.entries.iter().filter_map(|(&id, task)| (task.due <= now).then_some(id)).collect()
    }

    fn begin(&mut self, id: i32) -> Result<Option<Callback>> {
        if self.running.is_some() { return Err("повторный вход в планировщик".into()); }
        let Some(task) = self.entries.get(&id) else { return Ok(None) };
        self.running = Some(id);
        Ok(Some(task.callback.clone()))
    }

    fn finish(&mut self, now: u64, success: bool) -> Result<()> {
        // Отмена внутри обработчика не прерывает его код. Убираем признак
        // выполнения только после возврата, в том числе при ошибке гостя.
        let id = self.running.take().ok_or("нет выполняющейся задачи")?;
        let Some(task) = self.entries.get_mut(&id) else { return Ok(()) };
        if success && let Some(period) = task.period {
            let Some(due) = now.checked_add(period) else {
                self.entries.remove(&id);
                return Err("слишком большой период задачи".into());
            };
            task.due = due;
        } else {
            self.entries.remove(&id);
        }
        Ok(())
    }
}

impl Run<'_> {
    pub(super) fn run_tasks(&mut self, now: u64) -> Result<()> {
        for id in self.state.tasks.due(now) {
            let Some(callback) = self.state.tasks.begin(id)? else { continue };
            let result = self.callback(&callback, vec![]);
            self.state.tasks.finish(now, result.is_ok())?;
            result?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Value;

    fn cb() -> Callback { Callback::function(&Value::Null) }

    #[test]
    fn one_shot_completion_is_not_cancellation_and_leaves_no_history() {
        let mut tasks = Tasks::default();
        let once = tasks.schedule(10, cb(), 0, None).unwrap();
        let id = once.id();
        assert!(!tasks.wants_tick(10));
        assert!(tasks.wants_tick(11));
        assert!(tasks.is_queued(id));
        assert!(!tasks.is_running(id));
        assert!(tasks.begin(id).unwrap().is_some());
        assert!(tasks.is_running(id));
        assert!(!tasks.is_queued(id));
        assert!(!tasks.wants_tick(11));
        assert_eq!(tasks.callbacks().count(), 1);
        tasks.finish(11, true).unwrap();
        assert!(!tasks.is_running(id));
        assert!(!tasks.is_queued(id));
        tasks.cancel(id);
        tasks.cancel_all();
        assert!(!once.is_cancelled());
        assert_eq!(Arc::strong_count(&once.cancelled), 1);
        for _ in 0..(2 * MAX_CALLBACKS) {
            let other = tasks.schedule(11, cb(), 1, None).unwrap();
            let flag = Arc::downgrade(&other.cancelled);
            tasks.cancel(other.id());
            drop(other);
            assert!(flag.upgrade().is_none());
        }
        assert_eq!(tasks.callbacks().count(), 0);
    }

    #[test]
    fn retained_handle_does_not_keep_a_finished_callback_alive() {
        use crate::runtime::{Object, State};

        for cancel in [false, true] {
            let mut state = State::default();
            let receiver = state.allocate(Object::Buffer(String::new())).unwrap();
            let task = state.tasks.schedule(1, Callback::function(&receiver), 1, None).unwrap();
            state.collect();
            assert!(state.get(&receiver).is_ok());
            if cancel {
                state.tasks.cancel(task.id());
            } else {
                assert!(state.tasks.begin(task.id()).unwrap().is_some());
                state.tasks.finish(2, true).unwrap();
            }
            state.collect();
            assert!(state.get(&receiver).is_err());
            assert_eq!(task.is_cancelled(), cancel);
        }
    }

    #[test]
    fn repeat_reschedules_from_actual_tick_and_can_cancel_itself() {
        let mut tasks = Tasks::default();
        let timer = tasks.schedule(10, cb(), 2, Some(3)).unwrap();
        let copy = timer.clone();
        let id = timer.id();
        assert!(tasks.due(11).is_empty());
        assert_eq!(tasks.due(12), [id]);
        assert!(tasks.begin(id).unwrap().is_some());
        assert!(!tasks.is_queued(id));
        assert!(tasks.begin(id).is_err());
        tasks.finish(20, true).unwrap();
        assert!(tasks.is_queued(id));
        assert!(!tasks.wants_tick(22));
        assert_eq!(tasks.due(23), [id]);
        assert!(tasks.begin(id).unwrap().is_some());
        tasks.cancel(id);
        tasks.cancel(id);
        assert!(copy.is_cancelled());
        assert!(tasks.is_running(id));
        assert!(!tasks.is_queued(id));
        tasks.finish(23, true).unwrap();
        assert!(!tasks.is_running(id));
        assert!(!tasks.wants_tick(u64::MAX));
        assert_eq!(timer, copy);
    }

    #[test]
    fn cancel_all_skips_due_sibling_and_keeps_later_registrations() {
        let mut tasks = Tasks::default();
        let current = tasks.schedule(1, cb(), 1, Some(2)).unwrap();
        let sibling = tasks.schedule(1, cb(), 1, None).unwrap();
        let future = tasks.schedule(1, cb(), 100, None).unwrap();
        let snapshot = tasks.due(2);
        assert_eq!(snapshot, [current.id(), sibling.id()]);
        assert!(tasks.begin(snapshot[0]).unwrap().is_some());
        tasks.cancel_all();
        assert!(current.is_cancelled() && sibling.is_cancelled() && future.is_cancelled());
        assert!(tasks.is_running(current.id()));
        let later = tasks.schedule(2, cb(), 0, None).unwrap();
        tasks.finish(2, true).unwrap();
        assert!(tasks.begin(snapshot[1]).unwrap().is_none());
        assert!(tasks.due(2).is_empty());
        assert_eq!(tasks.due(3), [later.id()]);
        assert!(!later.is_cancelled());
    }

    #[test]
    fn failures_and_tick_overflow_do_not_leave_a_running_task() {
        for success in [false, true] {
            let mut tasks = Tasks::default();
            let timer = tasks.schedule(u64::MAX - 1, cb(), 1, Some(1)).unwrap();
            assert!(tasks.begin(timer.id()).unwrap().is_some());
            assert_eq!(tasks.finish(u64::MAX, success).is_err(), success);
            assert!(!tasks.is_running(timer.id()));
            assert!(!tasks.wants_tick(u64::MAX));
        }
    }

    #[test]
    fn capacity_and_identifiers_are_bounded_per_instance() {
        let mut tasks = Tasks::default();
        assert!(tasks.schedule(0, cb(), -1, None).is_err());
        assert!(tasks.schedule(0, cb(), 1, Some(0)).is_err());
        assert!(tasks.schedule(0, cb(), 1, Some(-1)).is_err());
        assert!(tasks.schedule(u64::MAX, cb(), 1, None).is_err());
        let first = tasks.schedule(0, cb(), 1, None).unwrap();
        assert_eq!(first.id(), 1);
        let mut other = Tasks::default();
        let distinct = other.schedule(0, cb(), 1, None).unwrap();
        assert_eq!(first.id(), distinct.id());
        assert_ne!(first, distinct);
        for _ in 1..MAX_CALLBACKS { tasks.schedule(0, cb(), 1, None).unwrap(); }
        assert!(tasks.schedule(0, cb(), 1, None).is_err());
        tasks.cancel(first.id());
        assert!(first.is_cancelled());
        assert!(!distinct.is_cancelled());
        assert!(tasks.schedule(0, cb(), 1, None).is_ok());
        tasks.cancel_all();
        tasks.last_id = i32::MAX;
        assert!(tasks.schedule(0, cb(), 1, None).is_err());
        assert!(!tasks.is_queued(-1));
        assert!(!tasks.is_running(0));
    }
}
