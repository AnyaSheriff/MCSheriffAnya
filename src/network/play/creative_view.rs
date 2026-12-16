//! Запись из творческого меню 1.21.11 в мире 26.3.
//! Изменение обычной ячейки не должно портить новые блоки в других ячейках.

use super::{Cursor, GAME_MODE_CREATIVE, PlayerState, inventory, read_slot};
use crate::gameplay_catalog::{Catalog, Profile};
use mcsa_protocol::{JavaVersion, content::IdSpace, ids::RegistryKind};

pub(super) fn allows(payload: &[u8], player: &PlayerState, catalog: Catalog) -> bool {
    let legacy = Catalog::new(Profile::Java26_1_2);
    if legacy.validate_inventory(&player.inventory).is_ok() {
        return true;
    }

    let target = JavaVersion::V1_21_11;
    if player.net.command_protocol != target.protocol() || catalog.profile() != Profile::Preview26_3
        || player.game_mode != GAME_MODE_CREATIVE || player.window.is_some()
        || player.inventory.cursor().is_some() || !player.inventory.retained_stacks().is_empty()
    {
        return false;
    }
    let mut cursor = Cursor::new(payload);
    let Some(slot) = cursor.u16().map(i32::from) else { return false; };
    // Вне обычных ячеек (включая выброс −1) происхождение стопки неизвестно.
    if !(inventory::FIRST_MAIN..=inventory::OFFHAND).contains(&slot) {
        return false;
    }
    let Some((replacement, true)) = read_slot(&mut cursor) else { return false; };
    if cursor.offset != payload.len() || (replacement.is_none() && payload[2..] != [0]) {
        return false;
    }
    let current = player.inventory.slot(slot);
    if current.is_some_and(|s| s.data.is_some() || s.tnt.is_some() || legacy.validate_stack(&s).is_err())
        || replacement.is_some_and(|s| legacy.validate_stack(&s).is_err() || catalog.validate_stack(&s).is_err())
    {
        return false;
    }

    let codec = catalog.content_codec();
    let wire = |id: i32| {
        codec.map(RegistryKind::Item, IdSpace::Canonical, IdSpace::Wire(target), id.try_into().ok()?).ok()
    };
    let changed = [current, replacement].into_iter().flatten();
    // Отклоняем и запись двойника в свободную ячейку, и попытку стереть
    // реальный предмет при обмене, где оба предмета выглядят одинаково.
    for stack in player.inventory.slots().iter().flatten() {
        if legacy.validate_stack(stack).is_ok() {
            continue;
        }
        if stack.data.is_some() || stack.tnt.is_some() || catalog.validate_stack(stack).is_err() {
            return false;
        }
        let Some(alias) = wire(stack.item) else { return false; };
        if changed.clone().any(|s| wire(s.item).is_none_or(|id| id == alias)) {
            return false;
        }
    }
    true
}
