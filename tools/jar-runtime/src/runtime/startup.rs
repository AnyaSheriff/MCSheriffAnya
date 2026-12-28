//! Общие точки входа всех модов предшествуют серверным.
//! https://wiki.fabricmc.net/documentation:entrypoint
//! Порядок разных модов в рамках одной фазы определяется хозяином.
use super::{Action, Arc, Budget, Hook, Init, Input, Kind, Output, Plugin, Result};
use crate::FabricMod;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FabricPhase { Main, Server, Commands, Starting }

impl FabricPhase {
    pub const BEFORE_WORLD: [Self; 4] = [Self::Main, Self::Server, Self::Commands, Self::Starting];
}

/// Однократная трансляция при холодном запуске. Снимки содержат только
/// описания модов. Все шаги расходуют один бюджет и используют одну кучу.
pub struct FabricStartup {
    plugin: Plugin,
    container: FabricMod,
    budget: Budget,
    next: usize,
    pending: Vec<Action>,
    io_locked: bool,
}

impl FabricStartup {
    pub fn translate(bytes: &[u8]) -> Result<Self> {
        Self::translate_with_libraries(bytes, &crate::Libraries::default())
    }

    pub fn translate_with_libraries(bytes: &[u8], libraries: &crate::Libraries) -> Result<Self> {
        let plugin = Plugin::translate(Kind::Fabric, bytes, 0, 0, &[], libraries)?;
        let container = plugin.fabric_mod().ok_or("нет описания мода Fabric")?;
        Ok(Self { plugin, container, budget: Budget::default(), next: 0, pending: vec![], io_locked: false })
    }

    /// После первой попытки запуска менять разрешения этого мода нельзя.
    pub fn set_io(&mut self, io: Option<Arc<dyn crate::GuestIo>>) -> Result<()> {
        if self.io_locked { return Err("этапы запуска Fabric уже начались".into()); }
        self.plugin.state.io = io;
        Ok(())
    }

    pub fn into_info(self) -> crate::Info { self.plugin.program.descriptor.info }
    pub fn container(&self) -> &FabricMod { &self.container }
    pub fn commands(&self) -> &[crate::Command] { self.plugin.commands() }

    /// До мира хозяину отдаются только записи журнала. Сообщения игрокам
    /// останутся отложенными до успешного запуска и проверки команд.
    pub fn advance(&mut self, phase: FabricPhase, peers: Arc<[FabricMod]>) -> Result<Vec<String>> {
        self.io_locked = true;
        if FabricPhase::BEFORE_WORLD.get(self.next) != Some(&phase) {
            return Err("нарушен порядок запуска мода".into());
        }
        self.plugin.update_mods(peers)?;
        let next = self.next + 1;
        self.next = usize::MAX;
        let output = self.plugin.run_part(Input::default(), &mut self.budget, |run| {
            run.enabling = true;
            match phase {
                FabricPhase::Main => {
                    run.initialize_observers()?;
                    run.initialize_entries(|i| matches!(i, Init::Main))
                }
                FabricPhase::Server => run.initialize_entries(|i| matches!(i, Init::Server | Init::Mod)),
                FabricPhase::Commands => run.fire(Hook::Commands),
                FabricPhase::Starting => run.fire(Hook::Starting),
            }
        })?;
        let mut logs = Vec::new();
        for action in output.actions {
            match action {
                Action::Log(text) => logs.push(text),
                other => self.pending.push(other),
            }
        }
        self.next = next;
        Ok(logs)
    }

    pub fn finish(mut self, peers: Arc<[FabricMod]>) -> Result<(Plugin, Output)> {
        if self.next != FabricPhase::BEFORE_WORLD.len() {
            return Err("мод ещё не прошёл ранние этапы запуска".into());
        }
        self.plugin.update_mods(peers)?;
        let mut output = self.plugin.run_part(Input::default(), &mut self.budget, |run| {
            run.enabling = true;
            run.fire(Hook::Start)?;
            run.fire(Hook::Started)
        })?;
        self.pending.append(&mut output.actions);
        output.actions = self.pending;
        Ok((self.plugin, output))
    }
}
