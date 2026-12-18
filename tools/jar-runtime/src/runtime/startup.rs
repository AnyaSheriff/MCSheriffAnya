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
}

impl FabricStartup {
    pub fn translate(bytes: &[u8]) -> Result<Self> {
        let plugin = Plugin::translate(Kind::Fabric, bytes, 0, 0, &[])?;
        let container = plugin.fabric_mod().ok_or("нет описания мода Fabric")?;
        Ok(Self { plugin, container, budget: Budget::default(), next: 0, pending: vec![] })
    }

    pub fn container(&self) -> &FabricMod { &self.container }
    pub fn commands(&self) -> &[crate::Command] { self.plugin.commands() }

    fn set_peers(&mut self, peers: Arc<[FabricMod]>) -> Result<()> {
        if !peers.contains(&self.container) { return Err("нет текущего мода в списке".into()); }
        self.plugin.update_mods(peers);
        Ok(())
    }

    /// До мира хозяину отдаются только записи журнала. Сообщения игрокам
    /// останутся отложенными до успешного запуска и проверки команд.
    pub fn advance(&mut self, phase: FabricPhase, peers: Arc<[FabricMod]>) -> Result<Vec<String>> {
        if FabricPhase::BEFORE_WORLD.get(self.next) != Some(&phase) {
            return Err("нарушен порядок запуска мода".into());
        }
        self.set_peers(peers)?;
        let next = self.next + 1;
        self.next = usize::MAX;
        let output = self.plugin.run_part(Input::default(), &mut self.budget, |run| {
            run.enabling = true;
            match phase {
                FabricPhase::Main => run.initialize_entries(|i| matches!(i, Init::Main)),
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
        self.set_peers(peers)?;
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
