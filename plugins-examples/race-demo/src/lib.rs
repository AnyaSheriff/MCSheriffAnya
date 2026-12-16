//! Пример доверенного модуля. Меню открывается для клиента с поддержкой
//! fourlegacy:state_v1. Пример запоминает выбор, характеристики игрока не меняет.
use mcsa_sdk::{Plugin, race_menu::{Clan, Guest, Menu, Race}, storage};

struct Demo;
impl Plugin for Demo {}

const CLAN: &str = "coast";
const RACES: [(&str, &str, &str, &str); 2] = [
    ("keeper", "Смотритель", "lantern", "Поддерживает огонь на маяке."),
    ("pilot", "Лоцман", "compass", "Знает безопасный путь между рифами."),
];

impl Guest for Demo {
    fn on_race_menu(uuid: String, _name: String, choice: Option<(String, String)>) -> Option<Menu> {
        let path = format!("{uuid}.race");
        let mut selected = storage::read(&path).ok()?.map(String::from_utf8).transpose().ok()?;
        let mut notice = String::new();
        if selected.is_none() && let Some((clan, race)) = choice {
            let (_, name, _, _) = RACES.iter().find(|row| clan == CLAN && row.0 == race)?;
            storage::write(&path, race.as_bytes()).ok()?;
            notice = format!("Выбрана раса «{name}»");
            selected = Some(race);
        }
        Some(Menu {
            clans: vec![Clan {
                id: CLAN.into(), name: "Побережье".into(),
                description: vec!["Жители приморского города".into()],
            }],
            races: RACES.into_iter().map(|(id, name, icon, text)| Race {
                id: id.into(), clan: CLAN.into(), name: name.into(),
                category: "Житель".into(), icon: icon.into(), description: vec![text.into()],
                health: 20.0, armor: 0.0, speed: 0.1, scale: 1.0,
            }).collect(),
            open: selected.is_none(),
            profile: selected.map(|race| (CLAN.into(), race)),
            notice, editing: false,
        })
    }
}

mcsa_sdk::export_plugin!(Demo);
mcsa_sdk::race_menu::export!(Demo with_types_in mcsa_sdk::race_menu);
