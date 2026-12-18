//! Linux. Число доступных CPU не задаёт их номера. Например, при
//! taskset -c 4,5,10,11 поток не должен сам переводить себя на CPU 3.
//! https://man7.org/linux/man-pages/man2/sched_setaffinity.2.html

use std::mem::size_of;
use std::sync::OnceLock;

use libc::cpu_set_t;

static TICK_CPU: OnceLock<Option<usize>> = OnceLock::new();

fn current() -> Option<cpu_set_t> {
    // SAFETY: буфер целиком инициализирован. PID 0 обозначает текущий поток.
    unsafe {
        let mut set: cpu_set_t = std::mem::zeroed();
        (libc::sched_getaffinity(0, size_of::<cpu_set_t>(), &mut set) == 0).then_some(set)
    }
}

fn allowed(set: &cpu_set_t) -> impl DoubleEndedIterator<Item = usize> + '_ {
    // SAFETY: все номера лежат в представимом диапазоне cpu_set_t.
    (0..libc::CPU_SETSIZE as usize).filter(|&cpu| unsafe { libc::CPU_ISSET(cpu, set) })
}

fn choose(set: &cpu_set_t, budget: usize) -> Option<usize> {
    if budget < 2 { return None; }
    let mut cpus = allowed(set).rev();
    let last = cpus.next()?;
    cpus.next().map(|_| last)
}

/// Вызывается до создания рабочих потоков. Поток записи мира может
/// унаследовать уже суженную маску. Второе ядро из неё не вычитаем.
pub fn configure_affinity(reserve: bool, budget: usize) {
    TICK_CPU.get_or_init(|| {
        if !reserve { return None; }
        choose(&current()?, budget)
    });
}

pub fn tick_core() -> Option<usize> {
    TICK_CPU.get().copied().flatten()
}

fn narrow(mut set: cpu_set_t, core: usize, tick: bool) -> Option<cpu_set_t> {
    // Поток мог унаследовать лишь часть стартовой маски, а пользователь
    // мог дополнительно ограничить поток уже после запуска.
    if !allowed(&set).any(|cpu| cpu == core) || allowed(&set).nth(1).is_none() {
        return None;
    }
    // SAFETY: проверили, что core присутствует в set. Оба варианта
    // оставляют непустое подмножество исходной маски.
    unsafe {
        if tick {
            libc::CPU_ZERO(&mut set);
            libc::CPU_SET(core, &mut set);
        } else {
            libc::CPU_CLR(core, &mut set);
        }
    }
    Some(set)
}

fn apply(core: usize, tick: bool) {
    let Some(set) = current().and_then(|set| narrow(set, core, tick)) else { return };
    // SAFETY: маска валидна на всё время вызова. Меняем только текущий поток.
    if unsafe { libc::sched_setaffinity(0, size_of::<cpu_set_t>(), &set) } != 0 && tick {
        crate::log_warn!("Такт не удалось привязать к ядру {}", core);
    }
}

pub fn keep_off_tick_core() {
    if let Some(core) = tick_core() { apply(core, false); }
}

pub(super) fn pin_to_core(core: usize) {
    apply(core, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(ids: &[usize]) -> cpu_set_t {
        // SAFETY: в тестах используются только представимые номера.
        unsafe {
            let mut set: cpu_set_t = std::mem::zeroed();
            for &cpu in ids {
                assert!(cpu < libc::CPU_SETSIZE as usize);
                libc::CPU_SET(cpu, &mut set);
            }
            set
        }
    }

    #[test]
    fn sparse_cpu_ids_are_partitioned_without_adding_processors() {
        let set = mask(&[4, 5, 10, 11]);
        let core = choose(&set, 4).unwrap();
        assert_eq!(core, 11);
        let tick = narrow(set, core, true).unwrap();
        let workers = narrow(set, core, false).unwrap();
        assert_eq!(allowed(&tick).collect::<Vec<_>>(), [11]);
        assert_eq!(allowed(&workers).collect::<Vec<_>>(), [4, 5, 10]);
        assert!(narrow(workers, core, false).is_none());
    }

    #[test]
    fn single_cpu_quota_and_tighter_inherited_masks_are_respected() {
        assert_eq!(choose(&mask(&[4, 10]), 1), None);
        assert_eq!(choose(&mask(&[10]), 8), None);
        assert_eq!(choose(&mask(&[]), 4), None);
        assert_eq!(choose(&mask(&[0, 1, 2, 3]), 4), Some(3));
        for tick in [false, true] {
            assert!(narrow(mask(&[4, 5]), 11, tick).is_none());
            assert!(narrow(mask(&[11]), 11, tick).is_none());
            assert!(narrow(mask(&[4, 5]), usize::MAX, tick).is_none());
        }
    }
}
