//! Сообщение проходит все приоритеты до отправки. Отмена на последнем
//! приоритете должна остановить и рассылку с оформлением из первого плагина.
use super::{BAD, BukkitEvent, Host, Jvm, Output, PlayerView, Priority, TIMEOUT, calls, parse_bit};
use super::super::{LIMIT, Running};

struct Delivery<'a> {
    author: &'a PlayerView,
    original: &'a str,
    component: String,
    viewers: String,
    renderer: Option<usize>,
    last: Option<usize>,
}

impl Delivery<'_> {
    fn request(&self, index: usize, kind: &str, priority: Priority, event: &BukkitEvent) -> Vec<String> {
        let mut req = vec!["paper".into(), kind.into(), (priority as u8).to_string(), calls::bit(event.cancelled())];
        req.extend(calls::player(self.author.to_wit()));
        req.extend([event.message().into(), self.original.into(), self.component.clone(), self.viewers.clone(),
                    calls::bit(self.renderer == Some(index))]);
        req
    }

    fn listen(&mut self, plugin: &mut Jvm, index: usize, kind: &str, priority: Priority, event: &mut BukkitEvent)
        -> Result<Output, String>
    {
        let mut out = Output::default();
        let reply = plugin.exchange(&self.request(index, kind, priority, event), &mut out, None, TIMEOUT)?;
        let [cancelled, plain, component, viewers, custom] = reply.as_slice() else { return Err(BAD.into()) };
        let custom = parse_bit(custom)?;
        if plain.contains('\0') || component.contains('\0') || viewers.contains('\0')
            || (self.viewers != "*" && viewers == "*") {
            return Err(BAD.into());
        }
        event.apply_external(parse_bit(cancelled)?, plain.clone())?;
        self.component.clone_from(component);
        self.viewers.clone_from(viewers);
        if custom { self.renderer = Some(index); }
        self.last = Some(index);
        Ok(out)
    }
}

impl Host {
    /// Возвращает true, если обычная рассылка ядра больше не нужна.
    pub(in crate::plugins::host::jar) fn paper_chat(&mut self, view: &PlayerView, original: &str,
                                                   event: &mut BukkitEvent, viewers: String) -> bool {
        if viewers == "*" && !self.jars.iter().any(|jar| matches!(&jar.plugin, Running::Jvm(j)
            if j.subscribed("async_chat") || j.subscribed("sync_chat"))) { return false; }
        let mut delivery = Delivery {
            author: view, original, component: String::new(), viewers, renderer: None, last: None,
        };
        let mut failures = Vec::new();
        let mut failed = [false; LIMIT];
        for kind in ["async_chat", "sync_chat"] {
            for priority in Priority::ALL {
                for (i, skip) in failed.iter_mut().take(self.jars.len()).enumerate() {
                    if *skip || !matches!(&self.jars[i].plugin, Running::Jvm(j)
                        if j.listeners.observes(kind, priority)) { continue; }
                    if let Err(crash) = self.call_jar(i, |p| match p {
                        Running::Jvm(plugin) => delivery.listen(plugin, i, kind, priority, event),
                        Running::Translated(_) => unreachable!(),
                    }) {
                        *skip = true;
                        failures.push(crash);
                    }
                }
            }
        }
        // При ошибке обработчика нельзя превращать личное сообщение в общее.
        if !failures.is_empty() || event.cancelled() {
            self.bury(failures);
            return true;
        }
        if delivery.renderer.is_none() && delivery.viewers == "*" && delivery.component.is_empty() {
            return false;
        }
        // Фильтр Bukkit мог выбрать получателей и без обработчиков Paper.
        if delivery.viewers.is_empty() { return true; }
        let Some(i) = delivery.renderer.or(delivery.last).or_else(||
            self.jars.iter().position(|jar| matches!(&jar.plugin, Running::Jvm(_)))
        ) else { return true };
        let req = delivery.request(i, "deliver", Priority::ALL[0], event);
        if let Err(crash) = self.call_jar(i, |p| {
            let Running::Jvm(plugin) = p else { unreachable!() };
            let mut out = Output::default();
            let reply = plugin.exchange(&req, &mut out, None, TIMEOUT)?;
            if !reply.is_empty() { return Err(BAD.into()); }
            Ok(out)
        }) {
            self.bury(vec![crash]);
        }
        true
    }
}
