// Содержимое записей реестров, которые сервер отправляет в фазе Configuration.
//
// Раньше записи отправлялись без содержимого: клиент брал его из своего
// набора ресурсов minecraft:core, объявленного в Known Packs. Это работает
// только с клиентом ровно той же версии; клиент любой другой версии не
// находит у себя такие записи и отключается с ошибкой загрузки реестров.
// Поэтому содержимое задаёт сервер.
//
// Поля и их типы выписаны из документации форматов данных на minecraft.wiki
// для версии 26.1.2 (подробности и ссылки — tools/research/registry-entries.md).
// Значения, которых вики не приводит (пути к текстурам, ключи перевода),
// клиентом не проверяются: отсутствующая текстура даёт заглушку, неизвестный
// ключ перевода показывается как есть, отключения не происходит.

use crate::network::nbt::Compound;
#[path = "registry_transformers.rs"]
mod transformers;
pub use transformers::block_transformer;

/// Звук в виде вложенной записи: `{sound_id: "..."}`.
///
/// Звук можно задать и просто строкой, но тогда клиент ищет её в своём
/// реестре звуков и отключается, если не находит. Вложенная запись нигде
/// не ищется: нет звукового файла — клиент просто промолчит.
fn sound(id: &str) -> Compound {
    Compound::new().string("sound_id", id)
}

/// Текстовый кусочек с ключом перевода.
fn translate(key: &str) -> Compound {
    Compound::new().string("translate", key)
}

/// Набор звуков одного вида существа: одинаковые поля для взрослых и детёнышей.
fn sounds(entity: &str, fields: &[&str]) -> Compound {
    let mut out = Compound::new();

    for field in fields {
        // Имя звука получается из имени поля: `hurt_sound` -> `entity.pig.hurt`.
        let name = field.strip_suffix("_sound").unwrap_or(field);
        out = out.compound(field, sound(&format!("minecraft:entity.{}.{}", entity, name)));
    }

    out
}

/// Звуки существа: отдельно для взрослых, отдельно для детёнышей.
/// У детёнышей в игре свои звуковые файлы, но клиенту достаточно тех же:
/// он лишь проигрывает то, на что мы укажем.
fn adult_and_baby(entity: &str, fields: &[&str]) -> Compound {
    Compound::new()
        .compound("adult_sounds", sounds(entity, fields))
        .compound("baby_sounds", sounds(entity, fields))
}

/// Вариант внешности существа: текстура взрослого, текстура детёныша,
/// название модели и пустые условия выбора.
///
/// Условия выбора нужны клиенту только чтобы самому решать, какой вариант
/// показать при спавне. У нас это решает сервер, поэтому список пустой —
/// заодно это убирает ссылки на биомы, которых у нас нет.
fn variant(version: mcsa_protocol::JavaVersion, kind: &str, name: &str, model: Option<&str>) -> Compound {
    // Проверено по Configuration без известных наборов для 774 и 777.
    // Клиент 774 принимает новое имя при входе, но не находит текстуру при появлении моба.
    let legacy = version == mcsa_protocol::JavaVersion::V1_21_11;
    let asset = match (legacy, kind) {
        (true, "cat") => format!("minecraft:entity/cat/{name}"),
        (true, _) => format!("minecraft:entity/{kind}/{name}_{kind}"),
        (false, _) => format!("minecraft:entity/{kind}/{kind}_{name}"),
    };
    let mut out = Compound::new().string("asset_id", &asset);
    if !legacy && kind != "frog" {
        out = out.string("baby_asset_id", &format!("{asset}_baby"));
    }

    if let Some(model) = model {
        out = out.string("model", model);
    }

    out.empty_list("spawn_conditions")
}

/// Пластинки: звук, длина в секундах и сила сигнала для компаратора.
/// Длины взяты с вики (страница Music Disc) и округлены до секунды —
/// от них зависит только то, сколько проигрыватель выдаёт сигнал.
const JUKEBOX_SONGS: [(&str, f32, i32); 21] = [
    ("13", 178.0, 1),
    ("cat", 185.0, 2),
    ("blocks", 345.0, 3),
    ("chirp", 185.0, 4),
    ("far", 174.0, 5),
    ("mall", 197.0, 6),
    ("mellohi", 96.0, 7),
    ("stal", 150.0, 8),
    ("strad", 188.0, 9),
    ("ward", 251.0, 10),
    ("11", 71.0, 11),
    ("wait", 237.0, 12),
    ("pigstep", 148.0, 13),
    ("otherside", 195.0, 14),
    ("5", 178.0, 15),
    ("relic", 219.0, 14),
    ("creator", 176.0, 12),
    ("creator_music_box", 73.0, 11),
    ("precipice", 299.0, 13),
    ("tears", 175.0, 10),
    ("lava_chicken", 135.0, 9),
];

/// Длина песни в секундах и сила для сравнителя по имени записи
/// (`cat`, `11`); None — такой пластинки нет.
pub fn jukebox_song(name: &str) -> Option<(f32, u8)> {
    JUKEBOX_SONGS.iter().find(|(id, _, _)| *id == name).map(|&(_, length, comparator)| (length, comparator as u8))
}

/// Содержимое одной записи реестра. Возвращает None, если такой записи
/// у нас нет — тогда отправлять её нельзя.
pub fn entry(registry: &str, name: &str) -> Option<Compound> {
    entry_for(mcsa_protocol::wire::INTERNAL, registry, name)
}

/// Собственные определения для версии клиента; состав и порядок реестров
/// сохраняются. Изменения форматов: tools/research/registries-26.3.md.
pub fn entry_for(version: mcsa_protocol::JavaVersion, registry: &str, name: &str) -> Option<Compound> {
    if !matches!(version, mcsa_protocol::JavaVersion::V1_21_4 | mcsa_protocol::JavaVersion::V1_21_5 | mcsa_protocol::JavaVersion::V1_21_6 | mcsa_protocol::JavaVersion::V1_21_8 | mcsa_protocol::JavaVersion::V1_21_9 | mcsa_protocol::JavaVersion::V1_21_11 | mcsa_protocol::JavaVersion::V26_1_2 | mcsa_protocol::JavaVersion::V26_2 | mcsa_protocol::JavaVersion::V26_3) { return None; }
    let out = match registry {
        "minecraft:chat_type" => super::chat_types::entry(name)?,
        "minecraft:decorated_pot_pattern" if version == mcsa_protocol::JavaVersion::V26_3 => {
            crate::blocks::item_named(&format!("{name}_pottery_sherd"))?;
            // Wiki Decorated pot pattern definition oldid3826756.
            Compound::new().string("asset_id", &format!("minecraft:{name}_pottery_pattern"))
        }
        "minecraft:cat_variant" => {
            // У кота нет поля модели.
            variant(version, "cat", name, None)
        }
        "minecraft:cat_sound_variant" => adult_and_baby(
            "cat",
            &[
                "ambient_sound",
                "beg_for_food_sound",
                "death_sound",
                "eat_sound",
                "hiss_sound",
                "hurt_sound",
                "purr_sound",
                "purreow_sound",
                "stray_ambient_sound",
            ],
        ),
        // Модель указывают лишь некоторые варианты, схема имён зависит от клиента.
        "minecraft:chicken_variant" => variant(version, "chicken", name, (name == "cold").then_some("cold")),
        "minecraft:chicken_sound_variant" => adult_and_baby(
            "chicken",
            &["ambient_sound", "death_sound", "hurt_sound", "step_sound"],
        ),
        "minecraft:cow_variant" => variant(version, "cow", name, matches!(name, "cold" | "warm").then_some(name)),
        // У коровы, в отличие от остальных, звуки лежат прямо в записи,
        // без разделения на взрослых и телят.
        "minecraft:cow_sound_variant" => sounds(
            "cow",
            &["ambient_sound", "death_sound", "hurt_sound", "step_sound"],
        ),
        // У лягушки нет ни текстуры головастика, ни модели.
        "minecraft:frog_variant" => variant(version, "frog", name, None),
        "minecraft:painting_variant" => Compound::new()
            .string("asset_id", &format!("minecraft:{}", name))
            .int("width", crate::painting::dimensions(name).0)
            .int("height", crate::painting::dimensions(name).1)
            .compound("title", translate(&format!("painting.minecraft.{}.title", name)))
            .compound(
                "author",
                translate(&format!("painting.minecraft.{}.author", name)),
            ),
        "minecraft:pig_variant" => variant(version, "pig", name, (name == "cold").then_some("cold")),
        "minecraft:pig_sound_variant" => adult_and_baby(
            "pig",
            &[
                "ambient_sound",
                "death_sound",
                "eat_sound",
                "hurt_sound",
                "step_sound",
            ],
        ),
        // У волка вместо одной текстуры три: спокойный, злой и прирученный.
        "minecraft:wolf_variant" => {
            // Бледный волк — просто `wolf`, остальные — `wolf_<вариант>`.
            let base = if name == "pale" { "wolf".to_string() } else { format!("wolf_{}", name) };
            let assets = |suffix: &str| {
                Compound::new()
                    .string("angry", &format!("minecraft:entity/wolf/{}_angry{}", base, suffix))
                    .string("wild", &format!("minecraft:entity/wolf/{}{}", base, suffix))
                    .string("tame", &format!("minecraft:entity/wolf/{}_tame{}", base, suffix))
            };

            if version==mcsa_protocol::JavaVersion::V1_21_4 {
                return Some(Compound::new()
                    .string("wild_texture",&format!("minecraft:entity/wolf/{base}"))
                    .string("tame_texture",&format!("minecraft:entity/wolf/{base}_tame"))
                    .string("angry_texture",&format!("minecraft:entity/wolf/{base}_angry"))
                    .empty_list("biomes"));
            }
            let mut out = Compound::new().compound("assets", assets(""));
            if version != mcsa_protocol::JavaVersion::V1_21_11 {
                out = out.compound("baby_assets", assets("_baby"));
            }
            out.empty_list("spawn_conditions")
        }
        // На вики в списке звуков волка нет шага, но клиент его требует:
        // без него запись не разбирается ("No key step_sound").
        "minecraft:wolf_sound_variant" => if matches!(version,mcsa_protocol::JavaVersion::V1_21_4 | mcsa_protocol::JavaVersion::V1_21_5 | mcsa_protocol::JavaVersion::V1_21_6 | mcsa_protocol::JavaVersion::V1_21_8 | mcsa_protocol::JavaVersion::V1_21_9|mcsa_protocol::JavaVersion::V1_21_11) { sounds("wolf", &["ambient_sound","death_sound","growl_sound","hurt_sound","pant_sound","step_sound","whine_sound"]) } else { adult_and_baby(
            "wolf",
            &[
                "ambient_sound",
                "death_sound",
                "growl_sound",
                "hurt_sound",
                "pant_sound",
                "step_sound",
                "whine_sound",
            ],
        ) },
        "minecraft:zombie_nautilus_variant" => {
            let out = if name == "warm" {
                Compound::new().string("asset_id", "minecraft:entity/nautilus/zombie_nautilus_coral").string("model", "warm")
            } else {
                Compound::new().string("asset_id", "minecraft:entity/nautilus/zombie_nautilus")
            };

            out.empty_list("spawn_conditions")
        }
        // Материал отделки брони: имя набора картинок и название в подсказке.
        "minecraft:trim_material" if version==mcsa_protocol::JavaVersion::V1_21_4 => {
            let ingredient=match name {"amethyst"=>"amethyst_shard","lapis"=>"lapis_lazuli","iron"=>"iron_ingot","copper"=>"copper_ingot","gold"=>"gold_ingot","netherite"=>"netherite_ingot","resin"=>"resin_brick",other=>other};
            Compound::new().string("asset_name",name).string("ingredient",&format!("minecraft:{ingredient}"))
                .compound("description",translate(&format!("trim_material.minecraft.{name}")))
        }
        "minecraft:trim_material" => (if version == mcsa_protocol::JavaVersion::V26_3 {
                // Wiki Armor trim definition oldid3791545: "palette_id" с26.3.
                Compound::new().string("palette_id", &format!("minecraft:trim/{name}"))
            } else { Compound::new().string("asset_name", name) })
            .compound(
                "description",
                translate(&format!("trim_material.minecraft.{}", name)),
            ),
        // Узор отделки: имя набора картинок, название в подсказке; `decal`
        // — рисуется поверх (у оригинала только у flow и bolt нет, у прочих
        // false) [проверить].
        "minecraft:trim_pattern" if version==mcsa_protocol::JavaVersion::V1_21_4 => Compound::new()
            .string("asset_id",&format!("minecraft:{name}"))
            .string("template_item",&format!("minecraft:{name}_armor_trim_smithing_template"))
            .compound("description",translate(&format!("trim_pattern.minecraft.{name}"))).boolean("decal",false),
        "minecraft:trim_pattern" => Compound::new()
            .string("asset_id", &format!("minecraft:{}", name))
            .compound("description", translate(&format!("trim_pattern.minecraft.{}", name)))
            .boolean("decal", false),
        // Козий рог: звук, дальность слышимости и время использования.
        "minecraft:instrument" => Compound::new()
            .compound(
                "description",
                translate(&format!("instrument.minecraft.{}", name)),
            )
            .compound("sound_event", sound(&format!("minecraft:item.goat_horn.sound.{}", crate::stackdata::HORNS.iter().position(|id| *id == name).unwrap_or(0))))
            .float("use_duration", 7.0)
            .float("range", 256.0),
        "minecraft:jukebox_song" => {
            let (length, comparator) = if matches!(version, mcsa_protocol::JavaVersion::V26_2 | mcsa_protocol::JavaVersion::V26_3) && name == "bounce" {
                // Wiki Music Disc: Bounce 3:54, сигнал сравнителя 7 (раньше здесь стояло 8 — перечитано по вики 26.3). Добавлена в 26.2.
                (234.0, 7)
            } else { jukebox_song(name)? };

            Compound::new()
                .compound("sound_event", sound(&format!("minecraft:music_disc.{}", name)))
                .compound(
                    "description",
                    translate(&format!("jukebox_song.minecraft.{}", name)),
                )
                .float("length_in_seconds", length)
                .int("comparator_output", i32::from(comparator))
        }
        // Зачарование: клиент читает название и пределы, зачаровывать он не
        // будет. Действия (`effects`) считает сервер, поэтому их нет.
        // Веса, цены и «слоты» — [проверить]: клиенту они нужны лишь для разбора.
        "minecraft:enchantment" => {
            let max_level = crate::stackdata::ENCHANTMENTS.iter().find(|(known, _)| *known == name)?.1;
            let cost = |base: i32| Compound::new().int("base", base).int("per_level_above_first", 10);

            Compound::new()
                .compound("description", translate(&format!("enchantment.minecraft.{}", name)))
                .empty_list("supported_items")
                .int("weight", 5)
                .int("max_level", max_level)
                .compound("min_cost", cost(1))
                .compound("max_cost", cost(21))
                .int("anvil_cost", 1)
                .strings("slots", &["any"])
        }
        "minecraft:banner_pattern" => Compound::new()
            .string("asset_id", &format!("minecraft:{}", name))
            .string("translation_key", &format!("block.minecraft.banner.{}", name)),
        "minecraft:dimension_type" => match name {
            "the_nether" => nether_type(version),
            "the_end" => end_type(version),
            _ => dimension_type(version),
        },
        "minecraft:worldgen/biome" => biome(name, version),
        // У мировых часов нет ни одного поля: игра различает их только по имени.
        "minecraft:world_clock" => Compound::new(),
        "minecraft:timeline" => match name {
            "day" => overworld_timeline(),
            "moon" => moon_timeline(),
            _ => return None,
        },
        _ => return None,
    };

    Some(out)
}

/// Кадр линии времени: в такой-то такт свойство среды принимает такое значение.
fn keyframe(ticks: i32, value: Compound) -> Compound {
    value.int("ticks", ticks)
}

/// Дорожка линии времени: как меняется одно свойство среды.
///
/// `ease` — как значения перетекают друг в друга между кадрами,
/// `modifier` — что делать со значением: заменить его или домножить.
fn track(modifier: &str, keyframes: Vec<Compound>) -> Compound {
    Compound::new()
        .string("ease", "linear")
        .string("modifier", modifier)
        .compounds("keyframes", keyframes)
}

/// Угол неба в градусах на такте `t`.
///
/// Формула с вики (страница Sky): «Given the current time in ticks since dawn
/// as t, the current angle of the sky with 0° being noon can be calculated as
/// α = (1 − cos(π · mod₁((t − 6000)/24000)) + mod₄((t − 6000)/6000)) · 60°».
/// Из-за неё солнце идёт быстрее в полдень и полночь и медленнее на восходе
/// и закате.
fn sky_angle(tick: f32) -> f32 {
    let turn = ((tick - 6000.0) / 24000.0).rem_euclid(1.0);
    let quarters = ((tick - 6000.0) / 6000.0).rem_euclid(4.0);

    (1.0 - (std::f32::consts::PI * turn).cos() + quarters) * 60.0
}

/// Дорожка угла: солнце, луна и звёзды идут по одному кругу, только луна
/// и звёзды — на полкруга позже.
///
/// Углы намеренно не сворачиваются в 0..360: между кадрами значения
/// перетекают по прямой, и после 359° сразу 0° небо дёрнулось бы назад.
fn angle_track(shift: f32) -> Compound {
    // Кадры через каждую тысячу тактов и ещё один в самом конце суток:
    // последний кадр должен почти доходить до начала следующих суток,
    // иначе на стыке небо поехало бы обратно.
    let ticks: Vec<i32> = (0..24).map(|step| step * 1000).chain([23_999]).collect();

    let keyframes = ticks
        .into_iter()
        .map(|tick| {
            // Формула считает от полудня и сама заворачивается на круге;
            // до полудня угол сдвигаем на полный оборот назад, чтобы
            // значения шли только вверх.
            let turn = if (tick as f32) < 6000.0 { 360.0 } else { 0.0 };
            let angle = sky_angle(tick as f32) - turn + shift;

            keyframe(tick, Compound::new().float("value", angle))
        })
        .collect();

    track("override", keyframes)
}

/// Линия времени обычного мира: то, что водит солнце по небу и красит небо
/// к ночи.
///
/// Ванильных значений вики не приводит — здесь наша сборка по числам суточного
/// цикла с её же страниц: закат 12000–13000, ночь 13000–23000, рассвет
/// 23000–24000, свет падает с 15 до 4 на тактах 12040…13670 и растёт обратно
/// на 22331…23961. Подробности — в tools/research/timelines.md.
fn overworld_timeline() -> Compound {
    let dim = |ticks: i32, color: &str| keyframe(ticks, Compound::new().string("value", color));
    let level = |ticks: i32, value: f32| keyframe(ticks, Compound::new().float("value", value));

    let tracks = Compound::new()
        .compound("minecraft:visual/sun_angle", angle_track(0.0))
        .compound("minecraft:visual/moon_angle", angle_track(180.0))
        .compound("minecraft:visual/star_angle", angle_track(180.0))
        .compound(
            "minecraft:visual/star_brightness",
            track(
                "override",
                vec![
                    level(12000, 0.0),
                    level(13000, 0.5),
                    level(22500, 0.5),
                    level(23500, 0.0),
                ],
            ),
        )
        // Цвет неба не задаётся заново, а гасится: днём остаётся как есть,
        // к ночи уходит в чёрный.
        .compound(
            "minecraft:visual/sky_color",
            track(
                "multiply",
                vec![
                    dim(12000, "#ffffff"),
                    dim(13500, "#000000"),
                    dim(22500, "#000000"),
                    dim(23800, "#ffffff"),
                ],
            ),
        )
        .compound(
            "minecraft:visual/fog_color",
            track(
                "multiply",
                vec![
                    dim(12000, "#ffffff"),
                    dim(13500, "#33334d"),
                    dim(22500, "#33334d"),
                    dim(23800, "#ffffff"),
                ],
            ),
        )
        .compound(
            "minecraft:gameplay/sky_light_level",
            track(
                "override",
                vec![
                    level(12040, 15.0),
                    level(13670, 4.0),
                    level(22331, 4.0),
                    level(23961, 15.0),
                ],
            ),
        );

    // Метки времени: по ним подсказывает команда времени, и по ним же игра
    // решает, на какой такт переводить время при пробуждении в кровати —
    // «The time will not advance if this time marker does not exist».
    let marker = |ticks: i32, in_commands: bool| {
        Compound::new()
            .int("ticks", ticks)
            .boolean("show_in_commands", in_commands)
    };

    let markers = Compound::new()
        .compound("day", marker(1_000, true))
        .compound("noon", marker(6_000, true))
        .compound("night", marker(13_000, true))
        .compound("midnight", marker(18_000, true))
        .compound("minecraft:wake_up_from_sleep", marker(0, false))
        .compound("minecraft:roll_village_siege", marker(18_000, false));

    Compound::new()
        .string("clock", "minecraft:overworld")
        .int("period_ticks", 24_000)
        .compound("time_markers", markers)
        .compound("tracks", tracks)
}

/// Фазы луны: их восемь, и меняются они раз в сутки.
///
/// Отдельной линией, потому что период у неё свой — восемь суток. Способ
/// сглаживания здесь «ступеньками»: фаза — слово, между словами нет середины.
fn moon_timeline() -> Compound {
    const PHASES: [&str; 8] = [
        "full_moon",
        "waning_gibbous",
        "third_quarter",
        "waning_crescent",
        "new_moon",
        "waxing_crescent",
        "first_quarter",
        "waxing_gibbous",
    ];

    let keyframes = PHASES
        .iter()
        .enumerate()
        .map(|(day, phase)| {
            keyframe(day as i32 * 24_000, Compound::new().string("value", phase))
        })
        .collect();

    let track = Compound::new()
        .string("ease", "constant")
        .string("modifier", "override")
        .compounds("keyframes", keyframes);

    Compound::new()
        .string("clock", "minecraft:overworld")
        .int("period_ticks", 24_000 * PHASES.len() as i32)
        .compound(
            "tracks",
            Compound::new().compound("minecraft:visual/moon_phase", track),
        )
}

/// С26.2 список ID допустим вместо тега (Wiki Dimension type oldid3650747).
/// Клиент26.3 действительно разрешает ссылку на тег: без UpdateTags она
/// отвергается. Явный список совпадает с нашей логикой src/fire.rs.
fn infiniburn(out: Compound, version: mcsa_protocol::JavaVersion, dimension: &str) -> Compound {
    // [проверить] Принятие собственного списка клиентом776: отдельный Finish Configuration ACK.
    if matches!(version, mcsa_protocol::JavaVersion::V26_2 | mcsa_protocol::JavaVersion::V26_3) {
        let blocks: &[&str] = if dimension == "end" {
            &["minecraft:netherrack", "minecraft:magma_block", "minecraft:bedrock"]
        } else { &["minecraft:netherrack", "minecraft:magma_block"] };
        out.strings("infiniburn", blocks)
    } else { out.string("infiniburn", &format!("#minecraft:infiniburn_{dimension}")) }
}

/// Обычный мир: высота, освещение и всё, от чего зависит расчёт света
/// и координат. Значения — ванильные, из таблицы на вики.
// 774-client775-v3: новый26.1 атрибут среды отвергнут клиентом774.
fn ambient_color(version: mcsa_protocol::JavaVersion, out: Compound, color: &str) -> Compound {
    if matches!(version,mcsa_protocol::JavaVersion::V1_21_4 | mcsa_protocol::JavaVersion::V1_21_5 | mcsa_protocol::JavaVersion::V1_21_6 | mcsa_protocol::JavaVersion::V1_21_8 | mcsa_protocol::JavaVersion::V1_21_9|mcsa_protocol::JavaVersion::V1_21_11) {out} else {out.string("minecraft:visual/ambient_light_color",color)}
}

// Dimension type/Biome definition (Java Edition), история1.21.11 на wiki:
// старый клиент получает прежние поля, основной сохраняет свои игровые правила.
fn dimension_773(out:Compound,version:mcsa_protocol::JavaVersion,name:&str)->Compound {
    if !matches!(version,mcsa_protocol::JavaVersion::V1_21_4 | mcsa_protocol::JavaVersion::V1_21_5|mcsa_protocol::JavaVersion::V1_21_6|mcsa_protocol::JavaVersion::V1_21_8|mcsa_protocol::JavaVersion::V1_21_9) {return out;}
    let nether=name=="nether";let overworld=name=="overworld";
    let out=out.boolean("ultrawarm",nether).boolean("natural",overworld)
        .boolean("piglin_safe",nether).boolean("respawn_anchor_works",nether)
        .boolean("bed_works",overworld).boolean("has_raids",!nether)
        .string("effects",if nether {"minecraft:the_nether"}else if overworld {"minecraft:overworld"}else{"minecraft:the_end"});
    if overworld {out}else{out.long("fixed_time",if nether{18000}else{6000})}
}
fn color_773(color:&str)->i32 {i32::from_str_radix(color.strip_prefix('#').expect("цвет каталога"),16).expect("RGB каталога")}
fn effects_773(look:&Look)->Compound {
    let mut out=Compound::new().int("sky_color",color_773(look.sky))
        .int("fog_color",color_773(look.fog.unwrap_or("#c0d8ff")))
        .int("water_color",color_773(look.water)).int("water_fog_color",color_773(look.water_fog.unwrap_or("#050533")));
    for (key,color) in [("grass_color",look.grass),("foliage_color",look.foliage),("dry_foliage_color",look.dry_foliage)] {
        if let Some(color)=color {out=out.int(key,color_773(color));}
    }
    if let Some(modifier)=look.grass_modifier {out=out.string("grass_color_modifier",modifier);}
    out
}

fn dimension_type(version: mcsa_protocol::JavaVersion) -> Compound {
    let out = Compound::new()
        .boolean("has_skylight", true)
        .boolean("has_ceiling", false)
        .boolean("has_ender_dragon_fight", false)
        .double("coordinate_scale", 1.0)
        .boolean("has_fixed_time", false)
        .float("ambient_light", 0.0)
        .int("min_y", -64)
        .int("height", 384)
        .int("logical_height", 384)
        // Предел света для спавна монстров: спавна у нас нет, годится число.
        .int("monster_spawn_light_level", 7)
        .int("monster_spawn_block_light_limit", 0);
    infiniburn(dimension_773(out,version,"overworld"), version, "overworld")
        .string("skybox", "overworld")
        .string("cardinal_light", "default")
        // Свойства среды: без них небо чёрное. Значение по умолчанию
        // у цвета неба — «#000000», поэтому цвета надо задать самим.
        // Числа — ванильные, со страницы Overworld на вики.
        .compound(
            "attributes",
            ambient_color(version, Compound::new()
                .string("minecraft:visual/sky_color", "#78a7ff")
                .string("minecraft:visual/fog_color", "#c0d8ff")
                .string("minecraft:visual/cloud_color", "#ccffffff")
                .float("minecraft:visual/cloud_height", 192.33), "#0a0a0a"),
        )
        .string("default_clock", "minecraft:overworld")
        // Без линии времени солнце висит на месте, а небо не темнеет.
        // Их две: суточная и лунная — у фаз луны свой срок, восемь суток.
        .strings("timelines", &["minecraft:day", "minecraft:moon"])
}

/// Незер: без неба, с потолком, координаты в восемь раз короче, время
/// стоит (вики, Dimension type). Высота — та же сетка −64..320, что у
/// обычного мира: так у всех измерений общий формат чанков, а сам Незер
/// заполнен от 0 до 127 — это и есть его логическая высота.
fn nether_type(version: mcsa_protocol::JavaVersion) -> Compound {
    let out = Compound::new()
        .boolean("has_skylight", false)
        .boolean("has_ceiling", true)
        .boolean("has_ender_dragon_fight", false)
        .double("coordinate_scale", 8.0)
        .boolean("has_fixed_time", true)
        .float("ambient_light", 0.1)
        .int("min_y", -64)
        .int("height", 384)
        .int("logical_height", 128)
        .int("monster_spawn_light_level", 7)
        .int("monster_spawn_block_light_limit", 15);
    infiniburn(dimension_773(out,version,"nether"), version, "nether")
        .string("skybox", "none")
        .string("cardinal_light", "nether")
        .compound(
            "attributes",
            ambient_color(version, Compound::new()
                .string("minecraft:visual/fog_color", "#330808"), "#302821"),
        )
}

/// Энд: время стоит, небо своё (`skybox: end`), потолка нет, координаты
/// как в обычном мире (вики, Dimension type: The End). Настоящий Энд
/// занимает y 0..255; у нас та же сетка −64..320, что у остальных
/// измерений, а заполнен он от 0 до 255 — логическая высота 256.
/// Небесный свет в Энде есть (has_skylight: true), поэтому острова
/// освещены сверху, а пустота под ними — нет только по падению света.
fn end_type(version: mcsa_protocol::JavaVersion) -> Compound {
    let out = Compound::new()
        .boolean("has_skylight", true)
        .boolean("has_ceiling", false)
        .boolean("has_ender_dragon_fight", true)
        .double("coordinate_scale", 1.0)
        .boolean("has_fixed_time", true)
        .float("ambient_light", 0.25)
        .int("min_y", -64)
        .int("height", 384)
        .int("logical_height", 256)
        .int("monster_spawn_light_level", 15)
        .int("monster_spawn_block_light_limit", 0);
    infiniburn(dimension_773(out,version,"end"), version, "end")
        .string("skybox", "end")
        .string("cardinal_light", "default")
        .compound("attributes", Compound::new())
        .string("default_clock", "minecraft:the_end")
}

/// Биом Энда: пять биомов различаются только для генерации, клиенту
/// нужен один и тот же вид — туман `#181318`, вода как у всех, осадков нет
/// (вики, The End → Biomes; [проверить] цвет тумана у краёв).
fn end_biome(version: mcsa_protocol::JavaVersion) -> Compound {
    if matches!(version,mcsa_protocol::JavaVersion::V1_21_4 | mcsa_protocol::JavaVersion::V1_21_5|mcsa_protocol::JavaVersion::V1_21_6|mcsa_protocol::JavaVersion::V1_21_8|mcsa_protocol::JavaVersion::V1_21_9) {
        return spawn_fields(Compound::new().boolean("has_precipitation",false).float("temperature",0.5).float("downfall",0.5)
            .compound("effects",effects_773(&Look{sky:"#000000",fog:Some("#181318"),..PLAIN})).empty_list("carvers").empty_list("features"),version);
    }
    let out = Compound::new()
        .boolean("has_precipitation", false)
        .float("temperature", 0.5)
        .float("downfall", 0.5)
        .compound(
            "attributes",
            Compound::new()
                .string("minecraft:visual/fog_color", "#181318")
                .string("minecraft:visual/sky_color", "#000000")
                .string("minecraft:visual/water_fog_color", "#050533"),
        )
        .compound("effects", Compound::new().string("water_color", "#3f76e4"))
        .empty_list("carvers")
        .empty_list("features");
    spawn_fields(out, version)
}

/// Биом: то, что о нём должен знать клиент.
///
/// Температура и влажность — те же числа, что в игре: по ним клиент выбирает
/// цвет травы и листвы. Осадков нет там, где слишком жарко: так и в игре —
/// в пустыне и саванне не бывает дождя.
///
/// Списки генерации пустые: мир складывает сервер, а не клиент.
fn biome(name: &str, version: mcsa_protocol::JavaVersion) -> Compound {
    use crate::world::terrain::Biome;

    if let Some(biome) = Biome::NETHER.iter().find(|biome| biome.name() == name) {
        return nether_biome(*biome, version);
    }

    if Biome::END.iter().any(|biome| biome.name() == name) {
        return end_biome(version);
    }

    // Осенний лес во всём, кроме цвета, — обычный лес.
    let base = if name == crate::world::terrain::AUTUMN_FOREST { "forest" } else { name };
    let biome = Biome::ALL
        .iter()
        .chain(Biome::PREVIEW.iter())
        .find(|biome| biome.name() == base)
        .copied()
        .unwrap_or(Biome::Plains);

    let (temperature, downfall) = biome.climate();
    let look = look(name);

    // Небо, туман и подводный туман в 26.1 — свойства среды, как у измерения;
    // биом лишь заменяет их у себя. Цвета воды, травы и листвы остались
    // в `effects`. Цвета — строками `#rrggbb`, как в данных игры на вики.
    let mut attributes = Compound::new().string("minecraft:visual/sky_color", look.sky);

    if let Some(fog) = look.fog {
        attributes = attributes.string("minecraft:visual/fog_color", fog);
    }

    if let Some(water_fog) = look.water_fog {
        attributes = attributes.string("minecraft:visual/water_fog_color", water_fog);
    }

    if look.water_fog_distance != 1.0 {
        attributes = attributes.compound(
            "minecraft:visual/water_fog_end_distance",
            Compound::new()
                .float("argument", look.water_fog_distance)
                .string("modifier", "multiply"),
        );
    }

    let mut effects = Compound::new().string("water_color", look.water);

    for (key, value) in [
        ("grass_color", look.grass),
        ("foliage_color", look.foliage),
        ("dry_foliage_color", look.dry_foliage),
        ("grass_color_modifier", look.grass_modifier),
    ] {
        if let Some(value) = value {
            effects = effects.string(key, value);
        }
    }

    if matches!(version,mcsa_protocol::JavaVersion::V1_21_4 | mcsa_protocol::JavaVersion::V1_21_5|mcsa_protocol::JavaVersion::V1_21_6|mcsa_protocol::JavaVersion::V1_21_8|mcsa_protocol::JavaVersion::V1_21_9) {effects=effects_773(&look);}
    let mut compound = Compound::new()
        .boolean("has_precipitation", temperature < 2.0)
        .float("temperature", temperature);

    // В замёрзших океанах вода мёрзнет пятнами: так их помечает игра.
    if matches!(biome, Biome::FrozenOcean | Biome::DeepFrozenOcean) {
        compound = compound.string("temperature_modifier", "frozen");
    }

    let out = compound
        .float("downfall", downfall)
        .compound("attributes", attributes)
        .compound("effects", effects)
        .empty_list("carvers")
        .empty_list("features");
    spawn_fields(out, version)
}

/// Биом Незера: жарко и сухо, неба нет — только свой туман и пылинки
/// в воздухе (споры, пепел). Числа — со страниц биомов на вики (Data
/// values, Java Edition); цвет воды у всех обычный.
fn nether_biome(biome: crate::world::terrain::Biome, version: mcsa_protocol::JavaVersion) -> Compound {
    use crate::world::terrain::Biome;

    let (fog, particle, probability) = match biome {
        Biome::CrimsonForest => ("#330303", Some("minecraft:crimson_spore"), 0.025),
        Biome::WarpedForest => ("#1a051a", Some("minecraft:warped_spore"), 0.01428),
        Biome::SoulSandValley => ("#1b4745", Some("minecraft:ash"), 0.00625),
        Biome::BasaltDeltas => ("#685f70", Some("minecraft:white_ash"), 0.118_093_334),
        _ => ("#330808", None, 0.0),
    };

    if matches!(version,mcsa_protocol::JavaVersion::V1_21_4 | mcsa_protocol::JavaVersion::V1_21_5|mcsa_protocol::JavaVersion::V1_21_6|mcsa_protocol::JavaVersion::V1_21_8|mcsa_protocol::JavaVersion::V1_21_9) {
        let mut effects=effects_773(&Look{sky:"#000000",fog:Some(fog),..PLAIN});
        if let Some(particle)=particle {
            effects=effects.compound("particle",Compound::new().compound("options",Compound::new().string("type",particle)).float("probability",probability));
        }
        return spawn_fields(Compound::new().boolean("has_precipitation",false).float("temperature",2.0).float("downfall",0.0)
            .compound("effects",effects).empty_list("carvers").empty_list("features"),version);
    }
    let mut attributes = Compound::new().string("minecraft:visual/fog_color", fog);

    if let Some(particle) = particle {
        attributes = attributes.compounds(
            "minecraft:visual/ambient_particles",
            vec![Compound::new()
                .compound("particle", Compound::new().string("type", particle))
                .float("probability", probability)],
        );
    }

    let out = Compound::new()
        .boolean("has_precipitation", false)
        .float("temperature", 2.0)
        .float("downfall", 0.0)
        .compound("attributes", attributes)
        .compound("effects", Compound::new().string("water_color", "#3f76e4"))
        .empty_list("carvers")
        .empty_list("features");
    spawn_fields(out, version)
}

/// Biome definition oldid3848210: «Removed ... spawners ... spawn_costs»
/// в26.3snap4. В775/776 сохраняем прежние байты; генерацию/спавн ведёт сервер.
fn spawn_fields(out: Compound, version: mcsa_protocol::JavaVersion) -> Compound {
    if matches!(version, mcsa_protocol::JavaVersion::V1_21_4 | mcsa_protocol::JavaVersion::V1_21_5 | mcsa_protocol::JavaVersion::V1_21_6 | mcsa_protocol::JavaVersion::V1_21_8 | mcsa_protocol::JavaVersion::V1_21_9 | mcsa_protocol::JavaVersion::V1_21_11 | mcsa_protocol::JavaVersion::V26_1_2 | mcsa_protocol::JavaVersion::V26_2) {
        out.compound("spawners", Compound::new()).compound("spawn_costs", Compound::new())
    } else { out }
}

/// Как биом выглядит: небо, туман, вода, трава и листва.
///
/// Числа — из данных биомов 26.1.2 на вики, собраны в
/// `tools/research/biome-colors.md`. Чего у биома нет, то берётся
/// у измерения: подводный туман `#050533`, туман неба `#c0d8ff`.
struct Look {
    sky: &'static str,
    fog: Option<&'static str>,
    water: &'static str,
    water_fog: Option<&'static str>,
    /// Во сколько раз ближе обычного сгущается туман под водой.
    water_fog_distance: f32,
    grass: Option<&'static str>,
    foliage: Option<&'static str>,
    dry_foliage: Option<&'static str>,
    grass_modifier: Option<&'static str>,
}

/// Равнины: обычный вид, от которого отличаются остальные.
const PLAIN: Look = Look {
    sky: "#78a7ff",
    fog: None,
    water: "#3f76e4",
    water_fog: None,
    water_fog_distance: 1.0,
    grass: None,
    foliage: None,
    dry_foliage: None,
    grass_modifier: None,
};

fn look(name: &str) -> Look {
    match name {
        "ocean" => Look { sky: "#7ba4ff", ..PLAIN },
        "deep_ocean" => Look { sky: "#7ba4ff", ..PLAIN },
        "cold_ocean" => Look { sky: "#7ba4ff", water: "#3d57d6", ..PLAIN },
        "deep_cold_ocean" => Look { sky: "#7ba4ff", water: "#3d57d6", ..PLAIN },
        "frozen_ocean" => Look { sky: "#7fa1ff", water: "#3938c9", ..PLAIN },
        "deep_frozen_ocean" => Look { sky: "#7ba4ff", water: "#3938c9", ..PLAIN },
        "lukewarm_ocean" => Look { sky: "#7ba4ff", water: "#45adf2", water_fog: Some("#041633"), ..PLAIN },
        "deep_lukewarm_ocean" => Look {
            sky: "#7ba4ff",
            water: "#45adf2",
            water_fog: Some("#041633"),
            ..PLAIN
        },
        "warm_ocean" => Look { sky: "#7ba4ff", water: "#43d5ee", water_fog: Some("#041f33"), ..PLAIN },
        "mushroom_fields" => Look { sky: "#77a8ff", ..PLAIN },
        "snowy_beach" => Look { sky: "#7fa1ff", water: "#3d57d6", ..PLAIN },
        "stony_shore" => Look { sky: "#7da2ff", ..PLAIN },
        "river" => Look { sky: "#7ba4ff", ..PLAIN },
        "frozen_river" => Look { sky: "#7fa1ff", water: "#3938c9", ..PLAIN },
        "swamp" => Look {
            water: "#617b64",
            water_fog: Some("#232317"),
            water_fog_distance: 0.85,
            foliage: Some("#6a7039"),
            dry_foliage: Some("#7b5334"),
            grass_modifier: Some("swamp"),
            ..PLAIN
        },
        "mangrove_swamp" => Look {
            fog: Some("#c0d8ff"),
            water: "#3a7a6a",
            water_fog: Some("#4d7a60"),
            water_fog_distance: 0.85,
            foliage: Some("#8db127"),
            dry_foliage: Some("#7b5334"),
            grass_modifier: Some("swamp"),
            ..PLAIN
        },
        "snowy_plains" => Look { sky: "#7fa1ff", ..PLAIN },
        "ice_spikes" => Look { sky: "#7fa1ff", ..PLAIN },
        "forest" => Look { sky: "#79a6ff", ..PLAIN },
        "flower_forest" => Look { sky: "#79a6ff", ..PLAIN },
        "birch_forest" => Look { sky: "#7aa5ff", ..PLAIN },
        "old_growth_birch_forest" => Look { sky: "#7aa5ff", ..PLAIN },
        "dark_forest" => Look {
            sky: "#79a6ff",
            dry_foliage: Some("#7b5334"),
            grass_modifier: Some("dark_forest"),
            ..PLAIN
        },
        "taiga" => Look { sky: "#7da3ff", ..PLAIN },
        "snowy_taiga" => Look { sky: "#839eff", water: "#3d57d6", ..PLAIN },
        "old_growth_pine_taiga" => Look { sky: "#7ca3ff", ..PLAIN },
        "old_growth_spruce_taiga" => Look { sky: "#7da3ff", ..PLAIN },
        "jungle" => Look { sky: "#77a8ff", ..PLAIN },
        "sparse_jungle" => Look { sky: "#77a8ff", ..PLAIN },
        "bamboo_jungle" => Look { sky: "#77a8ff", ..PLAIN },
        "savanna" => Look { sky: "#6eb1ff", ..PLAIN },
        "desert" => Look { sky: "#6eb1ff", ..PLAIN },
        "meadow" => Look { sky: "#7ba4ff", water: "#0e4ecf", ..PLAIN },
        // С настройкой `pink-cherry-groves` трава в роще розоватая — будто
        // присыпана лепестками.
        "cherry_grove" if crate::world::terrain::PINK_CHERRY_GROVES.load(std::sync::atomic::Ordering::Relaxed) => Look {
            sky: "#7ba4ff",
            water: "#5db7ef",
            water_fog: Some("#5db7ef"),
            grass: Some("#d9b3b8"),
            foliage: Some("#b6db61"),
            ..PLAIN
        },
        "cherry_grove" => Look {
            sky: "#7ba4ff",
            water: "#5db7ef",
            water_fog: Some("#5db7ef"),
            grass: Some("#b6db61"),
            foliage: Some("#b6db61"),
            ..PLAIN
        },
        // Свой биом: осенняя листва, пожухлая трава, опавшие листья рыжие.
        "mcsheriffanya:autumn_forest" => Look {
            sky: "#79a6ff",
            grass: Some("#b9a24f"),
            foliage: Some("#d9822b"),
            dry_foliage: Some("#a4532b"),
            ..PLAIN
        },
        // 26.3, вики Dappled Forest: трава #df6827, листва #e68e30, сухая #8c3a04, вода #375154.
        "dappled_forest" => Look {
            sky: "#78a7ff",
            water: "#375154",
            water_fog: Some("#1e97f2"),
            grass: Some("#df6827"),
            foliage: Some("#e68e30"),
            dry_foliage: Some("#8c3a04"),
            ..PLAIN
        },
        // 26.2, вики Sulfur Caves: туман #8cb831, небо #78a7ff, вода #34bf89 (туман воды #17543c).
        "sulfur_caves" => Look {
            sky: "#78a7ff",
            fog: Some("#8cb831"),
            water: "#34bf89",
            water_fog: Some("#17543c"),
            grass: Some("#aba64f"),
            foliage: Some("#77ab2f"),
            dry_foliage: Some("#a37546"),
            ..PLAIN
        },
        "savanna_plateau" => Look { sky: "#6eb1ff", ..PLAIN },
        "grove" => Look { sky: "#81a0ff", ..PLAIN },
        "snowy_slopes" => Look { sky: "#829fff", ..PLAIN },
        "jagged_peaks" => Look { sky: "#859dff", ..PLAIN },
        "frozen_peaks" => Look { sky: "#859dff", ..PLAIN },
        "stony_peaks" => Look { sky: "#76a8ff", ..PLAIN },
        "windswept_hills" => Look { sky: "#7da2ff", ..PLAIN },
        "windswept_gravelly_hills" => Look { sky: "#7da2ff", ..PLAIN },
        "windswept_forest" => Look { sky: "#7da2ff", ..PLAIN },
        "windswept_savanna" => Look { sky: "#6eb1ff", ..PLAIN },
        "badlands" => Look { sky: "#6eb1ff", grass: Some("#90814d"), foliage: Some("#9e814d"), ..PLAIN },
        "eroded_badlands" => Look {
            sky: "#6eb1ff",
            grass: Some("#90814d"),
            foliage: Some("#9e814d"),
            ..PLAIN
        },
        "wooded_badlands" => Look {
            sky: "#6eb1ff",
            grass: Some("#90814d"),
            foliage: Some("#9e814d"),
            ..PLAIN
        },
        "pale_garden" => Look {
            sky: "#b9b9b9",
            fog: Some("#817770"),
            water: "#76889d",
            water_fog: Some("#556980"),
            grass: Some("#778272"),
            foliage: Some("#878d76"),
            dry_foliage: Some("#a0a69c"),
            ..PLAIN
        },
        "lush_caves" => Look { sky: "#7ba4ff", ..PLAIN },
        _ => PLAIN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::configuration::REQUIRED_REGISTRIES;

    /// Для каждой записи, которую сервер обещает прислать, есть содержимое.
    #[test]
    fn every_entry_we_send_has_contents() {
        for (registry, names) in REQUIRED_REGISTRIES {
            for name in names {
                assert!(
                    entry(registry, name).is_some(),
                    "нет содержимого для {} / {}",
                    registry,
                    name
                );
            }
        }
    }

    /// Энд объявлен клиенту так, как его знает вики: время стоит, небо
    /// своё, бой с драконом возможен, обычные координаты.
    #[test]
    fn the_end_dimension_type_follows_the_wiki() {
        let end = entry("minecraft:dimension_type", "the_end").expect("есть запись");
        let text = String::from_utf8_lossy(&end.encode_network()).to_string();

        for wanted in ["has_ender_dragon_fight", "has_fixed_time", "#minecraft:infiniburn_end", "minecraft:the_end", "end", "logical_height"] {
            assert!(text.contains(wanted), "нет {} в {}", wanted, text);
        }

        // Часы Энда объявлены — иначе клиент падает на несвязанной ссылке.
        assert!(REQUIRED_REGISTRIES.iter().any(|(name, entries)| *name == "minecraft:world_clock" && entries.contains(&"the_end")));
        assert!(entry("minecraft:world_clock", "the_end").is_some());
    }

    /// Порядок измерений в реестре — тот же, что у `Dimension::ALL`: по нему
    /// клиенту говорят номер типа.
    #[test]
    fn dimension_registry_follows_the_dimension_list() {
        let (_, sent) = REQUIRED_REGISTRIES.iter().find(|(name, _)| *name == "minecraft:dimension_type").expect("реестр есть");

        for dimension in crate::dimension::Dimension::ALL {
            assert_eq!(format!("minecraft:{}", sent[dimension.type_id() as usize]), dimension.name());
        }
    }

    /// Имя звука получается из имени поля, а не задаётся отдельно.
    #[test]
    fn sound_names_follow_the_field_names() {
        let bytes = sounds("pig", &["hurt_sound"]).encode_network();
        let text = String::from_utf8_lossy(&bytes).to_string();

        assert!(text.contains("minecraft:entity.pig.hurt"), "{}", text);
        assert!(!text.contains("hurt_sound_sound"), "{}", text);
    }

    /// Имена текстур и модели — как у официального сервера: `вид_вариант`,
    /// своя модель у холодной курицы, у холодной и тёплой коровы.
    #[test]
    fn variant_textures_follow_the_official_names() {
        let text = |registry: &str, name: &str| String::from_utf8_lossy(&entry(registry, name).expect("есть запись").encode_network()).to_string();
        let cold = text("minecraft:chicken_variant", "cold");
        let warm = text("minecraft:chicken_variant", "warm");

        assert!(cold.contains("entity/chicken/chicken_cold") && cold.contains("model"), "{}", cold);
        assert!(warm.contains("entity/chicken/chicken_warm") && !warm.contains("model"), "{}", warm);
        assert!(text("minecraft:cow_variant", "temperate").contains("entity/cow/cow_temperate_baby"));
        assert!(text("minecraft:wolf_variant", "ashen").contains("entity/wolf/wolf_ashen_tame"));
        assert!(text("minecraft:wolf_variant", "pale").contains("entity/wolf/wolf_angry"));
        assert!(text("minecraft:cat_variant", "tabby").contains("entity/cat/cat_tabby"));
    }

    #[test]
    fn client_774_receives_its_own_animal_appearances() {
        use mcsa_protocol::JavaVersion::V1_21_11;
        for (kind, name, file, model) in [
            ("cat", "all_black", "all_black", None),
            ("cat", "tabby", "tabby", None),
            ("cow", "temperate", "temperate_cow", None),
            ("pig", "temperate", "temperate_pig", None),
            ("chicken", "cold", "cold_chicken", Some("cold")),
            ("chicken", "warm", "warm_chicken", None),
            ("frog", "cold", "cold_frog", None),
        ] {
            let registry = format!("minecraft:{kind}_variant");
            let mut expected = Compound::new().string("asset_id", &format!("minecraft:entity/{kind}/{file}"));
            if let Some(model) = model {
                expected = expected.string("model", model);
            }
            let sent = entry_for(V1_21_11, &registry, name).unwrap();
            assert_eq!(sent.encode_network(), expected.empty_list("spawn_conditions").encode_network(), "{registry}/{name}");
            let current = entry(&registry, name).unwrap().encode_network();
            let text = String::from_utf8_lossy(&current);
            assert!(text.contains(&format!("entity/{kind}/{kind}_{name}")));
            assert_eq!(text.contains("baby_asset_id"), kind != "frog");
        }
    }

    #[test]
    fn client_774_wolf_has_only_adult_assets() {
        let variant = "minecraft:wolf_variant";
        for name in ["pale", "black"] {
            let bytes = entry_for(mcsa_protocol::JavaVersion::V1_21_11, variant, name).unwrap().encode_network();
            let text = String::from_utf8_lossy(&bytes);
            let stem = if name == "pale" { "wolf" } else { "wolf_black" };
            for suffix in ["", "_angry", "_tame"] {
                assert!(text.contains(&format!("entity/wolf/{stem}{suffix}")));
            }
            assert!(!text.contains("baby"));
            assert!(String::from_utf8_lossy(&entry(variant, name).unwrap().encode_network()).contains("baby_assets"));
        }
    }

    /// Пластинки различаются длиной и сигналом компаратора.
    #[test]
    fn records_carry_their_own_length() {
        let disc = entry("minecraft:jukebox_song", "mellohi").expect("есть запись");
        let bytes = disc.encode_network();

        assert!(bytes.windows(4).any(|w| w == 96.0f32.to_be_bytes()));
        assert!(bytes.windows(4).any(|w| w == 7i32.to_be_bytes()));
    }

    /// У болота своя вода и свой подводный туман, у равнин — обычные.
    #[test]
    fn biomes_carry_their_own_water() {
        let swamp = entry("minecraft:worldgen/biome", "swamp").expect("есть запись");
        let swamp = String::from_utf8_lossy(&swamp.encode_network()).to_string();

        assert!(swamp.contains("#617b64"), "{}", swamp);
        assert!(swamp.contains("minecraft:visual/water_fog_color"), "{}", swamp);
        assert!(swamp.contains("grass_color_modifier"), "{}", swamp);

        let plains = entry("minecraft:worldgen/biome", "plains").expect("есть запись");
        let plains = String::from_utf8_lossy(&plains.encode_network()).to_string();

        assert!(plains.contains("#3f76e4"), "{}", plains);
        assert!(!plains.contains("water_fog_color"), "{}", plains);
    }

    /// Незнакомая запись не выдумывается.
    #[test]
    fn an_unknown_entry_has_no_contents() {
        assert!(entry("minecraft:jukebox_song", "bounce").is_none());
        assert!(entry("minecraft:daylight_detector", "overworld").is_none());
    }

    /// Угол неба считается по формуле с вики: 0° в полдень, и солнце идёт
    /// быстрее в полдень и полночь, чем на восходе и закате.
    #[test]
    fn the_sky_angle_follows_the_formula() {
        assert!((sky_angle(6000.0) - 0.0).abs() < 0.01, "в полдень не ноль");
        assert!((sky_angle(18000.0) - 180.0).abs() < 0.01, "в полночь не половина круга");

        // Кадры идут только вверх: иначе небо на стыке поехало бы обратно.
        let bytes = angle_track(0.0).encode_network();

        assert!(!bytes.is_empty());

        let angles: Vec<f32> = (0..24)
            .map(|step| {
                let tick = (step * 1000) as f32;
                sky_angle(tick) - if tick < 6000.0 { 360.0 } else { 0.0 }
            })
            .collect();

        assert!(
            angles.windows(2).all(|pair| pair[1] > pair[0]),
            "угол где-то пошёл назад: {angles:?}"
        );

        // За сутки небо делает ровно один оборот.
        let day = angles.last().expect("кадры есть") - angles[0];
        assert!((day - 345.0).abs() < 10.0, "оборот за сутки не тот: {day}");
    }

    /// Линия времени называет свои часы и период: без часов запись
    /// не примут, а без периода сутки не замкнутся.
    #[test]
    fn the_timeline_names_its_clock_and_period() {
        let timeline = entry("minecraft:timeline", "day").expect("линия времени есть");
        let bytes = timeline.encode_network();
        let text = String::from_utf8_lossy(&bytes).to_string();

        assert!(text.contains("minecraft:overworld"), "часы не названы");
        assert!(text.contains("period_ticks"), "период не задан");
        assert!(text.contains("minecraft:visual/sun_angle"), "солнце не водится");
        assert!(bytes.windows(4).any(|w| w == 24_000i32.to_be_bytes()), "сутки не те");
    }


    /// Фазы луны идут ступеньками и укладываются в восемь суток.
    #[test]
    fn the_moon_goes_through_eight_phases() {
        let moon = entry("minecraft:timeline", "moon").expect("лунная линия есть");
        let bytes = moon.encode_network();
        let text = String::from_utf8_lossy(&bytes).to_string();

        assert!(text.contains("minecraft:visual/moon_phase"), "фаза не задаётся");
        assert!(text.contains("constant"), "фазы перетекают друг в друга");
        assert!(text.contains("full_moon") && text.contains("new_moon"), "фаз не хватает");

        // Восемь суток — период.
        assert!(
            bytes.windows(4).any(|w| w == (24_000i32 * 8).to_be_bytes()),
            "срок лунного круга не тот"
        );
    }

    /// У суточной линии есть метки времени: по ним подсказывает команда
    /// времени и по ним игра переводит время при пробуждении.
    #[test]
    fn the_day_has_its_time_markers() {
        let day = entry("minecraft:timeline", "day").expect("суточная линия есть");
        let text = String::from_utf8_lossy(&day.encode_network()).to_string();

        for marker in ["day", "noon", "night", "midnight", "minecraft:wake_up_from_sleep"] {
            assert!(text.contains(marker), "нет метки {marker}");
        }
    }

}
