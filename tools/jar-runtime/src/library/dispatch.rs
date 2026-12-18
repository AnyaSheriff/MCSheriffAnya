//! JVMS §5.4.3.3–4, §5.4.6. Поддерживаем наследование интерфейсов,
//! но у самих классов гостя нет подклассов.
//! Цели выбираются из доступных классов мода, без поиска по строке во время игры.
use super::{BTreeMap, BTreeSet, Class, Member, Mode, Result, Text, Work};
use crate::class::Form;

type Classes = BTreeMap<Text,Class>;

#[derive(Default)]
pub(super) struct Calls {
    interfaces: BTreeSet<Member>,
    special: BTreeMap<Member, std::sync::Arc<Member>>,
    targets: usize,
}

impl Calls {
    pub(super) fn finish(self, classes: &mut Classes) -> Result<()> {
        for key in &self.interfaces {
            if !classes[&key.owner].dispatch.contains_key(key) {
                return Err(format!("не найдены реализации метода интерфейса {key}"));
            }
        }
        // I.super.f() может взять тело из предка I. Подставляем его
        // один раз при связывании. Обычный вызов I.f остаётся виртуальным.
        if !self.special.is_empty() {
            for method in classes.values_mut().flat_map(|class| &mut class.methods) {
                for op in &mut method.ops {
                    let call = match op {
                        super::Op::Call(call) => call.as_mut(),
                        super::Op::Lambda(site) => &mut site.target,
                        _ => continue,
                    };
                    if call.mode == Mode::Special && let Some(target) = self.special.get(&call.member) {
                        call.special = Some(target.clone());
                    }
                }
            }
        }
        Ok(())
    }
}

impl Work<'_> {
    /// Возвращает true, когда вместо прямого вызова подготовлена таблица.
    pub(super) fn bind_instance(&mut self, caller: &Member, key: &Member, mode: Mode,
        calls: &mut Calls, instances: &BTreeSet<Text>, classes: &mut Classes) -> Result<bool> {
        let owner = &key.owner;
        let index = &self.indexes[owner];
        index.check_class(&caller.owner)?;
        match classes[owner].form {
            Form::Interface { .. } if mode == Mode::Special => {
                if caller.owner != *owner && !classes[&caller.owner].interfaces.contains(owner) {
                    return Err(format!("нет прямого интерфейса {owner} у {}",caller.owner));
                }
                if index.has_method(key) { return Ok(false); }
                if index.abstract_method(key) {
                    return Err(format!("абстрактный метод нельзя вызвать через super ({key})"));
                }
                if !calls.special.contains_key(key) {
                    let target = self.inherited(key,classes)?.1
                        .ok_or_else(|| format!("нет реализации метода интерфейса {key}"))?;
                    if calls.special.len() >= 256 { return Err("слишком много вызовов через super".into()); }
                    self.add_method(target.clone(),classes)?;
                    calls.special.insert(key.clone(),std::sync::Arc::new(target));
                }
                Ok(true)
            }
            Form::Interface { .. } => {
                if !index.abstract_method(key) && !index.public_instance(key)
                    && (index.has_method(key) || !self.inherited(key,classes)?.0) {
                    return Err(format!("нет доступного метода интерфейса {key}"));
                }
                // Создание получателя может встретиться как раньше, так и позже вызова.
                if calls.interfaces.insert(key.clone()) {
                    if calls.interfaces.len() > 256 { return Err("слишком много методов интерфейсов".into()); }
                    for receiver in instances {
                        if classes[receiver].ancestors.contains(owner) {
                            self.bind_target(key,receiver,calls,classes)?;
                        }
                    }
                }
                Ok(true)
            }
            Form::Concrete if mode == Mode::Virtual && !index.has_method(key) => {
                self.bind_target(key,owner,calls,classes)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub(super) fn bind_main(&mut self, key: &Member, calls: &mut Calls, classes: &mut Classes) -> Result<()> {
        let class = &classes[&key.owner];
        if class.form == Form::Concrete && !class.methods.iter().any(|m| m.key == *key)
            && self.inherited(key,classes)?.0 {
            self.bind_target(key,&key.owner,calls,classes)?;
        }
        Ok(())
    }

    pub(super) fn bind_receiver(&mut self, receiver: &Text, calls: &mut Calls, classes: &mut Classes) -> Result<()> {
        let needed: Vec<_> = calls.interfaces.iter()
            .filter(|key| classes[receiver].ancestors.contains(&key.owner)).cloned().collect();
        for key in needed { self.bind_target(&key,receiver,calls,classes)?; }
        Ok(())
    }

    fn bind_target(&mut self, requested: &Member, receiver: &Text, calls: &mut Calls, classes: &mut Classes) -> Result<()> {
        if classes[&requested.owner].dispatch.get(requested).is_some_and(|m| m.contains_key(receiver)) {
            return Ok(());
        }
        calls.targets += 1;
        if calls.targets > 4096 { return Err("слишком много реализаций методов интерфейсов".into()); }
        let direct = Member { owner: receiver.clone(), ..requested.clone() };
        let declared = if let Some(index) = self.indexes.get(receiver) {
            index.has_method(&direct).then(|| index.public_instance(&direct))
        } else {
            classes[receiver].methods.iter().find(|m| m.key == direct).map(|m| m.public && !m.static_)
        };
        let target = match declared {
            Some(true) => direct,
            Some(false) => return Err(format!("нет публичной реализации {direct}")),
            None => self.inherited(&direct,classes)?.1
                .ok_or_else(|| format!("нет реализации метода {direct}"))?,
        };
        if self.indexes.contains_key(&target.owner) { self.add_method(target.clone(),classes)?; }
        classes.get_mut(&requested.owner).expect("проверенный владелец метода")
            .dispatch.entry(requested.clone()).or_default().insert(receiver.clone(),target);
        Ok(())
    }

    // JVMS §5.4.3.3–4. Потомок, повторно объявивший метод абстрактным,
    // также закрывает реализацию предка. Одинаковый корень ромба встречается
    // в ancestors один раз. Несвязанные реализации считаем конфликтом.
    fn inherited(&self, key: &Member, classes: &Classes) -> Result<(bool,Option<Member>)> {
        let mut hidden = BTreeSet::new();
        let mut declared = false;
        let mut selected = None;
        for owner in classes[&key.owner].ancestors.iter().rev() {
            if hidden.contains(owner) { continue; }
            let Some(index) = self.indexes.get(owner) else { continue };
            let candidate = Member { owner: owner.clone(), ..key.clone() };
            let concrete = index.public_instance(&candidate);
            if !concrete && !index.abstract_method(&candidate) { continue; }
            declared = true;
            hidden.extend(classes[owner].ancestors.iter().cloned());
            if concrete && selected.replace(candidate).is_some() {
                return Err(format!("неоднозначный метод интерфейса {key}"));
            }
        }
        Ok((declared,selected))
    }
}
