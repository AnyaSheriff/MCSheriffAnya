//! Необязательный экспорт доверенного модуля. Формат меню получен при
//! сетевой проверке клиента 1.21.11 и сервера с FourLegacy в изоляции.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Weak;
use serde_json::json;

wasmtime::component::bindgen!({
    path: "wit/mcsa-api.wit",
    world: "race-menu-extension",
});
use exports::mcsa::api::race_menu::Menu;

pub(crate) type Choice = (String, String);
pub(super) type Callback = wasmtime::component::TypedFunc<(String, String, Option<Choice>), (Option<Menu>,)>;

pub(crate) enum Request {
    Open,
    Select(Weak<()>, Choice),
}

pub(crate) struct Reply {
    pub owner: Weak<()>,
    pub json: String,
    /// Предложенные клиенту пары и соответствующие им постоянные ID рас модуля.
    pub offered: BTreeMap<Choice, String>,
}

pub(crate) fn valid_id(id: &str) -> bool {
    (1..=48).contains(&id.len()) &&
        id.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
}

fn text(value: &str, max: usize) -> bool {
    value.len() <= max && !value.chars().any(char::is_control)
}

fn labels(name: &str, description: &[String]) -> bool {
    !name.is_empty() && text(name, 128) && description.len() <= 16
        && description.iter().all(|line| text(line, 256))
}

impl Reply {
    /// В select_v1 нет номера меню. После повторного открытия выдаём новые
    /// короткие ID, чтобы задержанный клик не попал к другому владельцу.
    /// В первом окне сохраняем обычные ID, кроме зарезервированной группы.
    pub(crate) fn for_window(mut self, serial: u64) -> Option<Self> {
        if self.offered.is_empty()
            || (serial == 0 && !self.offered.keys().any(|(_, id)| id.starts_with("mcsa_")))
        {
            return Some(self);
        }
        let mut state: serde_json::Value = serde_json::from_str(&self.json).ok()?;
        let mut keys = BTreeMap::new();
        for (index, race) in state.get_mut("races")?.as_array_mut()?.iter_mut().enumerate() {
            let clan = race.get("clan")?.as_str()?.to_owned();
            let id = race.get("id")?.as_str()?.to_owned();
            let key = format!("mcsa_{serial:x}_{index:x}");
            keys.insert((clan, key.clone()), id);
            race["id"] = key.into();
        }
        if let Some(profile) = state.get_mut("profile") {
            let clan = profile.get("clan")?.as_str()?;
            let race = profile.get("race")?.as_str()?;
            let ((_, key), _) = keys.iter().find(|((c, _), r)| c == clan && r.as_str() == race)?;
            profile["race"] = key.clone().into();
        }
        self.offered = keys;
        self.json = state.to_string();
        (self.json.len() <= 32_767).then_some(self)
    }

    /// Клиент получает только проверенные поля. Выбирать разрешено только
    /// пару из текущего открытого окна, без клиентских атрибутов или UUID.
    pub(super) fn from_menu(owner: Weak<()>, player: &str, menu: Menu) -> Option<Self> {
        if !(1..=16).contains(&menu.clans.len()) || !(1..=96).contains(&menu.races.len())
            || !text(&menu.notice, 512) || (menu.editing && (!menu.open || menu.profile.is_none()))
        {
            return None;
        }
        let mut ids = BTreeSet::new();
        let mut clans = Vec::new();
        for clan in &menu.clans {
            if !valid_id(&clan.id) || !ids.insert(&clan.id) || !labels(&clan.name, &clan.description) {
                return None;
            }
            clans.push(json!({"id": clan.id, "name": clan.name, "description": clan.description}));
        }
        let mut offered = BTreeMap::new();
        let mut races = Vec::new();
        for race in &menu.races {
            if !valid_id(&race.id) || !ids.contains(&race.clan)
                || offered.insert((race.clan.clone(), race.id.clone()), race.id.clone()).is_some()
                || !labels(&race.name, &race.description) || !text(&race.category, 128)
                || !valid_id(&race.icon) || !(0.0..=1024.0).contains(&race.health)
                || !(0.0..=1024.0).contains(&race.armor) || !(0.0..=1024.0).contains(&race.speed)
                || !(0.0625..=16.0).contains(&race.scale)
            {
                return None;
            }
            races.push(json!({
                "id": race.id, "clan": race.clan, "name": race.name, "category": race.category,
                "icon": race.icon, "description": race.description, "health": race.health,
                "armor": race.armor, "speed": race.speed, "scale": race.scale,
                "abilities": [], "art": {"portrait": "villager", "profession": "", "tint": 0x80b9cb,
                    "particle": "none", "motion": "idle", "hand": "", "model": ""}
            }));
        }
        let mut state = json!({
            "clans": clans, "races": races, "notice": menu.notice,
            "open": menu.open, "editing": menu.editing
        });
        if let Some(selected) = menu.profile {
            if !offered.contains_key(&selected) { return None; }
            state["profile"] = json!({
                "clan": selected.0, "race": selected.1, "name": player,
                "changedAt": 0, "clanChangedAt": 0, "lastSeen": 0
            });
        }
        if !menu.open { offered.clear(); }
        let json = state.to_string();
        (json.len() <= 32_767).then_some(Self { owner, json, offered })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::exports::mcsa::api::race_menu::{Clan, Race};

    fn example() -> Menu {
        Menu {
            clans: vec![Clan { id: "blue".into(), name: "Синий".into(), description: vec![] }],
            races: vec![Race {
                id: "lake".into(), clan: "blue".into(), name: "Озеро".into(),
                category: "Вода".into(), icon: "water_bucket".into(), description: vec![],
                health: 20.0, armor: 0.0, speed: 0.1, scale: 1.0,
            }],
            profile: None, notice: String::new(), open: true, editing: false,
        }
    }

    #[test]
    fn reissued_window_keys_do_not_change_the_saved_profile_or_collide_with_module_ids() {
        for id in ["lake", "mcsa_1_0"] {
            let render = |n| {
                let mut menu = example();
                menu.editing = true;
                menu.races[0].id = id.to_owned();
                menu.profile = Some(("blue".into(), id.to_owned()));
                Reply::from_menu(Weak::new(), "Tester", menu).unwrap().for_window(n).unwrap()
            };
            let first = render(0);
            let second = render(1);
            let third = render(2);
            let key = second.offered.keys().next().unwrap();
            assert!(!first.offered.contains_key(key) && !third.offered.contains_key(key));
            assert_eq!(second.offered[key], id);
            let state: serde_json::Value = serde_json::from_str(&second.json).unwrap();
            assert_eq!(state["races"][0]["id"], key.1);
            assert_eq!(state["profile"]["race"], key.1);
        }
    }

    #[test]
    fn race_menu_rejects_bad_or_oversized_module_output() {
        let render = |menu| Reply::from_menu(Weak::new(), "Tester", menu);
        assert_eq!(render(example()).unwrap().offered.len(), 1);
        let mut menu = example();
        menu.races[0].clan = "other".into();
        assert!(render(menu).is_none());
        let mut menu = example();
        menu.races.push(example().races.pop().unwrap());
        assert!(render(menu).is_none());
        let mut menu = example();
        menu.races[0].speed = f64::NAN;
        assert!(render(menu).is_none());
        let mut menu = example();
        menu.profile = Some(("blue".into(), "other".into()));
        assert!(render(menu).is_none());
        let mut menu = example();
        for i in 0..10 {
            let mut race = example().races.pop().unwrap();
            race.id = format!("lake_{i}");
            race.description = vec!["x".repeat(256); 16];
            menu.races.push(race);
        }
        assert!(render(menu).is_none());
    }
}
