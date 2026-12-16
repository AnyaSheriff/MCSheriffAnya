// Minecraft Wiki, Stonecutter: «one ingredient»; stairs 1, slabs 2.
// Таблица семейств из раздела Cutting, предметы из наших таблиц.
// [проверить] порядок кнопок и полный набор рецептов записью vanilla.
use std::sync::OnceLock;

use mcsa_protocol::{JavaVersion, content::{ContentCodec, IdSpace}, ids::RegistryKind};

use crate::{blocks, gameplay_catalog::{Catalog, Profile}, inventory::Stack};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Recipe { pub input: i32, pub output: i32, pub count: i32 }
pub fn recipes() -> &'static [Recipe] {
    static ALL: OnceLock<Vec<Recipe>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Vec::new();
        let mut add = |input: &str, output: &str, count| {
            if let (Some(input),Some(output)) = (blocks::item_named(input), blocks::item_named(output)) {
                all.push(Recipe {input,output,count});
            }
        };
        for (input, families) in [
            ("stone", "stone stone_brick"), ("stone_bricks", "stone_brick"),
            ("cobblestone", "cobblestone"), ("mossy_cobblestone", "mossy_cobblestone"),
            ("mossy_stone_bricks", "mossy_stone_brick"),
            ("andesite", "andesite polished_andesite"), ("polished_andesite", "polished_andesite"),
            ("diorite", "diorite polished_diorite"), ("polished_diorite", "polished_diorite"),
            ("granite", "granite polished_granite"), ("polished_granite", "polished_granite"),
            ("sandstone", "sandstone cut_sandstone"), ("cut_sandstone", "cut_sandstone"), ("smooth_sandstone", "smooth_sandstone"),
            ("red_sandstone", "red_sandstone cut_red_sandstone"), ("cut_red_sandstone", "cut_red_sandstone"), ("smooth_red_sandstone", "smooth_red_sandstone"),
            ("bricks", "brick"), ("mud_bricks", "mud_brick"), ("resin_bricks", "resin_brick"),
            ("nether_bricks", "nether_brick"), ("red_nether_bricks", "red_nether_brick"),
            ("quartz_block", "quartz"), ("smooth_quartz", "smooth_quartz"),
            ("purpur_block", "purpur"), ("purpur_pillar", "purpur"), ("smooth_stone", "smooth_stone"),
            ("prismarine", "prismarine"), ("prismarine_bricks", "prismarine_brick"), ("dark_prismarine", "dark_prismarine"),
            ("end_stone", "end_stone_brick"), ("end_stone_bricks", "end_stone_brick"),
            ("blackstone", "blackstone polished_blackstone polished_blackstone_brick"),
            ("polished_blackstone", "polished_blackstone polished_blackstone_brick"), ("polished_blackstone_bricks", "polished_blackstone_brick"),
            ("cobbled_deepslate", "cobbled_deepslate polished_deepslate deepslate_brick deepslate_tile"),
            ("polished_deepslate", "polished_deepslate deepslate_brick deepslate_tile"),
            ("deepslate_bricks", "deepslate_brick deepslate_tile"), ("deepslate_tiles", "deepslate_tile"),
            ("tuff", "tuff polished_tuff tuff_brick"), ("polished_tuff", "polished_tuff tuff_brick"), ("tuff_bricks", "tuff_brick"),
        ] {
            for family in families.split_whitespace() {
                for (suffix,count) in [("stairs",1),("slab",2),("wall",1)] { add(input,&format!("{family}_{suffix}"),count); }
            }
        }
        for (input, outputs) in [
            ("stone","stone_bricks chiseled_stone_bricks"),("stone_bricks","chiseled_stone_bricks"),
            ("andesite","polished_andesite"),("diorite","polished_diorite"),("granite","polished_granite"),
            ("sandstone","cut_sandstone chiseled_sandstone"),("red_sandstone","cut_red_sandstone chiseled_red_sandstone"),
            ("quartz_block","quartz_pillar quartz_bricks chiseled_quartz_block"),("end_stone","end_stone_bricks"),
            ("nether_bricks","chiseled_nether_bricks"),("resin_bricks","chiseled_resin_bricks"),
            ("blackstone","polished_blackstone polished_blackstone_bricks chiseled_polished_blackstone"),
            ("polished_blackstone","polished_blackstone_bricks chiseled_polished_blackstone"),
            ("cobbled_deepslate","polished_deepslate deepslate_bricks deepslate_tiles chiseled_deepslate"),
            ("polished_deepslate","deepslate_bricks deepslate_tiles"),("deepslate_bricks","deepslate_tiles"),
            ("tuff","polished_tuff tuff_bricks chiseled_tuff chiseled_tuff_bricks"),
            ("polished_tuff","tuff_bricks chiseled_tuff_bricks"),("tuff_bricks","chiseled_tuff_bricks"),
        ] { for output in outputs.split_whitespace() { add(input,output,1); } }
        for wax in ["","waxed_"] { for age in ["","exposed_","weathered_","oxidized_"] {
            let block = format!("{wax}{age}{}",if age.is_empty() {"copper_block"} else {"copper"});
            let cut = format!("{wax}{age}cut_copper");
            add(&block,&cut,4);
            for (suffix,count) in [("stairs",4),("slab",8)] { add(&block,&format!("{cut}_{suffix}"),count); add(&cut,&format!("{cut}_{suffix}"),count/4); }
            add(&block,&format!("{wax}{age}chiseled_copper"),4);
            add(&cut,&format!("{wax}{age}chiseled_copper"),1);
            add(&block,&format!("{wax}{age}copper_grate"),4);
        } }
        all.sort_by_key(|r| (blocks::item_name(r.output).unwrap_or(""),r.input));
        all.dedup_by_key(|r| (r.input,r.output));
        all
    })
}
/// Камнерез для серы и киновари (вики, страницы Sulfur / Polished Sulfur / Sulfur Bricks и киноварь):
/// из базового блока — всё семейство, из полированного — полированные и кирпичные варианты,
/// из кирпичей — кирпичные; плиты по 2, остальное по 1. Резной — только из базового блока
/// (в Java «Polished → Chiseled» помечено «only BE»). Порядок проверен по
/// пакетам Update Recipes и кнопкам на оригинальном сервере 26.3.
pub fn mineral_recipes() -> &'static [Recipe] {
    use crate::gameplay_catalog::{BlockForm, SlabDescriptor, MINERALS};
    static ALL: OnceLock<Vec<Recipe>> = OnceLock::new();
    ALL.get_or_init(|| {
        let material = |row: &SlabDescriptor| if row.name.contains("sulfur") { "sulfur" } else { "cinnabar" };
        // 0 — базовый блок, 1 — полированный, 2 — кирпичи.
        let tier = |row: &SlabDescriptor| -> u8 {
            let name = row.name;
            if name.starts_with("polished_") { 1 } else if name.contains("brick") { 2 } else { 0 }
        };
        let shapes = |row: &SlabDescriptor| matches!(row.form, BlockForm::Full | BlockForm::Slab | BlockForm::Stairs | BlockForm::Wall);
        let mut all = Vec::new();
        for input in MINERALS.iter().filter(|row| row.form == BlockForm::Full && !row.name.starts_with("chiseled_")) {
            for output in MINERALS.iter().filter(|row| shapes(row) && material(row) == material(input)) {
                let chiseled = output.name.starts_with("chiseled_");
                let allowed = if chiseled { tier(input) == 0 } else { tier(output) >= tier(input) && output != input };
                if allowed {
                    all.push(Recipe { input: input.item, output: output.item, count: if output.form == BlockForm::Slab { 2 } else { 1 } });
                }
            }
        }
        // Официальный порядок — по имени рецепта «<результат>_from_<вход>_stonecutting»
        // (наблюдение probe_poplar_777.py: declare_recipes).
        let name = |item: i32| crate::gameplay_catalog::MINERALS.iter().find(|row| row.item == item).map_or("", |row| row.name);
        all.sort_by_key(|r| format!("{}_from_{}_stonecutting", name(r.output), name(r.input)));
        all
    })
}

/// В 26.3 обычные камень и глубинный сланец дают всё семейство колотых
/// блоков. Взято из наблюдения Update Recipes, затем проверено щелчками.
fn stone_families_26_3() -> Vec<Recipe> {
    let item = |name| blocks::item_named(name).expect("известный материал камнереза");
    let pillar = item("purpur_pillar");
    let mut all: Vec<_> = recipes().iter().copied().filter(|r| r.input != pillar).collect();
    for (source, rough) in [("stone", "cobblestone"), ("deepslate", "cobbled_deepslate")] {
        let input = item(source);
        let output = item(rough);
        all.push(Recipe { input, output, count: 1 });
        all.extend(recipes().iter().filter(|r| r.input == output).map(|r| Recipe { input, ..*r }));
    }
    all.push(Recipe { input: item("purpur_block"), output: pillar, count: 1 });
    // Учитываем суффикс названия рецепта. Например, chiseled_tuff_bricks
    // идёт перед chiseled_tuff_from_…, что меняет номер кнопки в окне.
    all.sort_by_cached_key(|r| {
        let name = blocks::item_name(r.output).expect("известный результат камнереза");
        (format!("{name}_from_"), r.input)
    });
    all
}

/// Номера кнопок зависят от профиля мира. Для старого профиля таблица прежняя.
pub fn recipes_for_catalog(catalog: crate::gameplay_catalog::Catalog) -> &'static [Recipe] {
    if catalog.profile() == crate::gameplay_catalog::Profile::Java26_1_2 { return recipes(); }
    static PREVIEW: OnceLock<Vec<Recipe>> = OnceLock::new();
    PREVIEW.get_or_init(|| {
        let mut all = stone_families_26_3();
        all.extend(crate::gameplay_catalog::CONCRETE_SLABS.iter().map(|row| Recipe { input: row.input_item, output: row.item, count: 2 }));
        // Ступени бетона 26.3: камнерез даёт 1 из 1 (наблюдение официального сервера); у шерсти камнереза нет.
        all.extend(crate::gameplay_catalog::CONCRETE_STAIRS.iter().map(|row| Recipe { input: row.input_item, output: row.item, count: 1 }));
        all.extend_from_slice(mineral_recipes());
        all
    })
}
pub fn choices(input: i32) -> Vec<&'static Recipe> { recipes().iter().filter(|r| r.input == input).collect() }
pub fn choices_for_catalog(catalog: crate::gameplay_catalog::Catalog, input: i32) -> Vec<&'static Recipe> {
    if catalog.profile() == crate::gameplay_catalog::Profile::Java26_1_2 { return choices(input); }
    recipes_for_catalog(catalog).iter().filter(|r| r.input == input).collect()
}
pub fn result(input: Option<Stack>, selected: i32) -> Option<Stack> {
    let recipe = *choices(input?.item).get(usize::try_from(selected).ok()?)?;
    Some(Stack::new(recipe.output,recipe.count))
}
/// selected — кнопка среди рецептов текущего входа, не глобальный номер.
pub fn result_for_catalog(catalog: crate::gameplay_catalog::Catalog, input: Option<Stack>, selected: i32) -> Option<Stack> {
    if catalog.profile() == crate::gameplay_catalog::Profile::Java26_1_2 { return result(input, selected); }
    let recipe = *choices_for_catalog(catalog, input?.item).get(usize::try_from(selected).ok()?)?;
    Some(Stack::new(recipe.output, recipe.count))
}
// Update Recipes, minecraft-data 26.1 protocol.json: IDSet, SlotDisplay.
pub fn recipe_packet() -> Vec<u8> { packet(recipes()) }
pub fn recipe_packet_for_catalog(catalog: crate::gameplay_catalog::Catalog) -> Vec<u8> {
    if catalog.profile() == crate::gameplay_catalog::Profile::Java26_1_2 { return recipe_packet(); }
    packet(recipes_for_catalog(catalog))
}
/// None означает общий список, Some — список для конкретного входа с заменой
/// внешнего вида. Вход без своих рецептов тоже может вытеснять ложные кнопки.
pub(crate) fn recipe_focus_key(catalog: Catalog, target: JavaVersion, input: Option<i32>) -> Option<i32> {
    if catalog.profile() != Profile::Preview26_3 || target != JavaVersion::V1_21_11 {
        return None;
    }
    let input = input?;
    let codec = catalog.content_codec();
    let wire = wire_item(codec, target, input)?;
    let reversible = canonical_item(codec, target, wire);
    if reversible == Some(input) {
        return None;
    }
    recipes_for_catalog(catalog).iter()
        .any(|recipe| recipe.input == input || Some(recipe.input) == reversible)
        .then_some(input)
}

/// Тело внутреннего Update Recipes для обычного маршрута перевода 774.
/// Сохраняет порядок кнопок внутри исходного предмета. Когда видимые ID
/// совпадают, клиент получает рецепты только одного исходного предмета.
pub(crate) fn recipe_packet_for_client(catalog: Catalog, target: JavaVersion, input: Option<i32>) -> Vec<u8> {
    if catalog.profile() != Profile::Preview26_3 || target != JavaVersion::V1_21_11 {
        return recipe_packet_for_catalog(catalog);
    }

    let codec = catalog.content_codec();
    let focus = recipe_focus_key(catalog, target, input);
    let focus_wire = focus.and_then(|id| wire_item(codec, target, id));
    let visible: Vec<_> = recipes_for_catalog(catalog).iter().copied().filter(|recipe| {
        let Some(wire) = wire_item(codec, target, recipe.input) else { return false; };
        if focus_wire == Some(wire) {
            return focus == Some(recipe.input);
        }
        canonical_item(codec, target, wire) == Some(recipe.input)
    }).collect();
    packet(&visible)
}

fn wire_item(codec: ContentCodec, target: JavaVersion, item: i32) -> Option<u32> {
    codec.map(RegistryKind::Item, IdSpace::Canonical, IdSpace::Wire(target), item.try_into().ok()?).ok()
}

fn canonical_item(codec: ContentCodec, target: JavaVersion, item: u32) -> Option<i32> {
    codec.map(RegistryKind::Item, IdSpace::Wire(target), IdSpace::Canonical, item).ok()?.try_into().ok()
}

fn packet(recipes: &[Recipe]) -> Vec<u8> {
    use crate::network::varint::encode_varint;
    let mut out=encode_varint(0x85); out.extend(encode_varint(0));
    out.extend(encode_varint(recipes.len() as i32));
    for r in recipes {
        for v in [2,r.input,5,r.output,r.count,0,0] { out.extend(encode_varint(v)); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cutting_yields_and_invalid_inputs() {
        for (input, output, count) in [("stone","stone_slab",2),("stone","stone_stairs",1),("copper_block","cut_copper_slab",8)] {
            let input=blocks::item_named(input).unwrap(); let output=blocks::item_named(output).unwrap();
            assert!(choices(input).iter().any(|r|r.output==output&&r.count==count));
        }
        assert!(choices(blocks::item_named("oak_planks").unwrap()).is_empty());
        assert!(result(None,0).is_none());
        assert!(recipes().iter().all(|r|r.count>0));
    }
    #[test]
    fn profile_rows_preserve_legacy_packet_and_unchanged_input_groups() {
        use crate::gameplay_catalog::{Catalog, Profile};
        let base = Catalog::new(Profile::Java26_1_2);
        let preview = Catalog::new(Profile::Preview26_3);
        let extended = recipes_for_catalog(preview);
        // +4 камень, +17 сланец, +1 пурпурный блок, −2 колонна.
        let ordinary = recipes().len() + 20;
        assert_eq!(extended.len(), ordinary + crate::gameplay_catalog::CONCRETE_SLABS.len() + crate::gameplay_catalog::CONCRETE_STAIRS.len() + mineral_recipes().len());
        assert_eq!(recipe_packet_for_catalog(base), recipe_packet());
        for recipe in recipes() {
            if !matches!(blocks::item_name(recipe.input), Some("stone" | "tuff" | "blackstone" | "purpur_pillar" | "purpur_block")) {
                assert_eq!(choices_for_catalog(preview, recipe.input), choices(recipe.input));
            }
        }
        assert_eq!(choices_for_catalog(base, 615).len(), 0);
        assert_eq!(choices_for_catalog(preview, 615), vec![&extended[ordinary], &extended[ordinary + crate::gameplay_catalog::CONCRETE_SLABS.len()]]);
    }

    #[test]
    fn original_26_3_stone_families_use_the_observed_buttons() {
        let preview = Catalog::new(Profile::Preview26_3);
        let id = |name| blocks::item_named(name).unwrap();
        for (input, total, button, output, count) in [
            ("stone", 11, 1, "cobblestone", 1),
            ("stone", 11, 2, "cobblestone_slab", 2),
            ("stone", 11, 3, "cobblestone_stairs", 1),
            ("stone", 11, 4, "cobblestone_wall", 1),
            ("stone", 11, 9, "stone_slab", 2),
            ("deepslate", 17, 0, "chiseled_deepslate", 1),
            ("deepslate", 17, 2, "cobbled_deepslate_slab", 2),
            ("deepslate", 17, 16, "polished_deepslate_wall", 1),
            ("purpur_block", 3, 0, "purpur_pillar", 1),
            ("tuff", 13, 0, "chiseled_tuff_bricks", 1),
            ("blackstone", 12, 4, "polished_blackstone_brick_slab", 2),
        ] {
            assert_eq!(choices_for_catalog(preview, id(input)).len(), total, "{input}");
            assert_eq!(result_for_catalog(preview, Some(Stack::new(id(input), 1)), button),
                       Some(Stack::new(id(output), count)), "{input} / {button}");
        }
        assert!(choices_for_catalog(preview, id("purpur_pillar")).is_empty());
        assert_eq!(choices(id("stone")).len(), 7);
        assert!(choices(id("deepslate")).is_empty());
    }

    #[test]
    fn preview_selection_uses_local_button_and_base_cannot_cut_new_slab() {
        use crate::gameplay_catalog::{Catalog, Profile};
        let base = Catalog::new(Profile::Java26_1_2);
        let preview = Catalog::new(Profile::Preview26_3);
        let input = Some(Stack::new(615, 3));
        assert_eq!(result_for_catalog(preview, input, 0), Some(Stack::new(crate::gameplay_catalog::WHITE_SLAB_ITEM, 2)));
        for selected in [-1, 2, recipes().len() as i32, i32::MAX] {
            assert!(result_for_catalog(preview, input, selected).is_none());
        }
        assert!(result_for_catalog(base, input, 0).is_none());
        assert!(result_for_catalog(preview, None, 0).is_none());
        assert!(result_for_catalog(preview, Some(Stack::new(crate::gameplay_catalog::WHITE_SLAB_ITEM, 1)), 0).is_none());
    }

    #[test]
    fn each_color_has_one_own_cut_and_keeps_native_choices() {
        use crate::gameplay_catalog::{Catalog, Profile, CONCRETE_SLABS};
        let preview = Catalog::new(Profile::Preview26_3);
        let base = Catalog::new(Profile::Java26_1_2);
        for (index, row) in CONCRETE_SLABS.iter().enumerate() {
            let choices = choices_for_catalog(preview, row.input_item);
            assert_eq!(choices.len(), 2, "плита (кнопка 0) и ступени (кнопка 1)");
            assert_eq!(choices[0].output, row.item);
            let stairs = &crate::gameplay_catalog::CONCRETE_STAIRS[index];
            assert_eq!(choices[1].output, stairs.item);
            assert_eq!(result_for_catalog(preview, Some(Stack::new(row.input_item, 1)), 1), Some(Stack::new(stairs.item, 1)));
            assert!(result_for_catalog(base, Some(Stack::new(row.input_item, 1)), 1).is_none());
            assert_eq!(result_for_catalog(preview, Some(Stack::new(row.input_item, 1)), 0), Some(Stack::new(row.item, 2)));
            assert!(result_for_catalog(base, Some(Stack::new(row.input_item, 1)), 0).is_none());
            assert!(result_for_catalog(preview, Some(Stack::new(row.input_item, 1)), 2).is_none());
        }
    }

}


#[cfg(test)]
mod wool_cut_refusal_tests {
    use super::*;
    #[test]
    fn wool_inputs_and_slabs_have_no_stonecutter_result() {
        use crate::gameplay_catalog::{Catalog, Profile, WOOL_SLABS};
        for profile in [Profile::Java26_1_2, Profile::Preview26_3] {
            let catalog = Catalog::new(profile);
            for row in &WOOL_SLABS {
                for input in [row.input_item, row.item] {
                    assert!(choices_for_catalog(catalog, input).is_empty());
                    for button in [-1, 0, 1, i32::MAX] {
                        assert!(result_for_catalog(catalog, Some(Stack::new(input, 64)), button).is_none());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod projected_recipe_tests {
    use super::*;
    use crate::network::packet::decode_varint;

    const PREVIEW: Catalog = Catalog::new(Profile::Preview26_3);
    const CLIENT: JavaVersion = JavaVersion::V1_21_11;

    fn item(name: &str) -> i32 {
        PREVIEW.item_named(name).unwrap().unwrap()
    }

    fn translated_rows(input: Option<i32>) -> Vec<Recipe> {
        let body = recipe_packet_for_client(PREVIEW, CLIENT, input);
        let context = mcsa_protocol::wire::Context {
            items: mcsa_protocol::items::Context { content: PREVIEW.content_codec(), ..Default::default() },
            ..Default::default()
        };
        let translated = mcsa_protocol::client_774::clientbound(&mut Default::default(), &body, context).unwrap();
        let mut bytes = translated.as_ref();
        let mut varint = || {
            let (value, used) = decode_varint(bytes).unwrap();
            bytes = &bytes[used..];
            value
        };
        varint(); // packet ID
        assert_eq!(varint(), 0); // item sets
        let count = varint();
        let rows = (0..count).map(|_| {
            assert_eq!(varint(), 2); // IDSet из одного предмета.
            let input = varint();
            assert_eq!(varint(), 3); // SlotDisplay.ItemStack.
            let count = varint();
            let output = varint();
            assert_eq!(varint(), 0);
            assert_eq!(varint(), 0);
            Recipe { input, output, count }
        }).collect();
        assert!(bytes.is_empty());
        rows
    }

    fn expected_rows(input: i32) -> Vec<Recipe> {
        let wire = |id| wire_item(PREVIEW.content_codec(), CLIENT, id).unwrap() as i32;
        choices_for_catalog(PREVIEW, input).into_iter().map(|recipe| Recipe {
            input: wire(recipe.input),
            output: wire(recipe.output),
            count: recipe.count,
        }).collect()
    }

    #[test]
    fn stone_and_projected_minerals_show_only_the_current_inputs_buttons() {
        let stone = item("stone");
        let sulfur = item("sulfur");
        let cinnabar = item("cinnabar");
        let sterile = item("potent_sulfur");
        let stone_wire = wire_item(PREVIEW.content_codec(), CLIENT, stone).unwrap() as i32;

        let baseline = translated_rows(None);
        assert_eq!(baseline, translated_rows(Some(stone)));
        assert_eq!(recipe_focus_key(PREVIEW, CLIENT, Some(stone)), None);
        let ordinary_stone: Vec<_> = baseline.iter().copied().filter(|recipe| recipe.input == stone_wire).collect();
        assert_eq!(ordinary_stone, expected_rows(stone));
        assert!(!ordinary_stone.is_empty());

        for focused in [sulfur, cinnabar, sterile] {
            assert_eq!(recipe_focus_key(PREVIEW, CLIENT, Some(focused)), Some(focused));
            assert_eq!(wire_item(PREVIEW.content_codec(), CLIENT, focused), Some(stone_wire as u32));
            let focused_rows = translated_rows(Some(focused));
            let focused_choices: Vec<_> = focused_rows.iter().copied().filter(|recipe| recipe.input == stone_wire).collect();
            assert_eq!(focused_choices, expected_rows(focused));
            assert_eq!(
                focused_rows.iter().filter(|recipe| recipe.input != stone_wire).collect::<Vec<_>>(),
                baseline.iter().filter(|recipe| recipe.input != stone_wire).collect::<Vec<_>>(),
            );
        }
        assert!(expected_rows(sterile).is_empty());
    }

    #[test]
    fn lossless_concrete_inputs_keep_projected_outputs_and_button_order() {
        let baseline = translated_rows(None);
        for concrete in crate::gameplay_catalog::CONCRETE_SLABS {
            let input = concrete.input_item;
            assert_eq!(recipe_focus_key(PREVIEW, CLIENT, Some(input)), None);
            let wire = wire_item(PREVIEW.content_codec(), CLIENT, input).unwrap() as i32;
            let visible: Vec<_> = baseline.iter().copied().filter(|recipe| recipe.input == wire).collect();
            assert_eq!(visible, expected_rows(input));
            assert_eq!(visible.iter().map(|recipe| recipe.count).collect::<Vec<_>>(), [2, 1]);
        }
    }

    #[test]
    fn native_and_nonpreview_declarations_keep_their_original_bytes() {
        for (catalog, target) in [
            (PREVIEW, JavaVersion::V26_3),
            (PREVIEW, JavaVersion::V26_1_2),
            (Catalog::new(Profile::Java26_1_2), CLIENT),
        ] {
            let focus = Some(item("sulfur"));
            assert_eq!(recipe_focus_key(catalog, target, focus), None);
            assert_eq!(recipe_packet_for_client(catalog, target, focus), recipe_packet_for_catalog(catalog));
        }
    }
}
