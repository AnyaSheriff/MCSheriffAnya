// Как складывается мир: климат, биомы, рельеф.
//
// Устройство взято с вики (разбор — в tools/research/worldgen.md): шесть
// параметров климата, у каждого свои уровни, и биом выбирается по таблицам
// «уровень такой, уровень сякой — вот биом». Высота складывается сплайнами:
// континентальность задаёт основной уровень, эрозия — размах, гребни и
// долины — рельеф поверх.
//
// Старые профили сохраняют свои шумы. В 26.3 фазы климата проверены
// переписью сохранённых регионов; модель плотности рельефа остаётся своей.
//
// Всё считается от семени мира и от координат: у чанка нет соседей, к которым
// надо обращаться, поэтому любой кусок мира можно сложить в любом порядке и
// в любое время — и он всегда получится одинаковым.

use crate::blocks;
use crate::world::AIR;
use crate::world::noise::{Noise, Random};

#[cfg(not(seedmap_core))]
pub use super::trees::{Axis, Part, TREE_REACH, tree_possible};

/// Верхний блок воды в море: низины залиты по эту высоту включительно.
/// У оригинала «уровень моря 63» — это первый воздух над водой, а верхний
/// блок воды стоит на 62 (по картам высот сохранённого мира).
pub const SEA: i32 = 62;

/// Дно мира.
pub const BOTTOM: i32 = crate::world::MIN_Y;

/// Высота, с которой вниз идёт глубинный сланец вместо камня.
const DEEPSLATE_FROM: i32 = 0;

/// Ниже этой высоты пустоты пещер залиты лавой — как в игре.
const LAVA_LEVEL: i32 = -55;

/// Насколько глубоко под поверхностью начинаются пещеры: выше них земля
/// остаётся целой, иначе своды обрушивались бы прямо под ногами.
const CAVE_ROOF: i32 = 6;

/// Биомы, которые мы складываем. Имена — из реестра игры: клиент знает их
/// по своим файлам, и цвет травы, неба и воды берёт оттуда же.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Biome {
    // Море
    Ocean,
    DeepOcean,
    ColdOcean,
    DeepColdOcean,
    FrozenOcean,
    DeepFrozenOcean,
    LukewarmOcean,
    DeepLukewarmOcean,
    WarmOcean,
    MushroomFields,
    // Берег и вода на суше
    Beach,
    SnowyBeach,
    StonyShore,
    River,
    FrozenRiver,
    Swamp,
    MangroveSwamp,
    // Равнинная суша
    Plains,
    SunflowerPlains,
    SnowyPlains,
    IceSpikes,
    Forest,
    FlowerForest,
    BirchForest,
    OldGrowthBirchForest,
    DarkForest,
    Taiga,
    SnowyTaiga,
    OldGrowthPineTaiga,
    OldGrowthSpruceTaiga,
    Jungle,
    SparseJungle,
    BambooJungle,
    Savanna,
    Desert,
    // Высокая суша
    Meadow,
    CherryGrove,
    SavannaPlateau,
    Grove,
    SnowySlopes,
    JaggedPeaks,
    FrozenPeaks,
    StonyPeaks,
    WindsweptHills,
    WindsweptGravellyHills,
    WindsweptForest,
    WindsweptSavanna,
    Badlands,
    ErodedBadlands,
    WoodedBadlands,
    PaleGarden,
    // Под землёй: эти биомы выбираются не по столбцу, а по клетке 4×4×4
    // в толще (src/world/cave_biomes.rs).
    LushCaves,
    DripstoneCaves,
    DeepDark,
    // Незер (src/world/nether.rs). Их номера — после своих биомов
    // (`CUSTOM_BIOMES`): номера прежних записаны в файлах мира.
    NetherWastes,
    CrimsonForest,
    WarpedForest,
    SoulSandValley,
    BasaltDeltas,
    // Энд (src/world/the_end.rs): после биомов Незера.
    TheEnd,
    SmallEndIslands,
    EndMidlands,
    EndHighlands,
    EndBarrens,
    // Только профиль Preview26_3 (`Biome::PREVIEW`): номера — после Энда.
    DappledForest,
    SulfurCaves,
}

impl Biome {
    /// Все биомы по порядку: этот же порядок — их номера в реестре, который
    /// сервер шлёт клиенту.
    pub const ALL: [Biome; 54] = [
        Biome::Ocean,
        Biome::DeepOcean,
        Biome::ColdOcean,
        Biome::DeepColdOcean,
        Biome::FrozenOcean,
        Biome::DeepFrozenOcean,
        Biome::LukewarmOcean,
        Biome::DeepLukewarmOcean,
        Biome::WarmOcean,
        Biome::MushroomFields,
        Biome::Beach,
        Biome::SnowyBeach,
        Biome::StonyShore,
        Biome::River,
        Biome::FrozenRiver,
        Biome::Swamp,
        Biome::MangroveSwamp,
        Biome::Plains,
        Biome::SunflowerPlains,
        Biome::SnowyPlains,
        Biome::IceSpikes,
        Biome::Forest,
        Biome::FlowerForest,
        Biome::BirchForest,
        Biome::OldGrowthBirchForest,
        Biome::DarkForest,
        Biome::Taiga,
        Biome::SnowyTaiga,
        Biome::OldGrowthPineTaiga,
        Biome::OldGrowthSpruceTaiga,
        Biome::Jungle,
        Biome::SparseJungle,
        Biome::BambooJungle,
        Biome::Savanna,
        Biome::Desert,
        Biome::Meadow,
        Biome::CherryGrove,
        Biome::SavannaPlateau,
        Biome::Grove,
        Biome::SnowySlopes,
        Biome::JaggedPeaks,
        Biome::FrozenPeaks,
        Biome::StonyPeaks,
        Biome::WindsweptHills,
        Biome::WindsweptGravellyHills,
        Biome::WindsweptForest,
        Biome::WindsweptSavanna,
        Biome::Badlands,
        Biome::ErodedBadlands,
        Biome::WoodedBadlands,
        Biome::PaleGarden,
        // Пещерные — в конце: номера прежних биомов записаны в файлах мира
        // и меняться не должны.
        Biome::LushCaves,
        Biome::DripstoneCaves,
        Biome::DeepDark,
    ];

    /// Биомы Незера по порядку их номеров: они идут в реестре после своих
    /// биомов (`CUSTOM_BIOMES`), а те — после `ALL`.
    pub const NETHER: [Biome; 5] = [
        Biome::NetherWastes,
        Biome::CrimsonForest,
        Biome::WarpedForest,
        Biome::SoulSandValley,
        Biome::BasaltDeltas,
    ];

    /// Биомы 26.2/26.3 (пятнистый лес и серные пещеры): в реестре идут после
    /// Энда, поэтому номера остальных не сдвигаются. Генерируются только при
    /// `Terrain::with_preview`.
    pub const PREVIEW: [Biome; 2] = [Biome::DappledForest, Biome::SulfurCaves];

    /// Биомы Энда по порядку их номеров: в реестре они идут после биомов
    /// Незера.
    pub const END: [Biome; 5] = [
        Biome::TheEnd,
        Biome::SmallEndIslands,
        Biome::EndMidlands,
        Biome::EndHighlands,
        Biome::EndBarrens,
    ];

    /// Имя биома в реестре игры.
    pub fn name(self) -> &'static str {
        match self {
            Biome::Ocean => "ocean",
            Biome::DeepOcean => "deep_ocean",
            Biome::ColdOcean => "cold_ocean",
            Biome::DeepColdOcean => "deep_cold_ocean",
            Biome::FrozenOcean => "frozen_ocean",
            Biome::DeepFrozenOcean => "deep_frozen_ocean",
            Biome::LukewarmOcean => "lukewarm_ocean",
            Biome::DeepLukewarmOcean => "deep_lukewarm_ocean",
            Biome::WarmOcean => "warm_ocean",
            Biome::MushroomFields => "mushroom_fields",
            Biome::Beach => "beach",
            Biome::SnowyBeach => "snowy_beach",
            Biome::StonyShore => "stony_shore",
            Biome::River => "river",
            Biome::FrozenRiver => "frozen_river",
            Biome::Swamp => "swamp",
            Biome::MangroveSwamp => "mangrove_swamp",
            Biome::Plains => "plains",
            Biome::SunflowerPlains => "sunflower_plains",
            Biome::SnowyPlains => "snowy_plains",
            Biome::IceSpikes => "ice_spikes",
            Biome::Forest => "forest",
            Biome::FlowerForest => "flower_forest",
            Biome::BirchForest => "birch_forest",
            Biome::OldGrowthBirchForest => "old_growth_birch_forest",
            Biome::DarkForest => "dark_forest",
            Biome::Taiga => "taiga",
            Biome::SnowyTaiga => "snowy_taiga",
            Biome::OldGrowthPineTaiga => "old_growth_pine_taiga",
            Biome::OldGrowthSpruceTaiga => "old_growth_spruce_taiga",
            Biome::Jungle => "jungle",
            Biome::SparseJungle => "sparse_jungle",
            Biome::BambooJungle => "bamboo_jungle",
            Biome::Savanna => "savanna",
            Biome::Desert => "desert",
            Biome::Meadow => "meadow",
            Biome::CherryGrove => "cherry_grove",
            Biome::SavannaPlateau => "savanna_plateau",
            Biome::Grove => "grove",
            Biome::SnowySlopes => "snowy_slopes",
            Biome::JaggedPeaks => "jagged_peaks",
            Biome::FrozenPeaks => "frozen_peaks",
            Biome::StonyPeaks => "stony_peaks",
            Biome::WindsweptHills => "windswept_hills",
            Biome::WindsweptGravellyHills => "windswept_gravelly_hills",
            Biome::WindsweptForest => "windswept_forest",
            Biome::WindsweptSavanna => "windswept_savanna",
            Biome::Badlands => "badlands",
            Biome::ErodedBadlands => "eroded_badlands",
            Biome::WoodedBadlands => "wooded_badlands",
            Biome::PaleGarden => "pale_garden",
            Biome::LushCaves => "lush_caves",
            Biome::DripstoneCaves => "dripstone_caves",
            Biome::DeepDark => "deep_dark",
            Biome::NetherWastes => "nether_wastes",
            Biome::CrimsonForest => "crimson_forest",
            Biome::WarpedForest => "warped_forest",
            Biome::SoulSandValley => "soul_sand_valley",
            Biome::BasaltDeltas => "basalt_deltas",
            Biome::TheEnd => "the_end",
            Biome::SmallEndIslands => "small_end_islands",
            Biome::EndMidlands => "end_midlands",
            Biome::EndHighlands => "end_highlands",
            Biome::EndBarrens => "end_barrens",
            Biome::DappledForest => "dappled_forest",
            Biome::SulfurCaves => "sulfur_caves",
        }
    }

    /// Номер биома в реестре: место в списке `ALL`, а у Незера — место
    /// в `NETHER` после всех биомов `ALL` и своих.
    pub fn number(self) -> i32 {
        if let Some(at) = Biome::ALL.iter().position(|biome| *biome == self) {
            return at as i32;
        }

        if let Some(at) = Biome::NETHER.iter().position(|biome| *biome == self) {
            return (Biome::ALL.len() + CUSTOM_BIOMES.len() + at) as i32;
        }

        if let Some(at) = Biome::PREVIEW.iter().position(|biome| *biome == self) {
            return (Biome::ALL.len() + CUSTOM_BIOMES.len() + Biome::NETHER.len() + Biome::END.len() + at) as i32;
        }

        let at = Biome::END
            .iter()
            .position(|biome| *biome == self)
            .unwrap_or_else(|| panic!("биом {:?} забыт в списках ALL, NETHER, END и PREVIEW", self));

        (Biome::ALL.len() + CUSTOM_BIOMES.len() + Biome::NETHER.len() + at) as i32
    }


    /// Биом по короткому имени; биомы 26.3 (`PREVIEW`) известны только в профиле Preview26_3.
    pub fn by_name(name: &str, preview: bool) -> Option<Biome> {
        Biome::ALL.iter().chain(if preview { Biome::PREVIEW.iter() } else { [].iter() }).find(|biome| biome.name() == name).copied()
    }

    /// Биом по номеру в реестре: оригинальные (`ALL`) и биомы 26.3 (`PREVIEW`).
    /// Незер, Энд и свои биомы здесь None, как и раньше.
    pub fn by_number(number: usize) -> Option<Biome> {
        Biome::ALL.get(number).copied().or_else(|| {
            let first = Biome::ALL.len() + CUSTOM_BIOMES.len() + Biome::NETHER.len() + Biome::END.len();
            number.checked_sub(first).and_then(|at| Biome::PREVIEW.get(at)).copied()
        })
    }

    /// Основная температура и влажность биома — те же числа, что в игре
    /// (вики, «Biome» → List of biome climates). По ним клиент выбирает цвет
    /// травы и листвы, а из температуры считается цвет неба.
    pub fn climate(self) -> (f32, f32) {
        match self.name() {
        "ocean" => (0.5, 0.5),
        "deep_ocean" => (0.5, 0.5),
        "cold_ocean" => (0.5, 0.5),
        "deep_cold_ocean" => (0.5, 0.5),
        "frozen_ocean" => (0.0, 0.5),
        "deep_frozen_ocean" => (0.5, 0.5),
        "lukewarm_ocean" => (0.5, 0.5),
        "deep_lukewarm_ocean" => (0.5, 0.5),
        "warm_ocean" => (0.5, 0.5),
        "mushroom_fields" => (0.9, 1.0),
        "beach" => (0.8, 0.4),
        "snowy_beach" => (0.05, 0.3),
        "stony_shore" => (0.2, 0.3),
        "river" => (0.5, 0.5),
        "frozen_river" => (0.0, 0.5),
        "swamp" => (0.8, 0.9),
        "mangrove_swamp" => (0.8, 0.9),
        "plains" => (0.8, 0.4),
        "sunflower_plains" => (0.8, 0.4),
        "snowy_plains" => (0.0, 0.5),
        "ice_spikes" => (0.0, 0.5),
        "forest" => (0.7, 0.8),
        "flower_forest" => (0.7, 0.8),
        "birch_forest" => (0.6, 0.6),
        "old_growth_birch_forest" => (0.6, 0.6),
        "dark_forest" => (0.7, 0.8),
        "taiga" => (0.25, 0.8),
        "snowy_taiga" => (-0.5, 0.4),
        "old_growth_pine_taiga" => (0.3, 0.8),
        "old_growth_spruce_taiga" => (0.25, 0.8),
        "jungle" => (0.95, 0.9),
        "sparse_jungle" => (0.95, 0.8),
        "bamboo_jungle" => (0.95, 0.9),
        "savanna" => (2.0, 0.0),
        "desert" => (2.0, 0.0),
        "meadow" => (0.5, 0.8),
        "cherry_grove" => (0.5, 0.8),
        "savanna_plateau" => (2.0, 0.0),
        "grove" => (-0.2, 0.8),
        "snowy_slopes" => (-0.3, 0.9),
        "jagged_peaks" => (-0.7, 0.9),
        "frozen_peaks" => (-0.7, 0.9),
        "stony_peaks" => (1.0, 0.3),
        "windswept_hills" => (0.2, 0.3),
        "windswept_gravelly_hills" => (0.2, 0.3),
        "windswept_forest" => (0.2, 0.3),
        "windswept_savanna" => (2.0, 0.0),
        "badlands" => (2.0, 0.0),
        "eroded_badlands" => (2.0, 0.0),
        "wooded_badlands" => (2.0, 0.0),
        "pale_garden" => (0.7, 0.8),
        "lush_caves" => (0.5, 0.5),
        "dripstone_caves" => (0.8, 0.4),
        "deep_dark" => (0.8, 0.4),
        // 26.3/26.2: вики, Dappled Forest и Sulfur Caves.
        "dappled_forest" => (0.6, 0.6),
        "sulfur_caves" => (0.8, 0.4),
        "nether_wastes" | "crimson_forest" | "warped_forest" | "soul_sand_valley" | "basalt_deltas" => (2.0, 0.0),
        "the_end" | "small_end_islands" | "end_midlands" | "end_highlands" | "end_barrens" => (0.5, 0.5),
            _ => (0.8, 0.4),
        }
    }

    /// Морской ли это биом: в нём вода стоит до уровня моря.
    pub fn is_ocean(self) -> bool {
        matches!(
            self,
            Biome::Ocean
                | Biome::DeepOcean
                | Biome::ColdOcean
                | Biome::DeepColdOcean
                | Biome::FrozenOcean
                | Biome::DeepFrozenOcean
                | Biome::LukewarmOcean
                | Biome::DeepLukewarmOcean
                | Biome::WarmOcean
        )
    }

    /// Холодный ли биом: в нём идёт снег, а вода сверху замерзает.
    /// Оголяются ли в этом биоме крутые склоны до камня.
    pub fn bares_steep_slopes(self) -> bool {
        matches!(
            self,
            Biome::SnowySlopes
                | Biome::Grove
                | Biome::Meadow
                | Biome::CherryGrove
                | Biome::WindsweptHills
                | Biome::WindsweptForest
                | Biome::WindsweptGravellyHills
                | Biome::StonyShore
        )
    }

    /// Лежит ли снег на земле этого биома на такой высоте. Выше 80 блоков
    /// у оригинала становится холоднее на 1/800 за блок, поэтому на высоких
    /// горах и не снежных биомов лежит снег: у тайги примерно с 160,
    /// у ветреных холмов — со 120.
    pub fn snows_at(self, y: i32) -> bool {
        if self.is_freezing() {
            return true;
        }

        let (temperature, _) = self.climate();

        temperature - 0.00125 * ((y - 80).max(0) as f32) < 0.15
    }

    pub fn is_freezing(self) -> bool {
        matches!(
            self,
            Biome::SnowyPlains
                | Biome::IceSpikes
                | Biome::SnowyTaiga
                | Biome::SnowyBeach
                | Biome::SnowySlopes
                | Biome::Grove
                | Biome::JaggedPeaks
                | Biome::FrozenPeaks
                | Biome::FrozenRiver
                | Biome::FrozenOcean
                | Biome::DeepFrozenOcean
        )
    }
}

/// Шесть чисел, по которым выбирается биом и складывается рельеф.
#[derive(Clone, Copy, Debug)]
pub struct Climate {
    pub continent: f64,
    pub erosion: f64,
    pub weirdness: f64,
    pub temperature: f64,
    pub humidity: f64,
}

impl Climate {
    /// Гребни и долины: `1 - |3|weirdness| - 2|` (вики, «peaks and valleys»).
    pub fn peaks_valleys(&self) -> f64 {
        1.0 - ((3.0 * self.weirdness.abs()) - 2.0).abs()
    }

    /// Уровень температуры, от 0 (мороз) до 4 (жара).
    pub fn temperature_level(&self) -> u8 {
        level(self.temperature, &[-0.45, -0.15, 0.2, 0.55])
    }

    /// Уровень влажности, от 0 (сушь) до 4 (сырость).
    pub fn humidity_level(&self) -> u8 {
        level(self.humidity, &[-0.35, -0.1, 0.1, 0.3])
    }

    /// Старая тайга и снежные рощи встречаются при одной эрозии.
    /// В полосе тайги сохраняем прежний рельеф, иначе сдвигается и
    /// глубина биомов под ним. Переход идёт по влажности между поясами
    /// обычной и старой тайги, без ступеньки на границе клеток.
    fn ridge_weight(&self) -> f64 {
        let taiga = smooth_step((self.humidity - 0.1) / 0.2)
            * smooth_step((self.temperature + 0.5) / 0.05)
            * smooth_step((-0.1 - self.temperature) / 0.05);
        1.0 - taiga
    }

    /// Уровень эрозии, от 0 (горы) до 6 (ровно).
    pub fn erosion_level(&self) -> u8 {
        level(self.erosion, &[-0.78, -0.375, -0.2225, 0.05, 0.45, 0.55])
    }

    /// Уровень гребней и долин.
    pub fn pv_level(&self) -> PeaksValleys {
        let pv = self.peaks_valleys();

        if pv < -0.85 {
            PeaksValleys::Valleys
        } else if pv < -0.2 {
            PeaksValleys::Low
        } else if pv < 0.2 {
            PeaksValleys::Mid
        } else if pv < 0.7 {
            PeaksValleys::High
        } else {
            PeaksValleys::Peaks
        }
    }

    /// Насколько место удалено от моря вглубь суши.
    pub fn land_kind(&self) -> Land {
        match self.continent {
            c if c < -1.05 => Land::Mushroom,
            c if c < -0.455 => Land::DeepOcean,
            c if c < -0.19 => Land::Ocean,
            c if c < -0.11 => Land::Coast,
            c if c < 0.03 => Land::Near,
            c if c < 0.3 => Land::Mid,
            _ => Land::Far,
        }
    }
}

/// Уровни гребней и долин.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PeaksValleys {
    Valleys,
    Low,
    Mid,
    High,
    Peaks,
}

/// Насколько место удалено вглубь суши.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Land {
    Mushroom,
    DeepOcean,
    Ocean,
    Coast,
    Near,
    Mid,
    Far,
}

/// Всё, что нужно знать про столбец мира: считается один раз на место, а не
/// на каждый блок.
#[derive(Clone, Copy, Debug)]
pub struct Column {
    /// Высота последнего непустого блока.
    pub height: i32,
    /// Основание добавленного столба терракоты; исходные плотность и пещеры
    /// ниже него сохраняются. У обычного столбца дополнительной части нет.
    pub hoodoo_base: Option<i32>,
    pub biome: Biome,
    pub climate: Climate,
    /// Именованные октавы 26.3: пещерам не нужны поправки старого климата.
    pub climate_263: bool,
    /// Крутой склон: у соседа с одной стороны земля на четыре блока и
    /// больше выше, чем с другой. Там вместо травы камень. Решает чанк —
    /// ему видны соседние столбцы.
    pub steep: bool,
}

impl Column {
    /// Колонка ровного мира: земля везде одной высоты, биом один.
    pub fn flat(height: i32) -> Column {
        Column {
            height,
            hoodoo_base: None,
            biome: Biome::Plains,
            climate: Climate {
                continent: 0.0,
                erosion: 0.0,
                weirdness: 0.0,
                temperature: 0.0,
                humidity: 0.0,
            },
            steep: false,
            climate_263: false,
        }
    }
}

/// Ширина клетки сетки плотности по горизонтали — как у оригинала.
const CELL_WIDTH: i32 = 4;

/// Высота клетки сетки плотности.
const CELL_HEIGHT: i32 = 8;

/// Опора рельефа в столбце «Обычного» мира.
#[derive(Clone, Copy, Debug)]
struct Relief {
    /// Где лежала бы поверхность без объёмного шума.
    surface: f64,
    /// На сколько блоков шум может её сдвинуть.
    wobble: f64,
    /// Размах второго объёмного шума у подножий и на ветреных холмах.
    rugged: f64,
    /// Доля широких уступов в шуме ветреных холмов, от 0 до 1.
    wide: f64,
    /// Выше этой высоты камня нет.
    cap: f64,
}

impl Relief {
    /// В срезах сохранений 26.3 у рек на равнине в середине около восьми
    /// блоков воды, у рек в ущельях — около двадцати. Ширину и глубину
    /// оцениваем отдельно. На других сидах границы пойм [проверить].
    fn inland_river(&mut self, climate: &Climate) {
        let erosion = climate.erosion;
        let offset = climate.weirdness.abs();
        if offset >= 0.25 || climate.continent <= -0.1 || !(-0.48..0.6).contains(&erosion) {
            return;
        }

        // В поясе ветреных холмов русло расширяется, но меньше со стороны
        // высоких гребней. За пределами долины оставляем исходный склон.
        let upland = smooth_step((climate.continent - 0.3) / 0.2);
        let gorge = smooth_step((-0.09 - erosion) / 0.25);
        let plain = smooth_step((erosion - 0.38) / 0.07) * smooth_step((0.59 - erosion) / 0.07);
        let ridge = smooth_step(climate.weirdness / 0.1);
        let width = 0.057 - 0.012 * upland + 0.03 * gorge + plain * (0.08 - 0.04 * ridge);
        let edge = width + 0.05 - offset;
        if edge <= 0.0 { return; }

        // У каменистого устья склон берега уже задан переходом к морю.
        // Сохраняем его на суше. В глубоком русле продолжаем подводную
        // часть ущелья до моря [проверить на других сидах].
        let channel = smooth_step((-0.21 - erosion) / 0.06)
            * smooth_step(((SEA - 2) as f64 - self.surface) / 5.0);
        let coast = smooth_step((-0.06 - erosion) / 0.12) * (1.0 - channel);
        let influence = smooth_step((climate.continent + 0.1 * (1.0 - coast)) / (0.13 - 0.06 * coast))
            * smooth_step((erosion + 0.48) / 0.21)
            * smooth_step((0.6 - erosion) / 0.06)
            * smooth_step(edge / 0.055);
        let depth = 8.5 + 20.0 * gorge + 1.5 * plain;
        let distance = offset / width;
        let bed = SEA as f64 + depth * (distance - 1.0) * (1.0 + 0.5 * distance.min(1.0));

        // Перестраиваем середину русла и выступы над дном. На краю
        // сохраняем низкие протоки. Небольшой уклон на мелководье убирает
        // перемычки высотой в один блок после округления уровня земли.
        let middle = smooth_step((0.065 - offset) / 0.035);
        let cut = middle.max(smooth_step((self.surface - bed) / 2.5));
        self.surface -= 0.8 * influence * (1.0 - cut) * smooth_step((erosion - 0.12) / 0.24);
        let weight = influence * cut;
        self.surface += (bed - self.surface) * weight;
        // По срезам 26.3 на равнине хватает небольшого подъёма дна.
        // Переход к замёрзшим рекам плавный [проверить на других сидах].
        let water = SEA as f64 - self.surface;
        let warm = smooth_step((climate.temperature + 0.45) / 0.15);
        let shallow = smooth_step((water - 5.0) / 3.0) * smooth_step((12.0 - water) / 2.0);
        // У моря глубокая часть ущелья продолжается под водой. Внутри
        // материка старый дополнительный срез, наоборот, делал ямы глубже
        // замеров 26.3. Оставляем его только у затопленного выхода к морю.
        let outlet = smooth_step((0.09 - climate.continent) / 0.15);
        let shelf = weight * warm * (0.3 * shallow * (1.0 - gorge));
        let continuation = 10.0 * channel * outlet * warm * gorge * smooth_step((water - 6.0) / 5.0)
            * smooth_step((climate.continent + 0.1) / 0.04) * smooth_step((erosion + 0.48) / 0.15)
            * smooth_step((0.065 - offset) / 0.035);
        let shelf = shelf - continuation;
        self.surface += shelf;
        self.wobble += (1.5 - self.wobble) * weight;
        self.rugged *= 1.0 - weight;
        self.cap += (bed + 1.5 - self.cap) * weight + shelf;
    }
}

/// Сетка плотности над участком: значения в узлах через 4 блока по
/// горизонтали и 8 по высоте. Между узлами плотность интерполируется,
/// ниже сетки — заведомо камень, выше — заведомо воздух.
pub struct ReliefGrid {
    mouths: Option<Box<Mouths>>,
    x0: i32,
    z0: i32,
    across_z: i32,
    y0: i32,
    layers: i32,
    nodes: Vec<f64>,
}

/// Воздушные прослойки в верхней части склона. Индексы по X и Z в блоках.
struct Mouths {
    stride: usize,
    spans: Vec<(i16, i16)>,
}

impl ReliefGrid {
    /// Плотность в узле сетки.
    fn node(&self, cx: i32, cz: i32, layer: i32) -> f64 {
        self.nodes[((cx * self.across_z + cz) * self.layers + layer) as usize]
    }

    /// Камень ли в этом месте.
    pub fn solid(&self, x: i32, y: i32, z: i32) -> bool {
        self.density(x, y, z) > 0.0
    }

    /// Та же плотность для локальной подгонки рельефа структур.
    pub(super) fn density(&self, x: i32, y: i32, z: i32) -> f64 {
        if y > 80 && let Some(mouths) = &self.mouths {
            let i = (x - self.x0) as usize * mouths.stride + (z - self.z0) as usize;
            let (bottom, top) = mouths.spans[i];
            if (i32::from(bottom)..=i32::from(top)).contains(&y) { return -1.0; }
        }
        if y < self.y0 {
            return f64::from(self.y0 - y);
        }

        let layer = (y - self.y0) / CELL_HEIGHT;

        if layer >= self.layers - 1 {
            return -f64::from(y - self.y0 - (self.layers - 1) * CELL_HEIGHT + 1);
        }

        let (cx, cz) = ((x - self.x0) / CELL_WIDTH, (z - self.z0) / CELL_WIDTH);
        let tx = ((x - self.x0) % CELL_WIDTH) as f64 / CELL_WIDTH as f64;
        let tz = ((z - self.z0) % CELL_WIDTH) as f64 / CELL_WIDTH as f64;
        let ty = ((y - self.y0) % CELL_HEIGHT) as f64 / CELL_HEIGHT as f64;

        let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
        let at = |dx: i32, dy: i32, dz: i32| self.node(cx + dx, cz + dz, layer + dy);

        let bottom = lerp(
            lerp(at(0, 0, 0), at(1, 0, 0), tx),
            lerp(at(0, 0, 1), at(1, 0, 1), tx),
            tz,
        );
        let top = lerp(
            lerp(at(0, 1, 0), at(1, 1, 0), tx),
            lerp(at(0, 1, 1), at(1, 1, 1), tx),
            tz,
        );

        lerp(bottom, top, ty)
    }

    /// Высота верхнего камня в столбце.
    pub fn top(&self, x: i32, z: i32) -> i32 {
        let highest = self.y0 + (self.layers - 1) * CELL_HEIGHT;

        (self.y0..highest)
            .rev()
            .find(|&y| self.solid(x, y, z))
            .unwrap_or(self.y0 - 1)
    }
}

/// Сетка шумов пещер: в узлах через 4 блока по горизонтали и 8 по высоте
/// три значения — два шума ходов и шум полостей.
pub struct CaveGrid {
    x0: i32,
    z0: i32,
    across_z: i32,
    y0: i32,
    layers: i32,
    nodes: Vec<[f64; 3]>,
    preview: bool,
}

impl CaveGrid {
    /// Пусто ли в этом месте: шумы тянутся между узлами, пороги — как
    /// ниже в `hollow_by`.
    /// `depth` — сколько камня над местом: у самой поверхности залы
    /// сходят на нет, остаются только узкие ходы.
    pub fn hollow(&self, x: i32, y: i32, z: i32, depth: i32) -> bool {
        hollow_by(self.values(x, y, z), y, depth, self.preview)
    }

    /// Вики, World generation: полости взаимодействуют с плотностью склона.
    /// У опыта A6 прежний независимый порог выедал тело гор после роутера.
    fn hollow_protected(&self, x: i32, y: i32, z: i32, depth: i32, protection: f64) -> bool {
        let mut values = self.values(x, y, z);
        values[2] -= protection;
        hollow_by(values, y, depth, self.preview)
    }

    fn values(&self, x: i32, y: i32, z: i32) -> [f64; 3] {
        let (cx, cz) = ((x - self.x0) / CELL_WIDTH, (z - self.z0) / CELL_WIDTH);
        let layer = (y - self.y0) / CELL_HEIGHT;
        let tx = ((x - self.x0) % CELL_WIDTH) as f64 / CELL_WIDTH as f64;
        let tz = ((z - self.z0) % CELL_WIDTH) as f64 / CELL_WIDTH as f64;
        let ty = ((y - self.y0) % CELL_HEIGHT) as f64 / CELL_HEIGHT as f64;

        let at = |dx: i32, dy: i32, dz: i32| {
            &self.nodes[(((cx + dx) * self.across_z + cz + dz) * self.layers + layer + dy) as usize]
        };
        let mut values = [0.0; 3];

        for (index, value) in values.iter_mut().enumerate() {
            let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
            let corner = |dx: i32, dy: i32, dz: i32| at(dx, dy, dz)[index];
            let bottom = lerp(
                lerp(corner(0, 0, 0), corner(1, 0, 0), tx),
                lerp(corner(0, 0, 1), corner(1, 0, 1), tx),
                tz,
            );
            let top = lerp(
                lerp(corner(0, 1, 0), corner(1, 1, 0), tx),
                lerp(corner(0, 1, 1), corner(1, 1, 1), tx),
                tz,
            );

            *value = lerp(bottom, top, ty);
        }

        values
    }
}

/// Пусто ли место при таких шумах пещер.
///
/// Ходы — там, где оба шума ходов близки к нулю: так пустота тянется
/// ниточкой по линии их пересечения. Полости — где шум полостей выше порога.
fn hollow_by([along, across, room]: [f64; 3], y: i32, depth: i32, preview: bool) -> bool {
    let fy = y as f64;

    // У самого дна пещеры сходят на нет: по замерам оригинала ниже −54
    // пустот в семь раз меньше, чем было у нас, и лава там — лужи на
    // дне редких пещер, а не сплошное море.
    let floor = smooth_step((fy + 65.0) / if preview { 24.0 } else { 20.0 });
    // Сужение ходов не должно убирать лавовые лужи у дна: там их площадь
    // измеряется отдельно от сухих полостей выше −55.
    let width = if preview { 0.075 + 0.04 * (1.0 - smooth_step((fy + 55.0) / 4.0)) } else { 0.09 };
    let width = width * (0.3 + 0.7 * floor) * (1.0 - 0.45 * smooth_step((fy - 45.0) / 30.0));

    if along.abs() < width && across.abs() < width {
        return true;
    }

    // Полости: чем глубже, тем чаще — до глубинного сланца; у дна
    // снова реже. Выше нуля у оригинала пустот больше, чем кажется: там и
    // пещеры, и подземные озёра.
    let deep = ((SEA - y) as f64 / 100.0).clamp(0.0, 1.0);
    let shallow = smooth_step((fy + 10.0) / 30.0) * (1.0 - smooth_step((fy - 35.0) / 25.0));

    // У самой поверхности залов почти нет: по замерам оригинала пустот
    // в верхних 30 блоках под землёй втрое меньше, чем выходило у нас.
    // В толще гор (выше ~100) оригинал оставляет пещеры и у поверхности.
    let roof = (1.0 - smooth_step((depth - CAVE_ROOF) as f64 / 26.0)) * (1.0 - smooth_step((fy - 80.0) / 40.0));

    // В толще гор, выше ~80, у оригинала пещер у поверхности заметно больше,
    // чем в равнинной земле: нависаний там почти каждый пятый столбец.
    let peaks = smooth_step((fy - 75.0) / 45.0);

    // Добавка у перехода к сланцу не должна распространяться до дна:
    // иначе избыток залов около −48 сопровождается их нехваткой около −16.
    let below = if preview {
        0.08 * smooth_step((fy + 32.0) / 16.0) * (1.0 - smooth_step((fy + 8.0) / 8.0))
    } else {
        0.03 * smooth_step((-10.0 - fy) / 20.0)
    };

    let shallow_weight = if preview { 0.14 } else { 0.2 };
    room > 0.405 - 0.08 * deep - shallow_weight * shallow - 0.2 * peaks - below + 0.3 * (1.0 - floor) + 0.2 * roof
}

/// Какой рельеф складывать: как у оригинала или наш плавный.
///
/// Под землёй они одинаковы — пещеры, руда, породы. Различается только
/// поверхность: у оригинала она обрывистая, с уступами и высокими горами,
/// у «Супер плавности» — мягкая, без резких перепадов.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// Обычный мир — подгоняется к ванильным замерам.
    Vanilla,
    /// «Супер плавность» — рельеф, каким он был до подгонки под ваниль.
    Smooth,
}

/// Сила мелкой объёмной неровности у подножий гор.
const MOUNTAIN_FOOT: f64 = 20.0;

/// Свой биом «осенний лес»: генерируется в точности как обычный лес, но
/// листва и трава у него осенние. Идёт в реестре биомов сразу после всех
/// биомов оригинала (`Biome::ALL`), поэтому номера оригинальных не сдвигаются.
pub const AUTUMN_FOREST: &str = "mcsheriffanya:autumn_forest";

/// Свои биомы сверх оригинальных — по порядку их номеров в реестре.
pub const CUSTOM_BIOMES: [&str; 1] = [AUTUMN_FOREST];

/// Номер «осеннего леса» в реестре биомов.
pub fn autumn_forest_number() -> u16 {
    Biome::ALL.len() as u16
}

/// Сколько всего биомов в реестре: оригинальные, свои и Незера.
pub fn biome_registry_size() -> usize {
    Biome::ALL.len() + CUSTOM_BIOMES.len() + Biome::NETHER.len() + Biome::END.len()
}

/// То же в профиле Preview26_3: после Энда идут биомы 26.3 (`Biome::PREVIEW`).
pub fn biome_registry_size_preview() -> usize {
    biome_registry_size() + Biome::PREVIEW.len()
}

/// Включены ли редкие осенние пятна в обычном лесу (`autumn-forests`
/// в config/mcsa.properties). Выключено — мир как у оригинала; проверки
/// гоняются с выключенным.
pub static AUTUMN_FORESTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Розоватая трава и чуть больше лепестков в вишнёвых рощах
/// (`pink-cherry-groves`).
pub static PINK_CHERRY_GROVES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Серные пещеры: масштаб пятен по горизонтали и вертикали, порог шума, поправка к порогу у краёв
/// промежутка глубин, границы климата и глубины в блоках.
const SULFUR_SCALE: (f64, f64) = (28.0, 14.0);
const SULFUR_THRESHOLD: f64 = 0.21;
const SULFUR_EDGE: f64 = 0.1;
const SULFUR_EROSION: f64 = 0.45;
const SULFUR_WEIRDNESS: f64 = 0.3;
const SULFUR_CONTINENT: (f64, f64) = (-0.45, 0.3);
const SULFUR_DEPTH: (i32, i32) = (32, 112);

/// Насколько плато поднято над обычной сушей.
const PLATEAU: f64 = 42.0;

/// Насколько русло реки глубже кромки воды посередине.
const RIVER_DEPTH: f64 = 14.0;

/// Как круто поднимается берег реки: блоков на единицу гребней и долин.
const RIVER_BANK: f64 = 300.0;

/// Вид хребта фиксируется при создании мира, чтобы не получить шов при обновлении.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Hills { Legacy, Gentle, Broad }

/// Рельеф мира: набор шумов от одного семени.
pub struct Terrain {
    /// Контур на момент обновления. Он один для всех потоков и не растёт
    /// при открытии или сохранении соседних чанков.
    #[cfg(not(seedmap_core))]
    pub(super) edges: Option<Box<super::terrain_edges::Edges>>,
    /// Пологие ветреные холмы новых миров. Старые сохраняют свой профиль.
    pub(super) hills: Hills,
    /// Опыт A6: включается только MCSA_A6_DENSITY=1, приёмка не пройдена [проверить].
    density_router: Option<Box<terrain_density::Router>>,
    /// Фазы климата 26.3; старые профили оставляют прежние шумы.
    climate_fields: Option<Box<climate_noise::ClimateFields>>,
    continent: Noise,
    erosion: Noise,
    weirdness: Noise,
    temperature: Noise,
    humidity: Noise,
    /// Мелкая неровность поверхности — чтобы склоны не были гладкими.
    detail: Noise,
    /// Объёмный шум «Обычного» рельефа: скалы, обрывы, нависания.
    relief: Noise,
    /// Подземные водоёмы: где пещера залита и до какого уровня.
    flood: Noise,
    flood_level: Noise,
    /// Крупные полости под землёй.
    caves: Noise,
    /// Узкие ходы: их прокладывают два шума сразу.
    tunnels: Noise,
    tunnels_across: Noise,
    /// Где реки широкие, а где узкие.
    river_width: Noise,
    style: Style,
    seed: i64,
    /// Полосы терракоты бесплодных земель: какая терракота на какой высоте
    /// (по кругу через 192 блока), своя раскладка у каждого мира.
    bands: [&'static str; 192],
    /// Профиль Preview26_3: пятнистый лес, серные пещеры, лагеря. У мира 26.1.2
    /// выключено, и его генерация остаётся прежней.
    preview: bool,
    /// Серные пещеры 26.2: пятна биома и распределение серы и киновари.
    sulfur: Noise,
}

#[cfg(test)]
#[path = "terrain_census.rs"]
mod census;
#[path = "biome_distribution.rs"]
mod distribution;
#[path = "climate_noise.rs"]
mod climate_noise;
#[path = "terrain_density.rs"]
mod terrain_density;

impl Terrain {
    /// Заводит рельеф от семени мира. Каждому шуму достаётся своё семя, иначе
    /// климат и рельеф повторяли бы друг друга.
    pub fn new(seed: i64, style: Style) -> Terrain {
        Terrain {
            #[cfg(not(seedmap_core))]
            edges: None,
            hills: Hills::Broad,
            density_router: None,
            climate_fields: None,
            continent: Noise::new(seed),
            erosion: Noise::new(seed ^ 0x51_7C_C1_B7),
            weirdness: Noise::new(seed ^ 0x27_22_0A_95),
            temperature: Noise::new(seed ^ 0x6E_8D_1B_57),
            humidity: Noise::new(seed ^ 0x1B_87_35_4D),
            detail: Noise::new(seed ^ 0x3A_9F_04_E1),
            relief: Noise::new(seed ^ 0x5D_21_E8_3F),
            flood: Noise::new(seed ^ 0x2B_6A_D4_71),
            flood_level: Noise::new(seed ^ 0x49_0C_97_E5),
            caves: Noise::new(seed ^ 0x64_C3_9A_11),
            tunnels: Noise::new(seed ^ 0x12_7D_55_09),
            tunnels_across: Noise::new(seed ^ 0x7E_41_B0_23),
            river_width: Noise::new(seed ^ 0x33_E9_6C_5B),
            style,
            seed,
            bands: terracotta_bands(seed),
            preview: false,
            sulfur: Noise::new(seed ^ 0x5C_1F_0A_77),
        }
    }

    /// Включает генерацию 26.2/26.3 (только профиль Preview26_3).
    pub fn with_preview(mut self, preview: bool) -> Terrain {
        self.preview = preview;
        self.density_router = (preview && self.style == Style::Vanilla
            && std::env::var("MCSA_A6_DENSITY").is_ok_and(|v| v == "1"))
            .then(|| Box::new(terrain_density::Router::new(self.seed)));
        self.climate_fields = (preview && self.style == Style::Vanilla).then(|| Box::new(climate_noise::ClimateFields::new(self.seed)));
        self.bands = if preview { preview_terracotta_bands(self.seed) } else { terracotta_bands(self.seed) };
        self
    }

    /// Шум серных пещер для пятен (`part` 0) и для выбора между серой и киноварью (`part` 1).
    pub fn sulfur_noise(&self, part: u32, x: i32, y: i32, z: i32) -> f64 {
        let (x, y, z) = (f64::from(x), f64::from(y), f64::from(z));
        if part == 0 {
            self.sulfur.octaves3(x / SULFUR_SCALE.0, y / SULFUR_SCALE.1, z / SULFUR_SCALE.0, 2)
        } else {
            self.sulfur.octaves3(x / 14.0 + 311.0, y / 7.0 + 97.0, z / 14.0 - 173.0, 2)
        }
    }

    /// Серная пещера в клетке 4×4×4 с серединой (x, y, z) под столбцом `column`.
    /// В климате 26.3 выбирается общим расстоянием до интервалов биомов;
    /// перечисленные ниже шумовые пороги сохранены для старого климата.
    /// Вики, Sulfur Caves: на глубине пышных и капельниковых пещер, низкая странность,
    /// высокая эрозия, умеренная континентальность, мелкие разорванные пятна.
    /// Пороги подобраны по переписи официального 26.3 (tools/measure/census_263.py):
    /// доля клеток 0,0016, глубина 32–112 блоков (пик 64–80), над ровной сушей и берегом.
    pub fn sulfur_cell(&self, column: &Column, x: i32, y: i32, z: i32) -> bool {
        if !self.preview {
            return false;
        }

        if column.climate_263 {
            return super::cave_biomes::cave_biome_263(&column.climate, f64::from(column.height - y) / 128.0)
                == Some(Biome::SulfurCaves);
        }

        let depth = column.height - y;
        let climate = &column.climate;

        if !(SULFUR_DEPTH.0..=SULFUR_DEPTH.1).contains(&depth)
            || climate.erosion < SULFUR_EROSION
            || climate.weirdness.abs() > SULFUR_WEIRDNESS
            || !(SULFUR_CONTINENT.0..=SULFUR_CONTINENT.1).contains(&climate.continent)
        {
            return false;
        }

        // Глубже и мельче середины пятно реже: пик 64–80 блоков.
        let lean = ((depth as f64 - 72.0).abs() / 40.0).min(1.0) * SULFUR_EDGE;

        self.sulfur_noise(0, x, y, z) > SULFUR_THRESHOLD + lean
    }

    /// Генерируется ли содержимое 26.2/26.3.
    pub fn preview(&self) -> bool {
        self.preview
    }

    /// Ключ кэшей генерации: профиль влияет на высоту и декорации даже
    /// при одинаковом семени. Стиль занимает младший бит, 26.3 — следующий,
    /// опытная плотность A6 — третий. Старшие биты различают контуры
    /// двух обновлённых миров, даже если у них совпадают семена.
    pub fn generation_profile(&self) -> u64 {
        let flags = u64::from(self.style == Style::Vanilla) | (u64::from(self.preview) << 1)
            | (u64::from(self.density_router.is_some()) << 2)
            | (if self.preview && self.style == Style::Vanilla { self.hills as u64 } else { 0 } << 4);
        #[cfg(not(seedmap_core))]
        if let Some(edges) = &self.edges {
            return flags | edges.cache_key();
        }
        flags
    }

    /// Семя мира, от которого заведены шумы.
    pub fn seed(&self) -> i64 {
        self.seed
    }

    /// Какой рельеф складывается.
    pub fn style(&self) -> Style {
        self.style
    }

    /// Плавный рельеф — для проверок, которым не важен стиль.
    #[cfg(all(test, not(seedmap_core)))]
    pub fn smooth(seed: i64) -> Terrain {
        Terrain::new(seed, Style::Smooth)
    }

    /// Климат в этом месте. Масштабы подобраны так, чтобы материк читался на
    /// километрах, эрозия — на сотнях блоков, гребни — на десятках.
    ///
    /// Сумма октав жмётся к середине: сами по себе её значения почти не
    /// доходят до краёв, и тогда весь мир оказывается одного климата — вечный
    /// лес без пустынь и снегов. Поэтому каждое значение растягивается на весь
    /// промежуток от -1 до 1. Континентальность «Обычного» подобрана по
    /// переписи сохранённого мира; прежняя растяжка оставлена «Супер плавности».
    pub fn climate_at(&self, x: i32, z: i32) -> Climate {
        self.raw_climate_at(x, z)
    }

    fn raw_climate_at(&self, x: i32, z: i32) -> Climate {
        if let Some(fields) = &self.climate_fields { return fields.at(x, z); }
        // Температура и влажность решают только биом, а биом у оригинала
        // один на клетку 4×4: берём их в середине клетки. Так граница биома
        // — и край льда на воде — идёт ломаной по клеткам, а не дугой.
        let (cell_x, cell_z) = (((x & !3) + 2) as f64, ((z & !3) + 2) as f64);
        let (x, z) = (x as f64, z as f64);

        // В узлах решётки шум Перлина равен нулю, и через каждые 400 блоков
        // странность обнулялась бы — ноль у неё значит русло реки, и
        // по миру шли бы ямки-русла в клетку. У «Обычного» узлы сдвинуты на
        // дробную долю; «Супер плавность» остаётся прежней, чтобы её миры
        // не получили швов.
        let off = match self.style {
            Style::Vanilla => 0.371,
            Style::Smooth => 0.0,
        };

        // https://minecraft.wiki/w/World_generation: «Continentalness».
        // Моря прежней модели были слишком широкими: медиана расстояния
        // до суши в тёплом море доходила до 367 блоков против 82 у оригинала.
        // Меняется длина волны, а не квантили доли моря [проверить: дальние окна].
        let continent_scale = if self.preview && self.style == Style::Vanilla { 1200.0 } else { 2400.0 };
        let raw_continent = self.continent.octaves(x / continent_scale + off, z / continent_scale + off, 4);
        let continent = match self.style {
            Style::Vanilla if self.preview && raw_continent * 1.8 - 0.12 < -1.0 => {
                // https://minecraft.wiki/w/World_generation: «Mushroom fields».
                // Диапазон -1,2…-1,05 был недостижим из-за обрезки на -1.
                (raw_continent * 1.8 - 0.12).max(-1.2)
            }
            Style::Vanilla => measured_continent(raw_continent),
            Style::Smooth => stretch(raw_continent, 2.4, 0.42),
        };
        // Мелкие октавы дают границе рябь на десятках блоков. У морей
        // свой размах температур: по переписи у них больше крайних типов.
        // На суше и у «Супер плавности» температура остаётся прежней.
        let temperature = stretch(
            self.temperature.octaves(cell_x / 1700.0 + off, cell_z / 1700.0 + off, 5),
            2.0,
            0.0,
        );
        let temperature = if self.style == Style::Vanilla && continent < -0.19 {
            ocean_temperature(temperature)
        } else {
            temperature
        };

        Climate {
            continent,
            // У «Обычного» эрозия размашистее: горы занимают заметную часть
            // суши, как у оригинала. «Супер плавность» остаётся прежней.
            erosion: stretch(
                self.erosion.octaves(x / 900.0 + off, z / 900.0 + off, 3),
                match self.style {
                    Style::Vanilla => 3.2,
                    Style::Smooth => 2.1,
                },
                0.0,
            ),
            weirdness: self.narrow_rivers(
                stretch(self.weirdness.octaves(x / 600.0 + off, z / 600.0 + off, 3), 2.1, 0.0),
                continent,
                x,
                z,
            ),
            temperature,
            humidity: stretch(
                self.humidity.octaves(cell_x / 1200.0 + off, cell_z / 1200.0 + off, 5),
                2.2,
                0.0,
            ),
        }
    }

    /// Сужает реки: у самого нуля странность растягивается в `k` раз, так
    /// что полоса долины (и биом реки) выходит в `k` раз уже. Дальше от нуля
    /// растяжка сходит на нет, и прочие биомы не сдвигаются.
    ///
    /// У моря реки широкие, как у оригинала в устьях; вглубь суши — узкие,
    /// но местами, по медленному шуму, снова разливаются широко.
    fn narrow_rivers(&self, weirdness: f64, continent: f64, x: f64, z: f64) -> f64 {
        if self.style != Style::Vanilla || weirdness.abs() >= 0.2 {
            return weirdness;
        }

        let inland = smooth_step((continent + 0.15) / 0.15);
        let wide = smooth_step((self.river_width.octaves(x / 1500.0 + 0.37, z / 1500.0 + 0.37, 2) - 0.15) / 0.3);
        let k = 1.0 + 1.3 * inland * (1.0 - wide);

        // g(u) = u + (k-1)·u·(1 - u/0.2)²: g(0) = 0, g'(0) = k, g(0.2) = 0.2,
        // и при k < 4 функция возрастает — порядок значений не ломается.
        let u = weirdness.abs();
        let grown = u + (k - 1.0) * u * (1.0 - u / 0.2).powi(2);

        grown.copysign(weirdness)
    }

    /// Осеннее ли здесь пятно обычного леса: редкие участки по медленному
    /// шуму, около двух-трёх сотых площади лесов.
    pub fn autumn_at(&self, x: i32, z: i32) -> bool {
        self.autumn_enabled_at(x, z, AUTUMN_FORESTS.load(std::sync::atomic::Ordering::Relaxed))
    }

    pub fn autumn_enabled_at(&self, x: i32, z: i32, enabled: bool) -> bool {
        enabled && self.detail.octaves(x as f64 / 260.0 - 733.0, z as f64 / 260.0 + 911.0, 2) > 0.4
    }

    /// Всё про столбец: высота поверхности и биом.
    ///
    /// У «Обычного» мира высоту даёт объёмная плотность, поэтому для одного
    /// столбца строится маленькая сетка из четырёх опорных столбцов — та же,
    /// что у чанка, и ответ выходит тем же.
    pub fn column_at(&self, x: i32, z: i32) -> Column {
        match self.style {
            Style::Smooth => self.column_in(x, z, None),
            Style::Vanilla => {
                let grid = self.relief_grid(x, z, x, z);

                self.column_in(x, z, Some(&grid))
            }
        }
    }

    /// Вики, Eroded Badlands: «only generate at lower elevations».
    /// Отдельный покров из крутых столбов, а не ещё одна плавная волна
    /// рельефа. Сетка источников мировая: порядок чанков на форму не влияет.
    /// [проверить] распределение форм за пределами измеренных участков.
    fn hoodoo_top(&self, x: i32, z: i32, base: i32) -> i32 {
        if !(SEA - 1..112).contains(&base) {
            return base;
        }
        let fade = 1.0 - smooth_step((f64::from(base) - 80.0) / 32.0);
        let (cx, cz) = (x.div_euclid(20), z.div_euclid(20));
        let mut top = base;
        for sx in cx - 1..=cx + 1 {
            for sz in cz - 1..=cz + 1 {
                let mut random = Random::new(self.seed ^ cell_seed((sx, 0, sz)) ^ 0x484F_4F44_4F4F);
                if !random.next().is_multiple_of(3) {
                    continue;
                }
                let px = sx * 20 + 4 + (random.next() % 12) as i32;
                let pz = sz * 20 + 4 + (random.next() % 12) as i32;
                let rx = 2.0 + (random.next() % 5) as f64;
                let rz = 2.0 + (random.next() % 5) as f64;
                let r2 = (f64::from(x - px) / rx).powi(2) + (f64::from(z - pz) / rz).powi(2);
                if r2 >= 1.0 {
                    continue;
                }
                let height = 12.0 + (random.next() % 37) as f64;
                let rise = (height * fade * (1.0 - r2 * r2).sqrt()).floor() as i32;
                top = top.max(base + rise);
            }
        }
        top
    }

    /// Вики, Terrain features: «192 layers», «at most 7 blocks».
    /// Одна раскладка на весь мир, одинаковый сдвиг всех полос столбца.
    fn terracotta_band(&self, x: i32, y: i32, z: i32) -> &'static str {
        let shift = (self.detail.octaves(x as f64 / 60.0, z as f64 / 60.0 + 500.0, 2) * 6.0) as i32;
        self.bands[(y + shift).rem_euclid(192) as usize]
    }

    /// Столбец, когда сетка плотности уже построена (или не нужна).
    pub fn column_in(&self, x: i32, z: i32, grid: Option<&ReliefGrid>) -> Column {
        let climate = self.climate_at(x, z);
        let base_height = match grid {
            Some(grid) => grid.top(x, z),
            None => self.smooth_height(&climate, x, z),
        };

        // Биом, как у оригинала, один на клетку 4×4 и решается по её
        // середине. Иначе земля (трава, песок, снег) шла бы по границе
        // одних столбцов, а цвета у клиента — по границе клеток, и на стыке
        // биомов выходили бы кривые куски.
        let biome = self.biome_with_climate(&climate, x, z);
        let height = if self.preview && biome == Biome::ErodedBadlands {
            self.hoodoo_top(x, z, base_height)
        } else { base_height };

        Column {
            height,
            hoodoo_base: (height > base_height).then_some(base_height),
            biome,
            climate,
            climate_263: self.climate_fields.is_some(),
            steep: false,
        }
    }

    /// Тот же выбор, что у столбца, без расчёта высоты для карты.
    #[allow(dead_code)] // чистый запрос карты, сервер использует готовый климат
    pub fn biome_at(&self, x: i32, z: i32) -> Biome {
        let (middle_x, middle_z) = ((x & !3) + 2, (z & !3) + 2);
        self.biome_with_climate(&self.climate_at(middle_x, middle_z), middle_x, middle_z)
    }

    /// Температура именно биомной клетки для затухания айсбергов. Климат
    /// пещер и рельефа остаётся исходным (вики, World generation).
    #[allow(dead_code)] // в чистой карте нет айсбергов
    pub fn surface_temperature_at(&self, x: i32, z: i32) -> f64 {
        let (x,z) = ((x & !3)+2,(z & !3)+2);
        let c = self.biome_input(&self.climate_at(x,z),x,z);
        self.biome_climate(&c).temperature
    }

    // Вики, World generation: «Temperature» задаёт одну шкалу для мелкого
    // и глубокого моря. Раздельная подгонка площадей создавала тёплые языки
    // только из-за перехода глубины при неизменной температуре.
    // [проверить] доли холодных поясов за пределами измеренных окон 26.3.
    fn biome_climate(&self, climate: &Climate) -> Climate {
        if self.style != Style::Vanilla || self.preview { return *climate; }
        distribution::mapped(climate, &distribution::CALIBRATED)
    }

    fn biome_with_climate(&self, climate: &Climate, x: i32, z: i32) -> Biome {
        let (middle_x, middle_z) = ((x & !3) + 2, (z & !3) + 2);
        if (x, z) == (middle_x, middle_z) {
            self.cell_biome(climate, middle_x, middle_z)
        } else {
            self.cell_biome(&self.climate_at(middle_x, middle_z), middle_x, middle_z)
        }
    }

    /// Биом клетки 4×4 по климату её середины.
    ///
    /// Снежные склоны и рощи по таблице вики бывают и в умеренном климате —
    /// на горах. Но там, где шум эрозии лишь краем заходит за порог, выходят
    /// крапинки в одну-три клетки: пятно снега посреди леса. Такая клетка,
    /// если у неё меньше двух горных соседей, берёт биом соседа.
    fn cell_biome(&self, climate: &Climate, middle_x: i32, middle_z: i32) -> Biome {
        let input = self.biome_input(climate, middle_x, middle_z);
        let adjusted = self.biome_climate(&input);
        let climate = &adjusted;
        let mut biome = biome_of(climate);

        // 26.3: пятнистый лес на месте равнин в умеренно холодном и очень сухом
        // климате при положительной странности. Вики, Dappled Forest:
        // https://minecraft.wiki/w/Dappled_Forest — «positive weirdness».
        // Прежний порог 0,4 исключал значительную часть подходящего климата.
        if self.preview && biome == Biome::Plains && dappled_climate(climate) {
            biome = Biome::DappledForest;
        }

        if !matches!(biome, Biome::SnowySlopes | Biome::Grove) || climate.temperature_level() == 0 {
            return biome;
        }

        let mountain = |biome: Biome| {
            matches!(biome, Biome::SnowySlopes | Biome::Grove | Biome::JaggedPeaks | Biome::FrozenPeaks)
        };
        let mut lowland = None;
        let mut high = 0;

        for (dx, dz) in [(4, 0), (-4, 0), (0, 4), (0, -4)] {
            let near_climate = self.climate_at(middle_x + dx, middle_z + dz);
            let near_climate = self.biome_input(&near_climate, middle_x + dx, middle_z + dz);
            let near_climate = self.biome_climate(&near_climate);
            let near = biome_of(&near_climate);

            if mountain(near) {
                high += 1;
            } else if lowland.is_none() {
                lowland = Some(near);
            }
        }

        match lowland {
            Some(near) if high < 2 => near,
            _ => biome,
        }
    }

    // Небольшое искривление границ только у биомов: прямой двумерный шум
    // почти не оставлял мелких краевых пятен, видимых в переписи оригинала.
    // Вики, World generation, «horizontal coordinates». Это собственная
    // модель, не алгоритм оригинала [проверить: вид границ на местности].
    fn biome_input(&self, climate: &Climate, x: i32, z: i32) -> Climate {
        if self.style != Style::Vanilla || self.preview { return *climate; }
        // https://minecraft.wiki/w/World_generation: «horizontal coordinates».
        // Искривление медленнее биомной клетки: прежние 12 блоков
        // перебрасывали соседей через порог и дробили пустыню на 16 м².
        // Старые миры сохраняют прежнюю геометрию; масштаб 26.3 — наш.
        let scale = if self.preview { 96.0 } else { 12.0 };
        let dx = self.detail.octaves(f64::from(x)/scale+0.37, f64::from(z)/scale+0.37, 2)*10.0;
        let dz = self.detail.octaves(f64::from(x)/scale+183.37, f64::from(z)/scale-97.37, 2)*10.0;
        self.climate_at(x+dx.round() as i32,z+dz.round() as i32)
    }

    /// Камень ли в этом месте рельефа (без пещер).
    pub fn solid_in(
        &self,
        grid: Option<&ReliefGrid>,
        column: &Column,
        x: i32,
        y: i32,
        z: i32,
    ) -> bool {
        if column.hoodoo_base.is_some_and(|base| y > base && y <= column.height) {
            return true;
        }
        match grid {
            Some(grid) => grid.solid(x, y, z),
            None => y <= column.height,
        }
    }

    /// Сетка плотности, покрывающая блоки от (x_from, z_from) до (x_to, z_to)
    /// включительно. Опорные столбцы — через каждые 4 блока, узлы по высоте —
    /// через каждые 8, как у оригинала; между узлами плотность плавно
    /// интерполируется. Узлы считаются только в полосе, где плотность может
    /// сменить знак: ниже неё заведомо камень, выше — заведомо воздух.
    pub fn relief_grid(&self, x_from: i32, z_from: i32, x_to: i32, z_to: i32) -> ReliefGrid {
        self.relief_grid_inner(x_from, z_from, x_to, z_to, true)
    }

    fn relief_grid_inner(&self, x_from: i32, z_from: i32, x_to: i32, z_to: i32, check_width: bool) -> ReliefGrid {
        let x0 = x_from.div_euclid(CELL_WIDTH) * CELL_WIDTH;
        let z0 = z_from.div_euclid(CELL_WIDTH) * CELL_WIDTH;
        let across_x = (x_to.div_euclid(CELL_WIDTH) * CELL_WIDTH - x0) / CELL_WIDTH + 2;
        let across_z = (z_to.div_euclid(CELL_WIDTH) * CELL_WIDTH - z0) / CELL_WIDTH + 2;

        if let Some(router) = &self.density_router {
            return router.grid(x0, z0, across_x, across_z, |x, z| self.climate_at(x, z));
        }

        let mut reliefs = Vec::with_capacity((across_x * across_z) as usize);
        let mut candidates = Vec::new();

        for cx in 0..across_x {
            for cz in 0..across_z {
                let (x, z) = (x0 + cx * CELL_WIDTH, z0 + cz * CELL_WIDTH);
                let climate = self.climate_at(x, z);

                if self.preview && self.style == Style::Vanilla && climate.temperature < -0.15
                    && climate.erosion < -0.15 && climate.weirdness.abs() < 0.85
                    && cx + 1 < across_x && cz + 1 < across_z {
                    candidates.push((x,z,climate));
                }
                reliefs.push(self.relief_at(&climate, x, z));
            }
        }

        let low = reliefs
            .iter()
            .map(|r| r.surface.min(r.cap) - r.wobble - r.rugged)
            .fold(f64::MAX, f64::min);
        let high = reliefs
            .iter()
            .map(|r| (r.surface + r.wobble + r.rugged).min(r.cap))
            .fold(f64::MIN, f64::max);
        let y0 = ((low as i32) - CELL_HEIGHT).div_euclid(CELL_HEIGHT) * CELL_HEIGHT;
        let y_top = ((high as i32) + 2 * CELL_HEIGHT).div_euclid(CELL_HEIGHT) * CELL_HEIGHT;
        let layers = (y_top - y0) / CELL_HEIGHT + 1;

        let mut nodes = Vec::with_capacity((across_x * across_z * layers) as usize);

        for cx in 0..across_x {
            for cz in 0..across_z {
                let relief = reliefs[(cx * across_z + cz) as usize];
                let (x, z) = (x0 + cx * CELL_WIDTH, z0 + cz * CELL_WIDTH);

                for layer in 0..layers {
                    nodes.push(self.density(&relief, x, y0 + layer * CELL_HEIGHT, z));
                }
            }
        }

        let mut grid = ReliefGrid {
            mouths: None,
            x0,
            z0,
            across_z,
            y0,
            layers,
            nodes,
        };
        if y_top >= 86 && !candidates.is_empty() {
            self.open_slope_caves(&mut grid, across_x, &candidates);
            if check_width && grid.mouths.is_some() {
                self.keep_wide_openings(&mut grid, across_x);
            }
        }
        grid
    }

    /// У входа должна быть ещё хотя бы одна открытая клетка с таким же
    /// или близким дном. Смотрим исходные проёмы до фильтрации, чтобы
    /// соседние столбцы подтверждали друг друга независимо от порядка.
    fn keep_wide_openings(&self, grid: &mut ReliefGrid, across_x: i32) {
        let Some(mut mouths) = grid.mouths.take() else { return; };
        let width = (across_x - 1) * CELL_WIDTH;
        let length = (grid.across_z - 1) * CELL_WIDTH;
        let mut halo = None;
        let mut rejected = Vec::new();
        for (i, &(floor, roof)) in mouths.spans.iter().enumerate() {
            if floor > roof { continue; }
            let x = grid.x0 + (i / mouths.stride) as i32;
            let z = grid.z0 + (i % mouths.stride) as i32;
            let top = grid.top(x, z);
            if top > i32::from(roof) { continue; }
            if !grid.solid(x, i32::from(floor)-1, z) { rejected.push(i); continue; }
            let adjacent = [(1,0),(-1,0),(0,1),(0,-1)].iter().any(|&(dx,dz)| {
                let (u,v) = (x+dx,z+dz);
                let (base, spans) = if (0..width).contains(&(u-grid.x0)) && (0..length).contains(&(v-grid.z0)) {
                    (&*grid, &*mouths)
                } else {
                    // Достраиваем недостающую кайму только у входа на шве.
                    let (g, openings) = halo.get_or_insert_with(|| {
                        let mut g = self.relief_grid_inner(grid.x0-1,grid.z0-1,
                            grid.x0+width,grid.z0+length,false);
                        let openings = g.mouths.take();
                        (g,openings)
                    });
                    let Some(s) = openings.as_deref() else { return false; };
                    (&*g, s)
                };
                let j = (u-base.x0) as usize * spans.stride + (v-base.z0) as usize;
                let (lo,hi) = spans.spans[j];
                if lo > hi || (lo-floor).abs() > 3 || hi.min(roof)-lo.max(floor) < 2 { return false; }
                base.top(u,v) == i32::from(hi) && base.solid(u,i32::from(lo)-1,v)
            });
            if !adjacent { rejected.push(i); }
        }
        for i in rejected { mouths.spans[i] = (1,0); }
        grid.mouths = Some(mouths);
    }

    /// https://minecraft.wiki/w/Cave#Noise_caves — «entrances».
    /// Пересечение двух шумов открывает верхний ход со стороны склона.
    /// В глубине порог ниже, поэтому над частью хода остаётся навес.
    /// Форма и частота — оценка по разрезам 26.3 [проверить].
    fn open_slope_caves(&self, grid: &mut ReliefGrid, across_x: i32, cells: &[(i32,i32,Climate)]) {
        let stride = ((grid.across_z - 1) * CELL_WIDTH) as usize;
        let mut spans = Vec::new();
        for &(x,z,c) in cells {
            let penalty = 0.2 * (1.0 - smooth_step((-0.15 - c.erosion) / 0.225))
                + 0.3 * smooth_step((c.temperature + 0.45) / 0.3)
                + 0.25 * smooth_step((c.weirdness.abs() - 0.65) / 0.2);
            if penalty >= 0.3 { continue; }
            let mut tops = [0;16];
            for dx in 0..4 { for dz in 0..4 {
                tops[(dx*4+dz) as usize] = grid.top(x+dx,z+dz);
            }}
            let high = *tops.iter().max().unwrap();
            if high < 86 { continue; }
            let low = (*tops.iter().min().unwrap()-24).max(80);
            let cave = self.cave_grid_from(x,z,x,z,low,high);
            for dx in 0..4 { for dz in 0..4 {
                let top = tops[(dx*4+dz) as usize];
                if top < 86 { continue; }
                let (u,v) = (x+dx,z+dz);
                let [_,across,room] = cave.values(u,top,v);
                if across < 0.35 || room < -0.04 { continue; }
                let limit = 0.5 + penalty + 0.25 * smooth_step((0.08 - room) / 0.12);
                let mut ceiling = None;
                let mut floor = top;
                for depth in 0..24 {
                    let y = top - depth;
                    if y <= 80 { break; }
                    // При углублении порода у края может остаться над входом.
                    // Свойства нижнего слоя проверяем в той же мировой сетке.
                    let lower = cave.values(u,(top-12-depth.min(6)).max(80),v)[2];
                    let threshold = limit + 0.25 * smooth_step((lower + 0.16) / 0.12)
                        - 0.007 * f64::from(depth)
                        + 0.3 * smooth_step(f64::from(96 - y) / 16.0)
                        + 0.85 * smooth_step(f64::from(depth - 16) / 8.0);
                    if cave.values(u,y,v)[1] > threshold {
                        ceiling.get_or_insert(y);
                        floor = y;
                    } else if ceiling.is_some() || depth >= 6 { break; }
                }
                if let Some(roof) = ceiling && roof - floor >= 2 {
                    if spans.is_empty() { spans.resize(((across_x-1)*CELL_WIDTH) as usize * stride,(1,0)); }
                    spans[(u-grid.x0) as usize * stride+(v-grid.z0) as usize] = (floor as i16,roof as i16);
                }
            }}
        }
        if !spans.is_empty() { grid.mouths = Some(Box::new(Mouths { stride, spans })); }
    }

    /// Плотность в узле: больше нуля — камень. Поверхность там, где
    /// `surface`, но объёмный шум сдвигает её на `wobble` блоков вверх или
    /// вниз — по-разному на разной высоте, отсюда скалы, обрывы и нависания.
    /// Выше `cap` камня нет: там русло реки или толща океана.
    fn density(&self, relief: &Relief, x: i32, y: i32, z: i32) -> f64 {
        let (fx, fy, fz) = (x as f64, y as f64, z as f64);
        // У 26.3 растягиваем вертикальную волну: при периоде 24 её
        // производная почти отменяла «-fy», и верх перескакивал на 18 блоков
        // за один столбец (1117,-477 → 1117,-476). Сетка и границы чанков
        // здесь ни при чём. Вики, Noise: «3D noise»; масштаб наш, не оригинала.
        let vertical_scale = if self.preview { 48.0 } else { 24.0 };
        let shake = self.relief.octaves3(fx / 56.0, fy / vertical_scale, fz / 56.0, 3) * 1.7;
        let mut density = relief.surface - fy + relief.wobble * shake;

        if relief.rugged > 0.0 {
            // Смешиваем значения шумов. Смена масштаба самих координат
            // в переходной полосе рвёт склон вдали от начала мира.
            let wave = |scale: f64| self.relief.octaves3(fx / scale + 900.0, fy / scale, fz / scale, 2);
            let mut shift = 0.0;
            if relief.wide < 1.0 { shift = wave(12.0) * (1.0 - relief.wide); }
            if relief.wide > 0.0 { shift += wave(32.0) * relief.wide; }
            density += relief.rugged * shift * 1.5;
        }

        density.min(relief.cap - fy)
    }

    #[cfg(all(test, not(seedmap_core)))]
    pub(super) fn stage_trace_relief(&self, x: i32, z: i32) -> [f64; 4] {
        let relief = self.relief_at(&self.climate_at(x, z), x, z);
        [relief.surface, relief.cap, relief.wobble, relief.rugged]
    }

    /// В срезах океана 26.3 часто видны две отметки дна, около Y 47
    /// и Y 37–39. Привязка высоты к гребням суши растягивала отмели
    /// поперёк моря и оставляла слишком мало склонов между ними.
    /// Масштабы волн подобраны по перепадам через 4 и 16 блоков
    /// в сохранениях, за пределами выборки [проверить].
    fn ocean_relief(&self, x: f64, z: f64, climate: &Climate, mut surface: f64) -> f64 {
        let continent = climate.continent;
        if continent >= -0.1 { return surface; }
        // У грибных островов плавно возвращаем исходный рельеф.
        let mut weight = smooth_step((-0.13 - continent) / 0.09)
            * smooth_step((continent + 1.08) / 0.08)
            * smooth_step((SEA as f64 + 0.5 - surface) / 4.0);
        let wave = || self.detail.octaves(x / 144.0 + 441.61, z / 144.0 + 93.07, 2);
        let mut shoal = None;
        // В срезах 26.3 у берега внешние гребни остаются под водой,
        // а внутренний склон обычно выходит на сушу. Для этих двух
        // переходов нужны разные уклоны. За пределами замеров [проверить].
        if continent > -0.25 {
            let coast = smooth_step((continent + 0.25) / 0.03)
                * smooth_step((-0.1 - continent) / 0.03);
            let submerged = smooth_step((-0.16 - continent) / 0.022);
            weight += (submerged - weight) * coast;

            // Поднимаем низкие участки пляжа, оставляя проход к морю
            // в долинах. На уже высоком берегу сохраняем свой рельеф.
            let low = smooth_step((climate.erosion - 0.05) / 0.35);
            let rim = SEA as f64 + 3.4 - low * 1.6;
            // У пологого выхода долины отмечаем небольшие заливы на
            // продолжении гребней шельфа. Второй раз волны не считаем.
            let flat = smooth_step((climate.erosion - 0.31) / 0.1);
            let marsh = smooth_step((climate.erosion - 0.51) / 0.08);
            let inlet = smooth_step((climate.erosion - 0.33) / 0.06)
                * smooth_step((0.295 - climate.weirdness.abs()) / 0.13)
                * smooth_step((68.0 - surface) / 4.0);
            let cut = if inlet > 0.0 && weight < 1.0 {
                let crest = wave();
                shoal = Some(crest);
                (4.5 - 2.0 * marsh) * inlet * smooth_step((crest - 0.1) / 0.1)
            } else {
                0.0
            };
            let bank = surface + (rim - surface).max(0.0) * 0.8 - cut;

            // На плоском побережье даже в центре русла слой воды тоньше.
            // Сужаем русло к краям и поднимаем дно у болот [проверить].
            let edge = 0.05 * flat;
            let channel = smooth_step((-climate.peaks_valleys() - 0.5 - edge) / (0.48 - edge));
            let depth = 15.0 - 8.0 * flat - 5.0 * marsh;
            let bed = (rim - channel * depth).min(bank);
            let shore = bank + (bed - bank) * smooth_step(channel / 0.5);
            surface += (shore - surface) * coast;
        }
        if weight == 0.0 { return surface; }

        let shelf = smooth_step((continent + 0.50) / 0.07);
        let bank = shoal.unwrap_or_else(wave);
        let slope = self.relief.octaves(x / 22.0 - 51.59, z / 22.0 + 301.47, 2);
        let rise = (bank + slope) * (14.5 + 6.0 * shelf);
        // На шельфе впадины мельче холмов. У верхней границы не
        // обрезаем все холмы на одной высоте, иначе возникают столы.
        let level = 37.5 + 9.5 * shelf;
        let floor = level + rise.max(0.0) + rise.min(0.0) * (0.60 - 0.50 * shelf);
        let extra = (floor - (SEA - 5) as f64).max(0.0);
        let floor = floor - extra + 2.0 * extra / (2.0 + extra);
        surface + weight * (floor - surface)
    }

    /// Опора рельефа «Обычного» мира в столбце: где лежит поверхность,
    /// насколько её раскачивает объёмный шум и выше чего камня быть не может.
    ///
    /// Уровень — от континентальности, размах гор — от эрозии, гребни и
    /// долины — от странности; острые пики — только там, где высокая суша,
    /// низкая эрозия и гребни, как у оригинала. Раскачка сильная в горах и
    /// почти никакая у воды: поэтому скалы в горах, а берега ровные.
    fn relief_at(&self, climate: &Climate, x: i32, z: i32) -> Relief {
        self.relief_for(climate, x, z, self.preview && self.style == Style::Vanilla)
    }

    fn relief_for(&self, climate: &Climate, x: i32, z: i32, shape_ridges: bool) -> Relief {
        let (fx, fz) = (x as f64, z as f64);
        // https://minecraft.wiki/w/World_generation: «Erosion».
        // Масштаб реакции высоты отделён от исходного климата биомов:
        // прежняя поправка сжимала частые холмы и усиливала хвост повторно.
        let shaped = if self.preview {
            Climate { erosion: (climate.erosion * 1.8).clamp(-1.0, 1.0), ..*climate }
        } else { *climate };
        let geometry = &shaped;

        let base = spline(
            &[
                (-1.2, 40.0),
                (-1.05, 38.0),
                (-0.455, 43.0),
                // Дно поднимается к берегу только у самого края: сам океан
                // остаётся глубиной как у оригинала, а пляжи — над водой.
                (-0.25, 49.0),
                (-0.19, 59.0),
                (-0.11, 64.0),
                (0.03, 63.5),
                (0.3, 64.5),
                (1.0, 67.0),
            ],
            climate.continent,
        );

        let spread_points = if self.preview {
            &[(-1.0,84.0),(-0.78,80.0),(-0.375,56.0),(-0.2225,44.0),
                (0.05,30.0),(0.45,10.0),(0.55,4.0),(1.0,2.0)]
        } else {
            &[
                (-1.0, 84.0),
                (-0.78, 80.0),
                (-0.375, 56.0),
                (-0.2225, 32.0),
                (0.05, 14.0),
                (0.45, 7.0),
                (0.55, 4.0),
                (1.0, 2.0),
            ]
        };
        let spread = spline(spread_points, geometry.erosion);

        let ridges = spline(
            &[
                (-1.0, -0.8),
                (-0.4, -0.25),
                (-0.2, -0.05),
                // Пики у оригинала начинаются уже с «высоких» гребней
                // (0.2…0.7): там земля почти так же высока, как на пиках.
                (0.2, 0.5),
                (0.7, 0.9),
                (1.0, 1.0),
            ],
            climate.peaks_valleys(),
        );

        // Суша и море переходят друг в друга плавно: `land` от 0 в море до 1
        // на берегу. Резкая граница давала бы отвесную стенку вдоль всего
        // побережья.
        let land = smooth_step((climate.continent + 0.21) / 0.1);

        // Горный массив поднят целиком: чем ниже эрозия и дальше от моря,
        // тем выше вся земля, а гребни лишь добавляют сверху и долины
        // немного срезают — как у оригинала, где горы стоят хребтами, а не
        // одиночными холмами среди ям.
        let far_inland = smooth_step((climate.continent + 0.19) / 0.25);
        let mut lift = if ridges >= 0.0 { 0.15 + 0.85 * ridges } else { 0.15 + 0.15 * ridges };
        // По разрезам сохранённых гор 26.3 подъём начинается задолго до
        // вершины. Поднимаем плечи хребта, а узкий гребень оставляем наверху.
        // Одной эрозии недостаточно: такой же пояс есть у тёплых плато.
        // В умеренном климате меняем только верхушки высоких гребней.
        let ridge_weight = if shape_ridges { climate.ridge_weight() } else { 0.0 };
        // Меняем сразу обе составляющие высоты в узлах общей сетки,
        // до интерполяции и расчёта пещер. У самого шва прежняя плотность
        // должна совпадать и при генерации соседей в обратном порядке.
        #[cfg(not(seedmap_core))]
        let ridge_weight = if ridge_weight > 0.0
            && (climate.erosion < -0.15 || (climate.erosion - 0.5).abs() < 0.12)
            && let Some(edges) = &self.edges
        {
            ridge_weight * smooth_step(edges.progress(x, z))
        } else { ridge_weight };
        let alpine = if ridge_weight > 0.0 && climate.erosion < -0.15 {
            let cold = smooth_step((-0.15 - climate.temperature) / 0.25);
            let peak = smooth_step((0.2 - climate.temperature) / 0.18)
                * smooth_step((climate.peaks_valleys() - 0.25) / 0.22)
                * smooth_step((-0.32 - climate.erosion) / 0.09)
                * smooth_step((climate.continent + 0.07) / 0.1);
            ridge_weight * cold.max(peak) * smooth_step((-0.15 - climate.erosion) / 0.27)
                * smooth_step((climate.continent + 0.09) / 0.13)
        } else { 0.0 };
        let crest_weight = smooth_step((climate.peaks_valleys() + 0.35) / 1.35).powi(2);
        let shoulder = 0.40 + 0.66 * crest_weight;
        lift += (shoulder - lift) * alpine;
        let inland_peak = 1.0 - 0.55 * alpine * smooth_step((0.31 - climate.continent) / 0.30);
        let sea_floor = base + spread.min(10.0) * ridges;
        let mut ground = base + spread * lift * (0.35 + 0.65 * far_inland) * inland_peak;
        let mountains = smooth_step((spread - 30.0) / 60.0) * far_inland;

        // Острые пики: гребневой шум — единица минус модуль обычного —
        // даёт хребты вместо холмов.
        if ridges > 0.0 {
            // Модуль сглажен у нуля: гребень острый, но без излома — излом
            // давал отвесную стенку вдоль всего хребта.
            let crest = self.detail.octaves(fx / 200.0 + 400.0, fz / 200.0, 2);
            let ridge = 1.0 - (crest * crest + 0.004).sqrt() * 2.2;

            let summit = 1.0 - alpine * (1.0 - 0.75 * crest_weight);
            ground += ridge.max(0.0).powi(2) * 28.0 * smooth_step((spread - 30.0) / 50.0)
                * ridges * summit * inland_peak;
        }

        // Раздробленная земля ветреных холмов: у оригинала при эрозии около
        // 0.5 (уровень 5) рельеф поднят и изломан сильнее соседей — отсюда
        // в поясе высот 70–99 основная доля крутых ступеней (замер: 4–6%
        // пар у ветреных холмов против долей процента у равнин).
        let shattered = (1.0 - ((climate.erosion - 0.5) / 0.12).powi(2)).max(0.0) * far_inland;

        // Уступы расширяются на поднятой стороне ветреных холмов.
        // У болот переход начинается дальше от долины, а высота берега
        // сохраняется. На тёплой суше и у моря остаётся прежняя волна.
        let upper = smooth_step((0.55 - climate.erosion) / 0.025);
        let wide = if ridge_weight > 0.0 && shattered > 0.0 {
            let limit = 0.15 - 0.1 * upper;
            let flank = smooth_step((climate.weirdness - limit) / 0.1);
            let cool = smooth_step((0.3 - climate.temperature) / 0.1);
            let interior = smooth_step((climate.continent + 0.03) / 0.06);
            let slope = smooth_step((0.615 - climate.erosion) / 0.045);
            ridge_weight * interior * flank * cool * slope
        } else { 0.0 };
        let lift = if self.preview && climate.weirdness > 0.0 { 52.0 } else { 16.0 };
        let hill_lift = lift + (32.0 - lift) * wide * upper;
        ground += hill_lift * shattered * (0.4 + 0.6 * ridges.max(0.0));

        // Плато: дальняя от моря суша при невысокой эрозии, не в долине.
        // По таблице биомов здесь луга, вишнёвые рощи, плоскогорья саванны и
        // бесплодных земель — у оригинала они лежат на 110–130, целым
        // поднятым столом, а не холмами (перепись сплошных квадратов мира
        // оригинала, `tools/measure/biome_census.py`).
        let plateau = smooth_step((climate.continent - 0.2) / 0.2)
            * smooth_step((0.1 - climate.erosion) / 0.3)
            * smooth_step((climate.peaks_valleys() + 0.4) / 0.4)
            // На пиках своя высота — плато под них не подкладывается.
            * (1.0 - smooth_step((climate.peaks_valleys() - 0.55) / 0.3));

        // В горах земля и так поднята — там плато почти не добавляется.
        ground += PLATEAU * plateau * (1.0 - 0.7 * mountains);

        if self.preview { ground -= 2.0; }
        let sea_floor = if self.preview { sea_floor - 2.0 } else { sea_floor };
        let mut surface = sea_floor + (ground - sea_floor) * land;
        if self.preview {
            surface = self.ocean_relief(fx, fz, climate, surface);
        }

        // Насколько место далеко от воды: у берега раскачка стихает, иначе
        // из воды торчали бы одинокие блоки.
        let inland = smooth_step((surface - SEA as f64) / 6.0);
        let hills = smooth_step((spread - 8.0) / 20.0) * (1.0 - mountains);
        let hill_wave = if self.preview { 8.0 } else { 14.0 };
        let wobble = 1.5 + (3.5 + hill_wave * hills + 14.0 * mountains + 6.0 * shattered) * inland * land;
        // У подножий гор оригинал обрывист: ниже ~100 в горных местах почти
        // каждый четвёртый столбец — ступенька (замер terrain-measured-2).
        let foot = mountains * (1.0 - smooth_step((surface - 95.0) / 30.0));
        // https://minecraft.wiki/w/World_generation: «shattered».
        // В замерах ветреных холмов 26.3 редкие уступы разделены склонами.
        // Прежний размах до 150 блоков превращал их в частокол скал.
        let broken = if self.preview {
            30.0 + (80.0 + 40.0 * climate.continent.clamp(0.0, 1.0)) * smooth_step(climate.weirdness / 0.1)
                * smooth_step((climate.erosion - 0.43) / 0.02)
                * (1.0 - smooth_step((climate.erosion - 0.55) / 0.02))
        } else { 30.0 };
        let amplitude = 30.0 + 12.0 * upper;
        let broken = broken + (amplitude - broken) * wide;
        // На влажных ветреных холмах мелкая волна давала целые гряды
        // отвесных стен. Часть высоты возвращаем широким плечом гребня:
        // оно не меняет знак по вертикали и не создаёт лишних навесов.
        let softening = if shape_ridges && self.hills != Hills::Legacy && shattered > 0.0 {
            let humid = smooth_step((climate.humidity - 0.09) / 0.05)
                * (1.0 - smooth_step((climate.humidity - 0.24) / 0.06));
            let coastal = 1.0 - smooth_step((climate.continent - 0.25) / 0.16);
            // Глубина пещер считается от верха столбца. Оставляем прежнюю
            // высоту на кромке моря, в том числе над серными пещерами.
            let interior = smooth_step(climate.continent / 0.05);
            let hills = ridge_weight * humid * coastal * interior;
            let flank = smooth_step(climate.weirdness / 0.2);
            if self.hills == Hills::Gentle {
                hills * (0.29 + 0.38 * flank)
            } else {
                let warm = smooth_step((climate.temperature + 0.15) / 0.3);
                let crest = smooth_step((climate.weirdness.abs() - 0.45 + 0.24 * warm) / 0.17);
                let wooded = smooth_step((climate.humidity - 0.13) / 0.06);
                surface += (28.0 + 8.0 * warm) * hills * crest * wooded * shattered;
                hills * (0.39 + 0.39 * flank)
            }
        } else { 0.0 };
        let rugged = (broken * (1.0 - softening) * shattered + (MOUNTAIN_FOOT - 8.0 * alpine) * foot) * inland * land;

        // Болота и мангры: по таблице биомов это самая ровная суша (эрозия
        // выше 0.55) в низинах в тепле. Земля там лежит вровень с водой и
        // местами уходит под неё лужами — у оригинала залита половина болот
        // и треть мангров (перепись сохранённого мира).
        let swampy = smooth_step((climate.erosion - 0.55) / 0.06)
            * smooth_step((0.2 - climate.peaks_valleys()) / 0.15)
            * smooth_step((climate.continent + 0.11) / 0.05)
            * smooth_step((climate.temperature + 0.45) / 0.05);

        if swampy > 0.0 {
            let pools = self.detail.octaves(fx / 24.0 - 310.0, fz / 24.0 + 170.0, 2) * 5.0;
            let mangrove = smooth_step((climate.temperature - 0.2) / 0.1);
            let target = SEA as f64 - 0.4 + 1.3 * mangrove + pools;

            surface += (target - surface) * swampy * land;
        }

        // Океан остаётся океаном: дно не выходит к поверхности. У берега
        // потолок плавно уходит вверх.
        let mut cap = SEA as f64 - 3.0 + 200.0 * land;

        // Русло реки: долина опускается к воде плавно, склонами, а в самом
        // русле потолок не даёт раскачке нависать над водой.
        let valley = smooth_step((-climate.peaks_valleys() - 0.7) / 0.2) * land;

        if valley > 0.0 {
            let pv = -climate.peaks_valleys();
            let depth = ((pv - 0.85) / 0.15).clamp(0.0, 1.0);
            // Дно корытом: у края мелко, глубина набирается к середине.
            // Где по таблице биомов реки нет — в горах вдали от моря (эрозия
            // уровней 0–1, средняя и дальняя суша), — долина сухая: дно чуть
            // выше воды, а не озеро посреди суши.
            let dry = smooth_step((-0.3 - climate.erosion) / 0.15) * smooth_step(climate.continent / 0.06);
            let shoal = if self.preview && self.style == Style::Vanilla && climate.continent < -0.1 {
                let plain = smooth_step((climate.erosion - 0.31) / 0.1);
                let swamp = smooth_step((climate.erosion - 0.51) / 0.08);
                (0.24 * plain + 0.4 * swamp) * smooth_step((-0.1 - climate.continent) / 0.025)
            } else { 0.0 };
            let river = SEA as f64 - 1.0 - depth * depth * RIVER_DEPTH * (1.0 - dry) * (1.0 - shoal) + dry * 6.0;
            // Берег не плоский: от кромки воды суша поднимается склоном.
            let bank = river + (0.9 - pv).max(0.0) * RIVER_BANK;

            surface += (surface.min(bank) - surface) * valley;
            cap = cap.min(river + (1.0 - valley) * 60.0);
        }

        // К морю мелкое русло расширяется у подножия долины. Не опускаем
        // дно глубоких рек и ослабляем поправку у болот и высоких скал.
        if self.preview && (-0.19..0.25).contains(&climate.continent) && climate.peaks_valleys() < -0.65 {
            let outlet = smooth_step((climate.continent + 0.19) / 0.08)
                * smooth_step((0.25 - climate.continent) / 0.16);
            let channel = smooth_step((-climate.peaks_valleys() - 0.65) / 0.29);
            let depth = 6.0 + 3.0 * smooth_step((0.08 - climate.erosion) / 0.36);
            let bed = SEA as f64 + 2.0 - channel * depth;
            let plain = smooth_step((climate.erosion + 0.46) / 0.18)
                * smooth_step((0.55 - climate.erosion) / 0.12)
                * smooth_step((SEA as f64 + 14.0 - surface) / 10.0);
            surface += (bed - surface).min(0.0) * channel * outlet * plain;
        }

        // https://minecraft.wiki/w/Mushroom_Fields: «islands surrounded by deep oceans».
        // Отдельный низкий остров: иначе доступный биом остался бы на дне
        // под водой. Переход непрерывен ещё внутри глубокого моря.
        // Частоту и размеры островов на большой выборке 26.3 [проверить].
        let island = if self.preview { smooth_step((-climate.continent - 1.0) / 0.1) } else { 0.0 };
        if island > 0.0 {
            let island_height = 78.0 + self.detail.octaves(fx/120.0+17.0,fz/120.0-31.0,2)*5.0;
            surface += (island_height-surface)*island;
            cap += (island_height+12.0-cap).max(0.0)*island;
        }
        let mut relief = Relief {
            surface,
            wobble: wobble*(1.0-0.75*island),
            rugged: rugged*(1.0-island),
            wide,
            cap,
        };
        if self.preview && self.style == Style::Vanilla {
            relief.inland_river(climate);
        }
        relief
    }

    /// Мягкий рельеф «Супер плавности»: основной уровень от континентальности,
    /// размах от эрозии, рельеф поверх — от гребней и долин.
    fn smooth_height(&self, climate: &Climate, x: i32, z: i32) -> i32 {
        // Основной уровень: от глубин океана до приподнятой суши.
        let base = spline(
            &[
                (-1.2, 40.0),
                (-1.05, 38.0),
                (-0.455, 44.0),
                (-0.19, 59.0),
                (-0.11, 62.0),
                (0.03, 67.0),
                (0.3, 73.0),
                (1.0, 82.0),
            ],
            climate.continent,
        );

        // Размах рельефа: при низкой эрозии горы, при высокой — равнина.
        let spread = spline(
            &[
                (-1.0, 62.0),
                (-0.78, 48.0),
                (-0.375, 30.0),
                (-0.2225, 22.0),
                (0.05, 13.0),
                (0.45, 7.0),
                (0.55, 4.0),
                (1.0, 2.0),
            ],
            climate.erosion,
        );

        // Гребни и долины: в долине рельеф уходит вниз, на гребне — вверх.
        let ridges = spline(
            &[(-1.0, -0.8), (-0.4, -0.25), (0.0, 0.0), (0.4, 0.45), (1.0, 1.0)],
            climate.peaks_valleys(),
        );

        let detail = self.detail.octaves(x as f64 / 55.0, z as f64 / 55.0, 3) * 2.5;

        // В море рельеф глушится: дно ровнее суши.
        let under_water = climate.continent < -0.19;
        let spread = if under_water { spread.min(8.0) } else { spread };

        let mut height = base + spread * ridges + detail;

        // Русло реки: к долине суша спускается плавным склоном, а не
        // обрывается стенкой на её границе; к середине русло глубже.
        let valley = smooth_step((-climate.peaks_valleys() - 0.7) / 0.2);

        if !under_water && valley > 0.0 {
            let depth = ((-climate.peaks_valleys() - 0.85) / 0.15).clamp(0.0, 1.0);
            let river = SEA as f64 - 2.0 - depth * 5.0;

            height += (height.min(river) - height) * valley;
        }

        height.round() as i32
    }

    /// Что стоит в этом месте столбца — для проверок: сам выясняет, камень
    /// ли тут и как глубоко от поверхности. Чанк знает это и так и зовёт
    /// `block_with`.
    #[cfg(all(test, not(seedmap_core)))]
    pub fn block_at(&self, column: &Column, x: i32, y: i32, z: i32) -> i32 {
        let grid = match self.style {
            Style::Vanilla => Some(self.relief_grid(x, z, x, z)),
            Style::Smooth => None,
        };
        let solid = |y: i32| self.solid_in(grid.as_ref(), column, x, y, z);
        let mut run_top = y;

        while run_top < y + 16 && solid(run_top + 1) {
            run_top += 1;
        }

        let caves = self.cave_grid(x, z, x, z, y);

        self.block_with(column, &caves, grid.as_ref(), (x, y, z), solid(y), run_top)
    }

    /// Что стоит в этом месте столбца. `solid` — камень ли тут по рельефу,
    /// `run_top` — верх сплошной толщи, в которой лежит блок: от него
    /// считается глубина для травы, земли и песка. Так и уступ под
    /// нависанием получает свою траву.
    #[cfg(not(seedmap_core))]
    pub fn block_with(
        &self,
        column: &Column,
        caves: &CaveGrid,
        grid: Option<&ReliefGrid>,
        (x, y, z): (i32, i32, i32),
        solid: bool,
        run_top: i32,
    ) -> i32 {
        if !(BOTTOM..crate::world::MIN_Y + crate::world::WORLD_HEIGHT).contains(&y) {
            return AIR;
        }

        // Дно мира: сплошной слой, а над ним ещё несколько с прорехами —
        // так у оригинала, и так его не пробить.
        if y == BOTTOM {
            return common().bedrock;
        }

        if y <= BOTTOM + 4 && self.bedrock_at(x, y, z) {
            return common().bedrock;
        }

        if !solid {
            // Над землёй: до уровня моря вода, выше — воздух. В холодных
            // местах вода сверху схвачена льдом.
            if y <= SEA && column.height < SEA {
                return if y == SEA && self.weather_biome(column, x, z).is_freezing() {
                    common().ice
                } else {
                    common().water
                };
            }

            // На самой земле растёт трава и лежит снег.
            if y > column.height
                && column.height >= SEA
                && let Some(plant) = self.plant_at(column, x, y, z)
            {
                return named(plant);
            }

            return AIR;
        }

        // Вики, Eroded Badlands: «narrow spires». Добавленный столб состоит
        // из терракоты целиком; пещерный шум не вырезает его середину.
        if column.hoodoo_base.is_some_and(|base| y > base) {
            return named(self.terracotta_band(x, y, z));
        }

        // Прибавка сверху не делает прежнюю поверхность глубиной пещеры:
        // иначе шум мог вырезать опору только что добавленного столба.
        let run_top = column.hoodoo_base.map_or(run_top, |base| run_top.min(base));
        let depth = run_top - y;

        // Пещеры проедают камень, но не подходят к самой поверхности и не
        // трогают дно мира.
        let hollow = || {
            if self.density_router.is_some() {
                caves.hollow_protected(x, y, z, depth,
                    terrain_density::cave_surface_protection(&column.climate, y, depth))
            } else { caves.hollow(x, y, z, depth) }
        };
        if depth > CAVE_ROOF && y > BOTTOM + 5 && hollow() {
            return match self.aquifer_at(x, y, z) {
                Fluid::Air => AIR,
                // Водоносная ячейка может продолжаться ниже навеса, где
                // сам рельеф уже даёт воздух. Сохраняем один блок породы
                // со стороны воды и оставляем проход под ним свободным.
                Fluid::Water if self.preview && column.height >= SEA
                    && !self.solid_in(grid, column, x, y - 1, z) => self.underground_at(column, x, y, z),
                Fluid::Water => common().water,
                Fluid::Lava => common().lava,
                Fluid::Barrier => self.underground_at(column, x, y, z),
            };
        }

        // На мелководье соседние столбцы делят одну границу грунта.
        // В остальных местах сохраняем сдвиг снега и льда. На глубине
        // правила поверхности уже не действуют.
        let surface_column = Column {
            height: run_top,
            biome: if depth <= 12 { self.cover_biome(column, x, z, run_top) } else { column.biome },
            ..*column
        };

        // Уступы под навесами тоже бывают ниже уровня моря. Морские отложения
        // кладём только под настоящей толщей воды, на верхнем уступе столбца.
        let cover = if self.preview && run_top < SEA && run_top == column.height {
            self.seabed(&surface_column, x, z, depth)
        } else {
            self.surface(&surface_column, x, y, z, depth)
        };
        match cover {
            Some(name) if name.contains('[') => crate::blocks::state_from_text(name).unwrap_or_else(|| named("stone")),
            Some(name) => named(name),
            None => self.underground_at(column, x, y, z),
        }
    }

    #[cfg(not(seedmap_core))]
    fn surface_roll(&self, x: i32, z: i32) -> u64 {
        let mixed = (x as i64)
            .wrapping_mul(341_873_128_712)
            .wrapping_add((z as i64).wrapping_mul(132_897_987_541))
            ^ self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D);
        Random::new(mixed).next()
    }

    /// На мелководье 26.3 у границы пляжа в срезах редко встречаются
    /// отдельные столбцы песка посреди земли. Для каждой клетки 4×4
    /// сдвигаем её центр один раз. Соседи делят одну и ту же границу,
    /// даже если их чанки строятся раздельно [проверить].
    #[cfg(not(seedmap_core))]
    fn shelf_cell(&self, x: i32, z: i32) -> (i32, i32) {
        let (left, north) = (x.wrapping_sub(2) & !3, z.wrapping_sub(2) & !3);
        let mut nearest = (left, north);
        let mut best = i32::MAX;
        // Из четырёх соседних центров выбираем ближайший после сдвига.
        // В блоке 1024 доли, от середины первого блока до центра клетки 1,5.
        let jitter = |v: u64| (2 * (v & 255) as i32 - 255) * 8;
        for cz in [north, north.wrapping_add(4)] {
            for cx in [left, left.wrapping_add(4)] {
                let bits = self.surface_roll(cx, cz);
                let dx = x.wrapping_sub(cx) * 1024 - 1536 - jitter(bits >> 16);
                let dz = z.wrapping_sub(cz) * 1024 - 1536 - jitter(bits >> 40);
                let distance = dx * dx + dz * dz;
                if distance < best {
                    best = distance;
                    nearest = (cx, cz);
                }
            }
        }
        nearest
    }

    #[cfg(not(seedmap_core))]
    fn cover_biome(&self, column: &Column, x: i32, z: i32, top: i32) -> Biome {
        if self.preview && self.style == Style::Vanilla
            && column.height == top && super::seabed::shallow(top)
        {
            let (cx, cz) = self.shelf_cell(x, z);
            self.shifted_biome(column, x, z, cx, cz)
        } else {
            self.weather_biome(column, x, z)
        }
    }

    /// Биом, по которому решаются снег и лёд в этом месте: биом клетки 4×4,
    /// куда попадает место, сдвинутое на пару блоков в свою случайную
    /// сторону. Так край снега и льда рваный, как у оригинала, а не ровная
    /// лесенка по клеткам. Цвета у клиента по-прежнему по клеткам — снег
    /// лишь блок поверх земли.
    #[cfg(not(seedmap_core))]
    fn weather_biome(&self, column: &Column, x: i32, z: i32) -> Biome {
        let roll = self.surface_roll(x, z);
        let (to_x, to_z) = (x + (roll % 5) as i32 - 2, z + ((roll >> 8) % 5) as i32 - 2);
        self.shifted_biome(column, x, z, to_x, to_z)
    }

    #[cfg(not(seedmap_core))]
    fn shifted_biome(&self, column: &Column, x: i32, z: i32, to_x: i32, to_z: i32) -> Biome {
        if (to_x & !3, to_z & !3) == (x & !3, z & !3) {
            return column.biome;
        }

        // Соседних клеток у чанка несколько десятков, а столбцов, чей сдвиг
        // в них попадает, — сотни: биом клетки запоминаем, чтобы не считать
        // климат заново. Кэш свой у потока и сбрасывается, когда разрастётся.
        thread_local! {
            static CELLS: std::cell::RefCell<std::collections::HashMap<(i64, u64, i32, i32), Biome>> =
                std::cell::RefCell::new(std::collections::HashMap::new());
        }

        let key = (self.seed, self.generation_profile(), to_x >> 2, to_z >> 2);

        CELLS.with_borrow_mut(|cells| {
            if let Some(biome) = cells.get(&key) {
                return *biome;
            }

            if cells.len() > 8192 {
                cells.clear();
            }

            let (middle_x, middle_z) = ((to_x & !3) + 2, (to_z & !3) + 2);
            let biome = self.cell_biome(&self.climate_at(middle_x, middle_z), middle_x, middle_z);

            cells.insert(key, biome);
            biome
        })
    }

    /// Ляжет ли снег на то, что стоит в этом месте на высоте `y` (крону
    /// дерева): биом со сдвигом, как у снега на земле, холод — по высоте.
    #[cfg(not(seedmap_core))]
    pub fn snow_falls(&self, column: &Column, x: i32, y: i32, z: i32) -> bool {
        self.weather_biome(column, x, z).snows_at(y)
    }

    /// Лежит ли на земле этого столбца снег.
    #[cfg(not(seedmap_core))]
    fn snows_on(&self, column: &Column, x: i32, z: i32) -> bool {
        let biome = self.weather_biome(column, x, z);
        // Ледяные полосы на пиках в сохранениях 26.3 остаются открытыми.
        if self.preview && self.style == Style::Vanilla && biome == Biome::FrozenPeaks {
            return self.frozen_peak_top(column.steep, x, z) == "snow_block";
        }
        biome.snows_at(column.height + 1) && biome != Biome::FrozenRiver
    }

    /// Что лежит на земле в этом месте столбца: слой снега в холодных
    /// местах.
    ///
    /// Сами растения — трава, цветы, кусты, опавшие листья — ставит
    /// растительность (`vegetation`) по готовому чанку: ей видно, на какой
    /// земле место и нет ли над ним кроны. Там же трава вытесняет снег,
    /// как у оригинала в заснеженной тайге и на снежных равнинах.
    #[cfg(not(seedmap_core))]
    fn plant_at(&self, column: &Column, x: i32, y: i32, z: i32) -> Option<&'static str> {
        // В холодных местах на земле лежит снег — тонким слоем, как в игре.
        if y - column.height == 1 && self.snows_on(column, x, z) {
            return Some("snow");
        }

        None
    }

    /// Пусто ли здесь: тут проходит пещера.
    ///
    /// Пустоты двух видов, как их описывает вики: крупные полости — там, где
    /// объёмный шум поднимается выше порога, и узкие ходы — там, где сразу
    /// два шума проходят близко к нулю. Ходы тянутся ниточками, полости
    /// расширяют их в залы.
    ///
    /// Сами шумы, как у оригинала, берутся в узлах сетки 4×8×4 и плавно
    /// тянутся между ними (`CaveGrid`): считать их для каждого блока
    /// в несколько раз дороже, а пещеры от этого не меняются.
    fn cave_noise(&self, x: i32, y: i32, z: i32) -> [f64; 3] {
        let (fx, fy, fz) = (x as f64, y as f64, z as f64);
        // Вики, Cave: «hollowness», «thickness» — независимые параметры.
        // https://minecraft.wiki/w/Cave#Noise_caves
        // Масштаб старой геометрии сливал ходы и залы: p95 объёма чанковой
        // компоненты 3825 против 1755 в переписи 26.3. Калибровка своей
        // формы [проверить]: координаты пещер оригинала не воспроизводятся.
        let (tunnel_xz, tunnel_y, room_xz, room_y) = if self.preview {
            (80.0, 54.0, 38.0, 27.0)
        } else {
            (140.0, 90.0, 70.0, 45.0)
        };

        // У каждого шума свой дробный сдвиг: шум Перлина равен нулю в целых
        // узлах, и без сдвига оба шума ходов обнулялись бы в одних точках —
        // через каждые 140 блоков по решётке шёл бы гарантированный ход.
        [
            self.tunnels.at3(fx / tunnel_xz + 0.371, fy / tunnel_y + 0.613, fz / tunnel_xz + 0.127),
            self.tunnels_across.at3(fx / tunnel_xz + 0.719, fy / tunnel_y + 0.293, fz / tunnel_xz + 0.537),
            self.caves.octaves3(fx / room_xz + 0.211, fy / room_y + 0.457, fz / room_xz + 0.883, 2),
        ]
    }

    /// Сетка шумов пещер над участком — от дна мира до `y_to`.
    pub fn cave_grid(&self, x_from: i32, z_from: i32, x_to: i32, z_to: i32, y_to: i32) -> CaveGrid {
        self.cave_grid_from(x_from,z_from,x_to,z_to,BOTTOM,y_to)
    }

    fn cave_grid_from(&self, x_from: i32, z_from: i32, x_to: i32, z_to: i32, y_from: i32, y_to: i32) -> CaveGrid {
        let x0 = x_from.div_euclid(CELL_WIDTH) * CELL_WIDTH;
        let z0 = z_from.div_euclid(CELL_WIDTH) * CELL_WIDTH;
        let across_x = (x_to.div_euclid(CELL_WIDTH) * CELL_WIDTH - x0) / CELL_WIDTH + 2;
        let across_z = (z_to.div_euclid(CELL_WIDTH) * CELL_WIDTH - z0) / CELL_WIDTH + 2;
        let y0 = y_from.div_euclid(CELL_HEIGHT) * CELL_HEIGHT;
        let layers = (y_to.max(y0).div_euclid(CELL_HEIGHT) * CELL_HEIGHT - y0) / CELL_HEIGHT + 2;
        let mut nodes = Vec::with_capacity((across_x * across_z * layers) as usize);

        for cx in 0..across_x {
            for cz in 0..across_z {
                for layer in 0..layers {
                    nodes.push(self.cave_noise(
                        x0 + cx * CELL_WIDTH,
                        y0 + layer * CELL_HEIGHT,
                        z0 + cz * CELL_WIDTH,
                    ));
                }
            }
        }

        CaveGrid {
            x0,
            z0,
            across_z,
            y0,
            layers,
            nodes,
            preview: self.preview,
        }
    }

    /// Чем заполнена пещера в этом месте: воздухом, водой или лавой.
    ///
    /// Как у оригинала, толща поделена на клетки 16×12×16, у каждой клетки
    /// своя середина (сдвинутая случайно) и свой уровень жидкости — или она
    /// сухая. Место принадлежит ближайшей середине; где две соседние клетки
    /// с разной жидкостью сходятся вплотную, остаётся каменная перемычка,
    /// чтобы вода не висела стеной над воздухом и не встречалась с лавой.
    /// Ниже −55 любая пустота — лава.
    ///
    /// Перемычка по расстоянию до двух середин тонкая и на косых стыках
    /// выходит дырявой: вода одной клетки встаёт вплотную к воздуху
    /// соседней — сбоку или сверху — и после появления чанка течёт в
    /// пещеру. Поэтому жидкость, у которой сбоку или снизу по своим клеткам
    /// оказалось иное (воздух или другая жидкость), тоже становится
    /// перемычкой. Решает каждое место само, по одним координатам, — чанки
    /// по обе стороны границы решают одинаково.
    fn aquifer_at(&self, x: i32, y: i32, z: i32) -> Fluid {
        let (fluid, gap) = self.aquifer_raw(x, y, z);

        if fluid == Fluid::Air || fluid == Fluid::Barrier {
            return fluid;
        }

        // Сдвиг на блок меняет каждое расстояние не больше чем на блок, а
        // разницу — не больше чем на два: при запасе больше двух у всех
        // соседей та же ближайшая клетка, и жидкость у них та же. Кроме
        // места прямо над лавой дна: у неё клеток нет.
        if gap > 2.0 && y - 1 > LAVA_LEVEL {
            return fluid;
        }

        for (dx, dy, dz) in [(0, -1, 0), (-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)] {
            let (beside, _) = self.aquifer_raw(x + dx, y + dy, z + dz);

            if beside != fluid && beside != Fluid::Barrier {
                return Fluid::Barrier;
            }
        }

        fluid
    }

    /// Жидкость места по одной ближайшей клетке (с тонкой перемычкой на
    /// стыке) и запас: насколько вторая середина дальше ближайшей.
    fn aquifer_raw(&self, x: i32, y: i32, z: i32) -> (Fluid, f64) {
        if y <= LAVA_LEVEL {
            return (Fluid::Lava, f64::MAX);
        }

        let (cell_x, cell_y, cell_z) = (x.div_euclid(16), y.div_euclid(12), z.div_euclid(16));
        let mut nearest = (f64::MAX, (0, 0, 0));
        let mut second = (f64::MAX, (0, 0, 0));

        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let cell = (cell_x + dx, cell_y + dy, cell_z + dz);
                    let (mx, my, mz) = aquifer_middle(cell);
                    let distance =
                        (mx - x as f64).powi(2) + (my - y as f64).powi(2) + (mz - z as f64).powi(2);

                    if distance < nearest.0 {
                        second = nearest;
                        nearest = (distance, cell);
                    } else if distance < second.0 {
                        second = (distance, cell);
                    }
                }
            }
        }

        let own = self.aquifer_fill(nearest.1);
        let wet = |fill: Option<(i32, Fluid)>| {
            fill.filter(|(level, _)| y <= *level)
                .map(|(_, fluid)| fluid)
        };
        let gap = second.0.sqrt() - nearest.0.sqrt();

        // Перемычка: на стыке двух клеток, если на этой высоте у них разное
        // — у одной вода, у другой воздух или лава.
        if gap < 1.0 && wet(own) != wet(self.aquifer_fill(second.1)) {
            return (Fluid::Barrier, gap);
        }

        (wet(own).unwrap_or(Fluid::Air), gap)
    }

    /// Уровень и род жидкости клетки водоёмов, `None` — клетка сухая.
    ///
    /// Клетка решается долго (шумы, прикидка поверхности вокруг), а
    /// спрашивают её для каждого места пещеры по нескольку раз — ответ
    /// запоминается. Запоминает каждый поток генерации сам: ответ зависит
    /// только от семени, стиля и клетки, и чанки по обе стороны границы
    /// получают одно и то же.
    fn aquifer_fill(&self, cell: (i32, i32, i32)) -> Option<(i32, Fluid)> {
        thread_local! {
            static FILLS: std::cell::RefCell<FillCache> = std::cell::RefCell::new(FillCache::new());
        }

        let key = (self.seed, self.generation_profile(), cell);

        if let Some(fill) = FILLS.with(|fills| fills.borrow().get(&key).copied()) {
            return fill;
        }

        let fill = self.decide_fill(cell);

        FILLS.with(|fills| {
            let mut fills = fills.borrow_mut();

            // Чтобы память не росла без края: клеток на чанк — сотни.
            if fills.len() > 200_000 {
                fills.clear();
            }

            fills.insert(key, fill);
        });

        fill
    }

    /// Прикидка поверхности у середины чанка — без объёмного шума, как
    /// «предварительная поверхность» оригинала (обычно чуть ниже настоящей).
    /// Тоже запоминается: соседние клетки спрашивают одни и те же чанки.
    fn rough_surface(&self, chunk_x: i32, chunk_z: i32) -> i32 {
        thread_local! {
            static SURFACES: std::cell::RefCell<std::collections::HashMap<(i64, u64, i32, i32), i32>> =
                std::cell::RefCell::new(std::collections::HashMap::new());
        }

        let key = (self.seed, self.generation_profile(), chunk_x, chunk_z);

        if let Some(surface) = SURFACES.with(|surfaces| surfaces.borrow().get(&key).copied()) {
            return surface;
        }

        let (x, z) = (chunk_x * 16 + 8, chunk_z * 16 + 8);
        let climate = self.climate_at(x, z);
        let surface = if let Some(router) = &self.density_router {
            router.chunk_surface_level(&climate, x, z)
        } else { match self.style {
            Style::Vanilla => {
                // Водоносный слой использует опорный уровень до подгонки
                // гребней. Иначе изменение склона осушает соседние пещеры.
                let relief = self.relief_for(&climate, x, z, false);
                relief.surface.min(relief.cap).floor() as i32
            }
            Style::Smooth => self.smooth_height(&climate, x, z),
        } };

        SURFACES.with(|surfaces| {
            let mut surfaces = surfaces.borrow_mut();

            if surfaces.len() > 50_000 {
                surfaces.clear();
            }

            surfaces.insert(key, surface);
        });

        surface
    }

    /// Уровень и род жидкости клетки — без запоминания.
    ///
    /// Клетка у моря или реки — часть моря (вики, «Aquifer»): если верх
    /// клетки (середина + 12) достаёт до прикидки поверхности, что лежит
    /// ниже уровня моря, хоть в одном из чанков вокруг — на три чанка к
    /// западу, на один к востоку, северу и югу, — клетка залита водой до
    /// уровня моря. Поэтому пещеры под дном моря и рек у оригинала полны
    /// воды, а не сухи: по замеру его мира в десяти блоках под дном моря
    /// пустоты почти целиком вода.
    ///
    /// Залитость решает плавный шум: залитые клетки идут соседями, озёрами,
    /// а не вразброс. Чем глубже, тем реже; ниже −10 часть водоёмов —
    /// лавовые. Уровень тоже от плавного шума — у соседних клеток он часто
    /// один, и водоём выходит цельным.
    fn decide_fill(&self, cell: (i32, i32, i32)) -> Option<(i32, Fluid)> {
        let top = aquifer_middle(cell).1 as i32 + 12;

        for dx in -3..=1 {
            for dz in -1..=1 {
                let surface = self.rough_surface(cell.0 + dx, cell.2 + dz);

                if surface < SEA && top >= surface {
                    return Some((SEA, Fluid::Water));
                }
            }
        }

        let (cx, cy, cz) = (cell.0 as f64, cell.1 as f64, cell.2 as f64);
        let middle = cell.1 * 12 + 6;

        // Выше уровня моря водоёмов не бывает: вода там ушла бы наружу.
        if middle > SEA - 4 {
            return None;
        }

        // Пороги подобраны по замерам оригинала: выше −10 залита примерно
        // четверть пещер, глубже — считанные проценты. Четверть — вместе с
        // клетками у моря: порог выше нуля поднят, когда они появились.
        let threshold = if middle >= 0 {
            // В 26.3 залитые полости Y 0…23 иначе оказываются вдвое реже
            // переписи. Верхние водоносные клетки и морская вода не меняются.
            if self.preview && middle < 24 { -0.06 } else { 0.08 }
        } else if middle >= -40 {
            0.33
        } else {
            0.22
        };
        // Сдвиг — чтобы клетки в целых узлах шума не были залиты все подряд.
        let flood = self.flood.at3(cx / 3.0 + 0.413, cy / 2.0 + 0.167, cz / 3.0 + 0.829);

        if flood < threshold {
            return None;
        }

        let level = middle + (self.flood_level.at(cx / 4.0, cz / 4.0) * 10.0).round() as i32;
        let level = level.min(SEA - 2);
        // Доля лавовых — по замерам оригинала: треть на средней глубине,
        // десятая часть у самого низа.
        let lava_part = if middle < -40 {
            1
        } else if middle < 0 {
            4
        } else {
            0
        };
        let lava = Random::new(cell_seed(cell) ^ 0x6C_A1).next() % 10 < lava_part;

        Some((level, if lava { Fluid::Lava } else { Fluid::Water }))
    }

    /// Что лежит под землёй в этом месте: камень, а ниже нуля — глубинный
    /// сланец. Руда и пятна гранита, гравия и прочего кладутся потом,
    /// отдельным проходом по чанку (`ore_blocks_in`): гнёзда пересекают
    /// границы столбцов, и по одному столбцу их не разложить.
    #[cfg(not(seedmap_core))]
    fn underground_at(&self, _column: &Column, _x: i32, y: i32, _z: i32) -> i32 {
        if y < DEEPSLATE_FROM {
            common().deepslate
        } else {
            common().stone
        }
    }

    /// Блоки гнёзд, попавшие в этот чанк: где лежит, чем, и по какому
    /// размещению (оттуда берётся шанс пропуска у воздуха).
    ///
    /// Гнездо может начаться в соседнем чанке и зайти в этот, поэтому
    /// перебираются попытки своего чанка и восьми соседних; из каждого
    /// гнезда берётся только то, что попало внутрь. Соседний чанк посчитает
    /// те же гнёзда тем же образом и заберёт свою часть — договариваться им
    /// не о чем.
    ///
    /// Подходит ли место (камень ли там, нет ли рядом воздуха) — решает мир:
    /// он знает, что уже стоит в чанке.
    ///
    /// `highest` — верх камня в чанке: гнездо, целиком лежащее выше, в чанк
    /// всё равно не ляжет (руда кладётся только в камень), и растить его
    /// незачем. Таких много: железо ставит 90 гнёзд на чанк на высотах
    /// 112–384, изумруд в горах — 100.
    #[cfg(not(seedmap_core))]
    pub fn ore_blocks_in(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        highest: i32,
    ) -> Vec<(i32, i32, i32, &'static OrePlacement)> {
        let mut found = Vec::new();

        let inside = |x: i32, z: i32| x.div_euclid(16) == chunk_x && z.div_euclid(16) == chunk_z;

        for from_x in (chunk_x - 1)..=(chunk_x + 1) {
            for from_z in (chunk_z - 1)..=(chunk_z + 1) {
                // Биом центра ограничивает золото бесплодных земель и изумруд
                // старого профиля. В 26.3 изумруд проверяется в клетке блока.
                let biome = self.column_at(from_x * 16 + 8, from_z * 16 + 8).biome;

                for (index, placement) in ORE_PLACEMENTS.iter().enumerate() {
                    let preview_emerald = self.preview && placement.biomes == OreBiomes::Mountains;
                    let allowed = match placement.biomes {
                        OreBiomes::All => true,
                        OreBiomes::Mountains => preview_emerald || is_mountain(biome),
                        OreBiomes::Badlands => matches!(
                            biome,
                            Biome::Badlands | Biome::ErodedBadlands | Biome::WoodedBadlands
                        ),
                    };

                    if !allowed {
                        continue;
                    }

                    let mut random = Random::new(
                        (from_x as i64)
                            .wrapping_mul(341_873_128_712)
                            .wrapping_add((from_z as i64).wrapping_mul(132_897_987_541))
                            .wrapping_add(index as i64 * 7_919)
                            ^ self.seed,
                    );

                    // Дробные попытки — это шанс: 1/6 значит «в одном чанке
                    // из шести».
                    let whole = placement.tries.floor() as u32;
                    let part = placement.tries - whole as f64;
                    let tries = whole + u32::from(unit(&mut random) < part);

                    let reach = blob_reach(placement.size);

                    for _ in 0..tries {
                        let x = from_x * 16 + (random.next() % 16) as i32;
                        let z = from_z * 16 + (random.next() % 16) as i32;
                        let y = height_in(&mut random, placement);

                        // Гнездо дальше своего охвата от этого чанка сюда не
                        // дотянется — не тратим на него время. Случайные
                        // числа при этом уже вынуты, так что соседям это
                        // ничего не сдвигает.
                        let near_x = x.clamp(chunk_x * 16, chunk_x * 16 + 15);
                        let near_z = z.clamp(chunk_z * 16, chunk_z * 16 + 15);
                        let seed = random.next();

                        if (x - near_x).abs() > reach || (z - near_z).abs() > reach || y - reach > highest {
                            continue;
                        }

                        // Треугольник у глубинных руд уходит под дно мира:
                        // что оказалось ниже дна, просто не ложится.
                        let in_world = |by: i32| (BOTTOM..crate::world::MIN_Y + crate::world::WORLD_HEIGHT).contains(&by);

                        if preview_emerald {
                            let mut shape = Random::new(seed as i64);
                            let count = emerald_count(&mut shape);
                            if count == 1 && inside(x, z) && in_world(y) {
                                found.push((x, y, z, placement));
                            } else if count > 1 {
                                for (bx, by, bz) in grow_blob(&mut shape, (x, y, z), count, reach) {
                                    if inside(bx, bz) && in_world(by) {
                                        found.push((bx, by, bz, placement));
                                    }
                                }
                            }
                            continue;
                        }

                        let partial_ore = self.preview && placement.has_deep;
                        match Lump::new(seed, (x, y, z), placement.size, partial_ore) {
                            // Крупное гнездо проверяется поблочно, и чанк
                            // перебирает только свою часть его объёма.
                            Some(lump) => {
                                let (low, high) = lump.bounds();
                                let (from_x, to_x) = (low.0.max(chunk_x * 16), high.0.min(chunk_x * 16 + 15));
                                let (from_z, to_z) = (low.2.max(chunk_z * 16), high.2.min(chunk_z * 16 + 15));

                                for bx in from_x..=to_x {
                                    for bz in from_z..=to_z {
                                        for by in low.1..=high.1 {
                                            if in_world(by) && lump.has(bx, by, bz) {
                                                found.push((bx, by, bz, placement));
                                            }
                                        }
                                    }
                                }
                            }
                            None => {
                                for (bx, by, bz) in blob(seed, (x, y, z), placement.size, partial_ore) {
                                    if inside(bx, bz) && in_world(by) {
                                        found.push((bx, by, bz, placement));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        found
    }

    /// Есть ли бедрок в этой точке россыпи у дна: чем ближе к дну, тем чаще.
    fn bedrock_at(&self, x: i32, y: i32, z: i32) -> bool {
        let layer = (y - BOTTOM) as u64;
        let mixed = (x as i64)
            .wrapping_mul(341_873_128_712)
            .wrapping_add((z as i64).wrapping_mul(132_897_987_541))
            .wrapping_add((y as i64).wrapping_mul(7_919))
            ^ self.seed;

        Random::new(mixed).next() % 5 >= layer
    }
}

/// Биом поверхности по климату — по таблице размещения биомов верхнего
/// мира на вики («World generation», inland surface biomes): эрозия ×
/// гребни-долины × удалённость от моря дают группу биома, а температура,
/// влажность и знак странности — сам биом группы. Высота места у оригинала
/// биом не решает: русло ниже уровня моря остаётся рекой, а не океаном.
fn biome_of(climate: &Climate) -> Biome {
    let t = climate.temperature_level();
    let h = climate.humidity_level();
    let w = climate.weirdness;
    let land = climate.land_kind();

    // Море и грибные поля — только по континентальности и температуре.
    match land {
        Land::Mushroom => return Biome::MushroomFields,
        Land::DeepOcean => {
            return match t {
                0 => Biome::DeepFrozenOcean,
                1 => Biome::DeepColdOcean,
                2 => Biome::DeepOcean,
                3 => Biome::DeepLukewarmOcean,
                _ => Biome::WarmOcean,
            };
        }
        Land::Ocean => {
            return match t {
                0 => Biome::FrozenOcean,
                1 => Biome::ColdOcean,
                2 => Biome::Ocean,
                3 => Biome::LukewarmOcean,
                _ => Biome::WarmOcean,
            };
        }
        _ => {}
    }

    // Зоны суши: 0 — побережье, 1 — ближняя, 2 — средняя, 3 — дальняя.
    let zone = match land {
        Land::Coast => 0,
        Land::Near => 1,
        Land::Mid => 2,
        _ => 3,
    };

    let river = || if t == 0 { Biome::FrozenRiver } else { Biome::River };
    // Средние биомы, а в жару — бесплодные земли.
    let middle_or_badlands = |w: f64| if t == 4 { badlands(h, w) } else { middle(t, h, w) };
    // Склоны только в морозе, иначе как средние/бесплодные.
    let frozen_slope = || if t == 0 { slope(h) } else { middle_or_badlands(w) };
    // Склоны в холоде (T<3), плоскогорья в тепле.
    let slope_or_plateau = || if t < 3 { slope(h) } else { plateau(t, h, w) };
    let peak = || match t {
        0..=2 if w < 0.0 => Biome::JaggedPeaks,
        0..=2 => Biome::FrozenPeaks,
        3 => Biome::StonyPeaks,
        _ => badlands(h, w),
    };
    // Обдуваемая саванна там, где тепло, сухо и странность положительна.
    let windswept_savanna = w > 0.0 && t >= 2 && h <= 3;
    let middle_or_savanna = || {
        if windswept_savanna { Biome::WindsweptSavanna } else { middle(t, h, w) }
    };
    let beach_or_middle = || if w < 0.0 { beach(t) } else { middle(t, h, w) };

    match (climate.erosion_level(), climate.pv_level()) {
        (0 | 1, PeaksValleys::Valleys) => match zone {
            0 | 1 => river(),
            // У оригинала здесь биом берётся как при положительной странности.
            _ => middle_or_badlands(w.abs()),
        },
        (0 | 1, PeaksValleys::Low) => match zone {
            0 => Biome::StonyShore,
            1 => middle_or_badlands(w),
            _ => frozen_slope(),
        },
        (0, PeaksValleys::Mid) => match zone {
            0 => Biome::StonyShore,
            _ => slope_or_plateau(),
        },
        (0, PeaksValleys::High) => match zone {
            0 => middle(t, h, w),
            1 => slope_or_plateau(),
            _ => peak(),
        },
        (0, PeaksValleys::Peaks) => peak(),
        (1, PeaksValleys::Mid) => match zone {
            0 => Biome::StonyShore,
            1 | 2 => frozen_slope(),
            _ if t == 0 => slope(h),
            _ => plateau(t, h, w),
        },
        (1, PeaksValleys::High) => match zone {
            0 => middle(t, h, w),
            1 => frozen_slope(),
            _ => slope_or_plateau(),
        },
        (1, PeaksValleys::Peaks) => match zone {
            0 | 1 => frozen_slope(),
            _ => peak(),
        },
        (2..=5, PeaksValleys::Valleys) => river(),
        (2, PeaksValleys::Low) => match zone {
            0 => Biome::StonyShore,
            1 => middle(t, h, w),
            _ => middle_or_badlands(w),
        },
        (2, PeaksValleys::Mid) => match zone {
            0 => Biome::StonyShore,
            1 => middle(t, h, w),
            2 => middle_or_badlands(w),
            _ => plateau(t, h, w),
        },
        (2, _) => match zone {
            0 | 1 => middle(t, h, w),
            _ => plateau(t, h, w),
        },
        (3, PeaksValleys::Low) => match zone {
            0 => beach(t),
            1 => middle(t, h, w),
            _ => middle_or_badlands(w),
        },
        (3, PeaksValleys::Mid) => match zone {
            0 | 1 => middle(t, h, w),
            _ => middle_or_badlands(w),
        },
        (3, _) => match zone {
            0 | 1 => middle(t, h, w),
            2 => middle_or_badlands(w),
            _ => plateau(t, h, w),
        },
        (4, PeaksValleys::Low) => match zone {
            0 => beach(t),
            _ => middle(t, h, w),
        },
        (4, PeaksValleys::Mid) => match zone {
            0 => beach_or_middle(),
            _ => middle(t, h, w),
        },
        (4, _) => middle(t, h, w),
        (5, PeaksValleys::Low | PeaksValleys::Mid) => match zone {
            0 if w < 0.0 => beach(t),
            0 | 1 if w > 0.0 && t >= 2 && h <= 3 => Biome::WindsweptSavanna,
            0 | 1 => middle(t, h, w),
            _ if climate.pv_level() == PeaksValleys::Low => middle(t, h, w),
            _ => shattered(t, h, w),
        },
        (5, PeaksValleys::High) => match zone {
            0 | 1 => middle_or_savanna(),
            _ => shattered(t, h, w),
        },
        (5, _) => match zone {
            0 | 1 if windswept_savanna => Biome::WindsweptSavanna,
            _ => shattered(t, h, w),
        },
        (_, PeaksValleys::Valleys) => match (zone, t) {
            (0, _) | (_, 0) => river(),
            (_, 1 | 2) => Biome::Swamp,
            _ => Biome::MangroveSwamp,
        },
        (_, PeaksValleys::Low | PeaksValleys::Mid) => match (zone, t) {
            (0, _) if climate.pv_level() == PeaksValleys::Low => beach(t),
            (0, _) => beach_or_middle(),
            (_, 0) => middle(t, h, w),
            (_, 1 | 2) => Biome::Swamp,
            _ => Biome::MangroveSwamp,
        },
        _ => middle(t, h, w),
    }
}

const DAPPLED_WEIRDNESS: f64 = 0.0;

/// Климат пятнистого леса 26.3 (замер официального мира, tools/measure/census_263.py).
fn dappled_climate(climate: &Climate) -> bool {
    climate.weirdness > DAPPLED_WEIRDNESS && climate.temperature_level() == 1 && climate.humidity_level() == 0
}

/// Склоны: заснеженные при сухости, роща при влаге.
fn slope(humidity: u8) -> Biome {
    if humidity <= 1 { Biome::SnowySlopes } else { Biome::Grove }
}

/// Пляжные биомы — только по температуре.
fn beach(temperature: u8) -> Biome {
    match temperature {
        0 => Biome::SnowyBeach,
        4 => Biome::Desert,
        _ => Biome::Beach,
    }
}

/// Бесплодные земли — по влажности и странности.
fn badlands(humidity: u8, weirdness: f64) -> Biome {
    match humidity {
        0 | 1 if weirdness > 0.0 => Biome::ErodedBadlands,
        0..=2 => Biome::Badlands,
        _ => Biome::WoodedBadlands,
    }
}

/// Доля значений шума пятен ниже этого: шум сгущён к нулю, а доли блоков
/// дна заданы в долях столбцов. Квантили через 5% сняты тестом
/// `patch_quantiles`.
fn patch_share(value: f64) -> f64 {
    const QUANTILES: [f64; 21] = [
        -0.727, -0.328, -0.258, -0.208, -0.168, -0.134, -0.104, -0.074, -0.047, -0.022, 0.0, 0.022, 0.047, 0.074,
        0.104, 0.134, 0.168, 0.208, 0.258, 0.328, 0.757,
    ];

    if value <= QUANTILES[0] {
        return 0.0;
    }

    for step in 1..QUANTILES.len() {
        if value < QUANTILES[step] {
            let inside = (value - QUANTILES[step - 1]) / (QUANTILES[step] - QUANTILES[step - 1]);

            return (step as f64 - 1.0 + inside) / 20.0;
        }
    }

    1.0
}

/// Средние биомы — основная суша, по температуре и влажности.
fn middle(temperature: u8, humidity: u8, weirdness: f64) -> Biome {
    let weird = weirdness > 0.0;

    match (temperature, humidity) {
        (0, 0) if weird => Biome::IceSpikes,
        (0, 0 | 1) => Biome::SnowyPlains,
        (0, 2) if weird => Biome::SnowyTaiga,
        (0, 2) => Biome::SnowyPlains,
        (0, 3) => Biome::SnowyTaiga,
        (0, _) => Biome::Taiga,

        // Здесь при W>0 с 26.3 растёт пятнистый лес; в 26.1.2 его ещё нет.
        (1, 0 | 1) => Biome::Plains,
        (1, 2) => Biome::Forest,
        (1, 3) => Biome::Taiga,
        (1, _) if weird => Biome::OldGrowthPineTaiga,
        (1, _) => Biome::OldGrowthSpruceTaiga,

        (2, 0) if weird => Biome::SunflowerPlains,
        (2, 0) => Biome::FlowerForest,
        (2, 1) => Biome::Plains,
        (2, 2) => Biome::Forest,
        (2, 3) if weird => Biome::OldGrowthBirchForest,
        (2, 3) => Biome::BirchForest,
        (2, _) => Biome::DarkForest,

        (3, 0 | 1) => Biome::Savanna,
        (3, 2) if weird => Biome::Plains,
        (3, 2) => Biome::Forest,
        (3, 3) if weird => Biome::SparseJungle,
        (3, 3) => Biome::Jungle,
        (3, _) if weird => Biome::BambooJungle,
        (3, _) => Biome::Jungle,

        _ => Biome::Desert,
    }
}

/// Плоскогорья: луга, вишнёвые рощи, саванновые плоскогорья.
fn plateau(temperature: u8, humidity: u8, weirdness: f64) -> Biome {
    let weird = weirdness > 0.0;

    match (temperature, humidity) {
        (0, 0) if weird => Biome::IceSpikes,
        (0, 0..=2) => Biome::SnowyPlains,
        (0, _) => Biome::SnowyTaiga,

        (1, 0) if weird => Biome::CherryGrove,
        (1, 0 | 1) => Biome::Meadow,
        (1, 2) if weird => Biome::Meadow,
        (1, 2) => Biome::Forest,
        (1, 3) if weird => Biome::Meadow,
        (1, 3) => Biome::Taiga,
        (1, _) if weird => Biome::OldGrowthPineTaiga,
        (1, _) => Biome::OldGrowthSpruceTaiga,

        (2, 0 | 1) if weird => Biome::CherryGrove,
        (2, 0 | 1) => Biome::Meadow,
        (2, 2) if weird => Biome::Forest,
        (2, 2) => Biome::Meadow,
        (2, 3) if weird => Biome::BirchForest,
        (2, 3) => Biome::Meadow,
        (2, _) => Biome::PaleGarden,

        (3, 0 | 1) => Biome::SavannaPlateau,
        (3, 2 | 3) => Biome::Forest,
        (3, _) => Biome::Jungle,

        (_, 0 | 1) if weird => Biome::ErodedBadlands,
        (_, 0..=2) => Biome::Badlands,
        _ => Biome::WoodedBadlands,
    }
}

/// Расколотые биомы: высокая эрозия, обдуваемые ветром холмы.
fn shattered(temperature: u8, humidity: u8, weirdness: f64) -> Biome {
    let weird = weirdness > 0.0;

    match (temperature, humidity) {
        (4, _) => Biome::Desert,
        (0 | 1, 0 | 1) => Biome::WindsweptGravellyHills,
        (0 | 1, 2) => Biome::WindsweptHills,
        (0 | 1, _) => Biome::WindsweptForest,
        (2, 0..=2) => Biome::WindsweptHills,
        (2, _) => Biome::WindsweptForest,
        (3, 0 | 1) => Biome::Savanna,
        (3, 2) if weird => Biome::Plains,
        (3, 2) => Biome::Forest,
        (3, 3) if weird => Biome::SparseJungle,
        (3, 3) => Biome::Jungle,
        (3, _) if weird => Biome::BambooJungle,
        _ => Biome::Jungle,
    }
}

/// Состояние блока по имени — для тех, кто складывает деревья.
pub fn block_named(name: &str) -> i32 {
    named(name)
}

/// Выпало ли событие с такой вероятностью в этой точке объёма: своё число
/// для каждой точки и мира, одно и то же при каждом обращении.
pub fn chance_at(seed: i64, x: i32, y: i32, z: i32, part: f64) -> bool {
    chance(seed, x, z.wrapping_add(y.wrapping_mul(1_619)), 4_243, part)
}

/// Выпало ли редкое событие в этом месте: своё число для каждой точки,
/// одно и то же при каждом обращении. Семя мира подмешано: иначе трава,
/// цветы и деревья стояли бы на одних и тех же местах в любом мире.
pub(super) fn chance(seed: i64, x: i32, z: i32, salt: i64, part: f64) -> bool {
    if part <= 0.0 {
        return false;
    }

    let mixed = (x as i64)
        .wrapping_mul(341_873_128_712)
        .wrapping_add((z as i64).wrapping_mul(132_897_987_541))
        .wrapping_add(salt.wrapping_mul(7_919))
        ^ seed.wrapping_mul(0x5851_F42D_4C95_7F2D);

    let value = Random::new(mixed).next() % 10_000;

    (value as f64) < part * 10_000.0
}

/// Горный ли это биом: в горах растёт изумруд, и только там.
pub fn is_mountain(biome: Biome) -> bool {
    matches!(
        biome,
        Biome::JaggedPeaks
            | Biome::FrozenPeaks
            | Biome::StonyPeaks
            | Biome::SnowySlopes
            | Biome::Grove
            | Biome::Meadow
            | Biome::WindsweptHills
            | Biome::WindsweptGravellyHills
            | Biome::WindsweptForest
    )
}

/// Случайное число от 0 до 1.
fn unit(random: &mut Random) -> f64 {
    (random.next() % 1_000_000) as f64 / 1_000_000.0
}

/// Высота начала гнезда: ровно по промежутку или треугольником — тогда
/// чаще всего в середине (сумма двух ровных дает треугольник).
fn height_in(random: &mut Random, placement: &OrePlacement) -> i32 {
    let span = (placement.high - placement.low).max(0) as u64;

    if placement.triangle {
        let half = span / 2;
        let first = random.next() % (half + 1);
        let second = random.next() % (span - half + 1);

        placement.low + (first + second) as i32
    } else {
        placement.low + (random.next() % (span + 1)) as i32
    }
}

/// Насколько далеко от своего начала может уйти гнездо такого размера.
fn blob_reach(size: u32) -> i32 {
    (blob_blocks(size) as f64).cbrt().ceil() as i32 + 1
}

/// Крупное гнездо — ком из трёх шаров вдоль короткого отрезка, с неровным
/// краем. Объём — то же число блоков, что набрало бы гнездо, растущее от
/// точки (`blob`), но принадлежность блока кому считается по самому блоку.
/// Поэтому чанк, куда ком заходит краем, перебирает только свою часть, а не
/// выращивает весь ком заново: у гранита, диорита, андезита, туфа, земли
/// и гравия гнёзда до 864 блоков, и соседние чанки иначе пересчитывали бы
/// их по девять раз.
struct Lump {
    /// Середины шаров.
    centers: [(f64, f64, f64); 3],
    radius: f64,
    seed: u64,
    reach: i32,
    start: (i32, i32, i32),
}

impl Lump {
    /// Ком для гнезда этого размера; `None` — гнездо мелкое, ему хватает
    /// обычного роста от точки.
    fn new(seed: u64, start: (i32, i32, i32), size: u32, partial_ore: bool) -> Option<Lump> {
        let most = blob_blocks(size);

        if most < 24 {
            return None;
        }

        // Число блоков — как у `blob`; крупные рудные гнёзда 26.3 могут
        // набирать лишь четверть максимума, каменные пятна сохраняют форму.
        let mut random = Random::new(seed as i64);
        let (from, to) = (most / if partial_ore { 4 } else { 2 }, most);
        let count = (from + (random.next() % (to - from + 1) as u64) as u32) as f64;

        // Отрезок в случайную сторону, длиной около размера кома.
        let length = 0.8 * count.cbrt();
        let mut direction = [0.0; 3];

        for part in direction.iter_mut() {
            *part = (random.next() % 2001) as f64 / 1000.0 - 1.0;
        }

        let norm = direction.iter().map(|part| part * part).sum::<f64>().sqrt().max(1e-6);
        let half = length / 2.0;
        let at = |t: f64| {
            (
                start.0 as f64 + 0.5 + direction[0] / norm * t,
                start.1 as f64 + 0.5 + direction[1] / norm * t,
                start.2 as f64 + 0.5 + direction[2] / norm * t,
            )
        };

        // Радиус — чтобы объём капсулы (шар плюс цилиндр по отрезку) был
        // равен числу блоков: πr²(4r/3 + L) = count, решается подбором.
        let mut radius = count.cbrt() / 2.0;

        for _ in 0..8 {
            let volume = std::f64::consts::PI * radius * radius * (4.0 * radius / 3.0 + length);
            radius *= (count / volume).cbrt();
        }

        Some(Lump {
            centers: [at(-half), at(0.0), at(half)],
            radius,
            seed: random.next(),
            reach: blob_reach(size),
            start,
        })
    }

    /// Какие блоки могут попасть в ком: не дальше охвата гнезда от начала.
    fn bounds(&self) -> ((i32, i32, i32), (i32, i32, i32)) {
        let extent = (self.radius + 0.8 * 0.5 * (self.radius * 3.0)).ceil() as i32;
        let extent = extent.min(self.reach);
        let (x, y, z) = self.start;

        ((x - extent, y - extent, z - extent), (x + extent, y + extent, z + extent))
    }

    /// Лежит ли блок в коме. Край неровный: у самой границы блок берётся
    /// или нет по своему числу — ком выходит бугристым, а не гладким шаром.
    fn has(&self, x: i32, y: i32, z: i32) -> bool {
        let (fx, fy, fz) = (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
        // Сперва квадраты расстояний: корень нужен только у самой границы.
        let squared = self
            .centers
            .iter()
            .map(|&(cx, cy, cz)| (fx - cx).powi(2) + (fy - cy).powi(2) + (fz - cz).powi(2))
            .fold(f64::MAX, f64::min);
        let inner = (self.radius - 0.7).max(0.0);

        if squared < inner * inner && self.radius > 0.7 {
            return true;
        }

        if squared > (self.radius + 0.7).powi(2) {
            return false;
        }

        let edge = squared.sqrt() - self.radius;

        if edge < -0.7 {
            return true;
        }

        if edge > 0.7 {
            return false;
        }

        let mixed = (x as i64)
            .wrapping_mul(341_873_128_712)
            .wrapping_add((y as i64).wrapping_mul(1_640_531_527))
            .wrapping_add((z as i64).wrapping_mul(132_897_987_541))
            ^ self.seed as i64;
        let roll = (Random::new(mixed).next() % 1000) as f64 / 1000.0;

        roll > (edge + 0.7) / 1.4
    }
}

/// Блоки одного гнезда.
///
/// Гнездо растёт от начальной точки: каждый следующий блок прирастает
/// к одному из уже положенных с какой-нибудь стороны. Так получается
/// плотный неровный ком, а не шар и не змейка. Верхний предел — по таблице
/// вики; степень заполнения своей формы калибруется отдельно.
/// От начала гнездо не уходит дальше своего охвата.
fn blob(seed: u64, start: (i32, i32, i32), size: u32, partial_ore: bool) -> Vec<(i32, i32, i32)> {
    let most = blob_blocks(size);

    if most == 0 {
        return Vec::new();
    }

    let mut random = Random::new(seed as i64);

    // Прежняя граница давала скачок среднего объёма с 6 до 12 блоков
    // между размерами 9 и 10. После исправления пустот это завышает медь
    // и уголь: крупные рудные гнёзда тоже должны бывать частичными.
    // Вики: «ellipsoidal cluster of blocks» — https://minecraft.wiki/w/Ore_(feature)
    // Форма своя [проверить на других семенах]; число попыток и максимум
    // из таблицы не меняются. Старый профиль сохраняет прежнюю границу.
    let (from, to) = if size <= 9 {
        // Нижняя граница 30 % округляется вверх: округление вниз давало
        // для размера 4 среднее 2 вместо 2,5 блока, для размера 9 — 6 вместо 6,5.
        (if partial_ore { (most * 3).div_ceil(10) } else { most * 3 / 10 }, most * 7 / 10)
    } else if partial_ore {
        (most / 4, most)
    } else {
        (most / 2, most)
    };
    let count = (from + (random.next() % (to - from + 1) as u64) as u32).max(1);
    grow_blob(&mut random, start, count, blob_reach(size))
}

/// По замерам сохранённых миров 26.3: большинство попыток пустые,
/// большинство найденных гнёзд одиночные. В среднем 0,456 блока на попытку.
#[cfg(not(seedmap_core))]
fn emerald_count(random: &mut Random) -> u32 {
    match random.next() % 1000 {
        0..=584 => 0,
        585..=964 => 1,
        965..=994 => 2,
        995..=998 => 3,
        _ => 4,
    }
}

fn grow_blob(
    random: &mut Random,
    start: (i32, i32, i32),
    count: u32,
    reach: i32,
) -> Vec<(i32, i32, i32)> {
    // Сетка вокруг начала: заняло ли место уже. Своя у потока и общая для
    // всех гнёзд: вместо очистки у каждого гнезда своя метка, и занятым
    // считается место с меткой этого гнезда. Выделять память на каждое из
    // тысяч гнёзд чанка слишком дорого.
    thread_local! {
        static TAKEN: std::cell::RefCell<(Vec<u32>, u32)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
    }

    let side = (reach * 2 + 1) as usize;
    let cell = |x: i32, y: i32, z: i32| -> Option<usize> {
        let (dx, dy, dz) = (
            x - start.0 + reach,
            y - start.1 + reach,
            z - start.2 + reach,
        );

        if dx < 0
            || dy < 0
            || dz < 0
            || dx as usize >= side
            || dy as usize >= side
            || dz as usize >= side
        {
            None
        } else {
            Some((dx as usize * side + dy as usize) * side + dz as usize)
        }
    };

    let mut blocks = Vec::with_capacity(count as usize);
    blocks.push(start);

    TAKEN.with_borrow_mut(|(taken, mark)| {
        if taken.len() < side * side * side {
            taken.resize(side * side * side, 0);
        }

        *mark = mark.wrapping_add(1);

        if *mark == 0 {
            taken.fill(0);
            *mark = 1;
        }

        let mark = *mark;

        if let Some(at) = cell(start.0, start.1, start.2) {
            taken[at] = mark;
        }

        // Попыток больше, чем блоков: часть упрётся в занятое или в край охвата.
        let mut tries = count * 6;

        while (blocks.len() as u32) < count && tries > 0 {
            tries -= 1;

            let (x, y, z) = blocks[(random.next() % blocks.len() as u64) as usize];
            let (dx, dy, dz) = match random.next() % 6 {
                0 => (1, 0, 0),
                1 => (-1, 0, 0),
                2 => (0, 1, 0),
                3 => (0, -1, 0),
                4 => (0, 0, 1),
                _ => (0, 0, -1),
            };
            let next = (x + dx, y + dy, z + dz);

            if let Some(at) = cell(next.0, next.1, next.2)
                && taken[at] != mark
            {
                taken[at] = mark;
                blocks.push(next);
            }
        }
    });

    blocks
}

/// Где разрешено класть гнездо.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OreBiomes {
    All,
    /// Только горы — так растёт изумруд.
    Mountains,
    /// Только бесплодные земли — там лишнее золото.
    Badlands,
}

/// Одно размещение гнёзд со страницы «Ore (feature)» на вики. У иной руды
/// их несколько: у железа, например, три — с разными высотами и числом
/// попыток.
#[derive(Clone, Copy, Debug)]
pub struct OrePlacement {
    /// Что кладётся. Для руды — обычный вид; ниже нуля, в глубинном сланце,
    /// берётся разновидность `deepslate_…`.
    pub block: &'static str,
    /// Есть ли у блока глубинная разновидность.
    pub has_deep: bool,
    /// «Spawn size» с вики.
    pub size: u32,
    /// Попыток на чанк. Дробное — это шанс одной попытки (1/6 и т.п.).
    pub tries: f64,
    pub low: i32,
    pub high: i32,
    /// Треугольное распределение: чаще всего в середине промежутка.
    /// Иначе — ровное.
    pub triangle: bool,
    /// Доля блоков, пропускаемых, если рядом воздух («Skipped when air
    /// exposed»): решается для каждого блока отдельно.
    pub air_skip: f64,
    pub biomes: OreBiomes,
}

/// Размещения верхнего мира — таблица со страницы «Ore (feature)» на вики,
/// строка в строку. Пропущены только те, что привязаны к биомам, которых у
/// нас ещё нет: глина и крупная медь пещер с капельниками, лишний уголь
/// предгорий, заражённый камень.
pub const ORE_PLACEMENTS: [OrePlacement; 27] = {
    use OreBiomes::*;

    #[allow(clippy::too_many_arguments)]
    const fn ore(
        block: &'static str,
        size: u32,
        tries: f64,
        low: i32,
        high: i32,
        triangle: bool,
        air_skip: f64,
        biomes: OreBiomes,
    ) -> OrePlacement {
        OrePlacement {
            block,
            has_deep: true,
            size,
            tries,
            low,
            high,
            triangle,
            air_skip,
            biomes,
        }
    }

    const fn rock(block: &'static str, size: u32, tries: f64, low: i32, high: i32) -> OrePlacement {
        OrePlacement {
            block,
            has_deep: false,
            size,
            tries,
            low,
            high,
            triangle: false,
            air_skip: 0.0,
            biomes: All,
        }
    }

    [
        rock("dirt", 33, 7.0, 0, 160),
        rock("gravel", 33, 14.0, -64, 320),
        rock("granite", 64, 2.0, 0, 60),
        rock("granite", 64, 1.0 / 6.0, 64, 128),
        rock("diorite", 64, 2.0, 0, 60),
        rock("diorite", 64, 1.0 / 6.0, 64, 128),
        rock("andesite", 64, 2.0, 0, 60),
        rock("andesite", 64, 1.0 / 6.0, 64, 128),
        rock("tuff", 64, 2.0, -64, 0),
        ore("coal_ore", 17, 20.0, 0, 192, true, 0.5, All),
        ore("coal_ore", 17, 30.0, 136, 320, false, 0.0, All),
        ore("iron_ore", 4, 10.0, -64, 72, false, 0.0, All),
        ore("iron_ore", 9, 10.0, -24, 56, true, 0.0, All),
        ore("iron_ore", 9, 90.0, 80, 384, true, 0.0, All),
        ore("copper_ore", 10, 16.0, -16, 112, true, 0.0, All),
        ore("redstone_ore", 8, 4.0, -64, 15, false, 0.0, All),
        // Треугольник уходит ниже дна мира: на вики высоты в таблице обрезаны
        // по дну, но по данным настоящей генерации («Ore», строка «Most found
        // in layers») больше всего редстоуна и алмаза на слое −59, у самого
        // дна. Значит, пик треугольника — на −64, и половина попыток падает
        // за мир.
        ore("redstone_ore", 8, 8.0, -96, -32, true, 0.0, All),
        ore("lapis_ore", 7, 2.0, -32, 32, true, 0.0, All),
        ore("lapis_ore", 7, 4.0, -64, 64, false, 1.0, All),
        ore("gold_ore", 9, 4.0, -64, 32, true, 0.5, All),
        ore("gold_ore", 9, 0.5, -64, -48, false, 0.5, All),
        ore("gold_ore", 9, 50.0, 32, 256, false, 0.0, Badlands),
        ore("diamond_ore", 4, 7.0, -144, 16, true, 0.5, All),
        ore("diamond_ore", 8, 4.0, -144, 16, true, 1.0, All),
        ore("diamond_ore", 12, 1.0 / 9.0, -144, 16, true, 0.7, All),
        ore("diamond_ore", 8, 2.0, -64, -4, false, 0.5, All),
        ore("emerald_ore", 3, 100.0, -16, 480, true, 0.0, Mountains),
    ]
};

/// Сколько блоков самое большее в гнезде такого размера — таблица со
/// страницы «Ore (feature)» на вики (Java Edition).
pub fn blob_blocks(size: u32) -> u32 {
    const MOST: [u32; 65] = [
        0, 0, 0, 4, 5, 8, 9, 10, 10, 13, 16, 17, 23, 24, 24, 29, 32, 37, 46, 52, 52, 60, 68, 68,
        74, 82, 94, 104, 106, 120, 128, 135, 149, 160, 180, 190, 204, 212, 228, 246, 262, 276, 292,
        308, 324, 344, 360, 381, 403, 429, 452, 480, 500, 530, 558, 584, 616, 634, 664, 694, 730,
        760, 790, 826, 864,
    ];

    MOST[(size as usize).min(64)]
}

impl Terrain {
    /// Годится ли место под ствол: деревья у оригинала растут только на
    /// земле — траве, земле, подзоле, мху, иле, мицелии, а в заснеженных рощах
    /// и на снежном блоке, — но не на камне, песке, гравии. Поверхность считается так же, как её красит чанк,
    /// с крутизной по соседним столбцам: решение одно для всех чанков, куда
    /// попадают части дерева.
    #[cfg(not(seedmap_core))]
    pub fn tree_ground(&self, column: &Column, x: i32, z: i32) -> bool {
        self.tree_ground_by(column, x, z, |x, z| self.column_at(x, z).height)
    }

    /// То же, что `tree_ground`, но высоты соседей берутся у `height`: у
    /// чанка они уже посчитаны, и заново считать шумы незачем.
    #[cfg(not(seedmap_core))]
    pub fn tree_ground_by(&self, column: &Column, x: i32, z: i32, height: impl Fn(i32, i32) -> i32) -> bool {
        let steep = height(x, z + 1) - height(x, z - 1) >= 4 || height(x - 1, z) - height(x + 1, z) >= 4;
        // Биом — со сдвигом, как его берёт чанк, когда красит поверхность
        // (`block_with`): иначе у края пустыни, пляжа или каменистого берега
        // проверка видела бы траву там, где в мире песок или камень.
        let column = Column { steep, biome: self.weather_biome(column, x, z), ..*column };

        let Some(top) = self.surface(&column, x, column.height, z, 0) else {
            return false;
        };
        let name = top.split('[').next().unwrap_or(top);

        matches!(
            name,
            "grass_block" | "dirt" | "coarse_dirt" | "podzol" | "rooted_dirt" | "moss_block" | "mud" | "mycelium" | "pale_moss_block" | "snow_block"
        )
    }

    /// Общая толщина грунта по обе стороны берега.
    #[cfg(not(seedmap_core))]
    fn soil_quantile(&self, x: i32, z: i32) -> f64 {
        patch_share(self.detail.octaves(x as f64 / 16.0 + 731.0, z as f64 / 16.0 - 419.0, 2))
    }

    #[cfg(not(seedmap_core))]
    fn surface_patch(&self, x: i32, z: i32) -> f64 {
        self.detail.octaves(x as f64 / 9.0 + 131.0, z as f64 / 9.0 - 77.0, 2)
    }

    /// На пологих участках снег и плотный лёд почти поровну, на крутых
    /// склонах около 5/6 поверхности занимает плотный лёд (замеры 26.3).
    #[cfg(not(seedmap_core))]
    fn frozen_peak_top(&self, steep: bool, x: i32, z: i32) -> &'static str {
        let patch = patch_share(self.surface_patch(x, z));
        let snow_share = if steep { 0.16 } else { 0.52 };
        if patch < snow_share {
            "snow_block"
        } else if !steep && patch > 0.98 {
            "ice"
        } else {
            "packed_ice"
        }
    }

    /// Покров гор по разрезам сохранений 26.3. Материал выбирается для
    /// целого пятна, толщина меняется независимо от него [проверить].
    #[cfg(not(seedmap_core))]
    fn mountain_surface(&self, column: &Column, x: i32, z: i32, depth: i32) -> Option<&'static str> {
        if depth > 5 { return None; }
        let patch = || patch_share(self.surface_patch(x, z));
        let soil = || self.soil_quantile(x, z);
        let steep = column.steep;
        match column.biome {
            // На крутых склонах рощи камень выходит наружу лишь примерно
            // в одном столбце из десяти. Под снегом остаётся земля.
            Biome::Grove => {
                let q = patch();
                if steep && q < 0.09 { return None; }
                if depth == 0 {
                    return Some(if q > 0.94 { "powder_snow" } else { "snow_block" });
                }
                (depth <= (1.7 + 2.8 * soil()) as i32).then_some("dirt")
            }
            Biome::FrozenPeaks if depth == 0 => Some(self.frozen_peak_top(steep, x, z)),
            Biome::FrozenPeaks => (depth <= (1.5 + 2.8 * soil()) as i32).then_some("packed_ice"),
            Biome::JaggedPeaks => (depth == 0 && !steep).then_some("snow_block"),
            Biome::SnowySlopes if !steep => {
                if depth == 0 && patch() > 0.92 { return Some("powder_snow"); }
                (depth <= (2.7 + 1.4 * soil()) as i32).then_some("snow_block")
            }
            Biome::WindsweptForest | Biome::WindsweptHills | Biome::WindsweptGravellyHills => {
                if column.biome == Biome::WindsweptGravellyHills {
                    let q = patch();
                    if q < 0.21 { return None; }
                    if q < 0.69 { return (depth <= (2.0 + 3.5 * soil()) as i32).then_some("gravel"); }
                } else if column.biome == Biome::WindsweptHills {
                    let bare = if steep { 0.4 } else { 0.27 };
                    if patch() < bare { return None; }
                }
                if depth == 0 {
                    return Some(if self.snows_on(column, x, z) { "grass_block[snowy=true]" } else { "grass_block" });
                }
                (depth <= (1.7 + 2.8 * soil()) as i32).then_some("dirt")
            }
            _ => None,
        }
    }

    /// Разрезы сохранённых миров 26.3: на мелководье 2–5 слоёв грунта,
    /// на глубине обычно один слой прямо на камне. На переходе в 8–10
    /// блоков воды толстый грунт тянется дальше тонкого [проверить].
    #[cfg(not(seedmap_core))]
    pub(super) fn seabed(&self, column: &Column, x: i32, z: i32, depth: i32) -> Option<&'static str> {
        let water = SEA - column.height;
        if depth >= 8 || (water > 10 && depth > 0) {
            return None;
        }
        let q = self.soil_quantile(x, z);
        let soil = beach_sand_depth(q);
        if water > 5 + soil {
            // На крутых склонах и в тонких местах грунт не закрывает породу.
            let bare = if water >= 16 { 0.045 } else { 0.04 };
            if depth != 0 || column.steep || q < bare {
                return None;
            }
            // Список имён биомов читает и анализатор сохранений 26.3.
            // Названия блоков не должны попадать в таблицу Biome::name.
            let sandy = matches!(column.biome,
                Biome::WarmOcean | Biome::LukewarmOcean | Biome::DeepLukewarmOcean);
            return Some(if sandy { "sand" } else { "gravel" });
        }

        match column.biome {
            Biome::Beach | Biome::SnowyBeach | Biome::Desert | Biome::WarmOcean => {
                if depth < soil { Some("sand") }
                else { (depth < beach_base_depth(q)).then_some("sandstone") }
            }
            Biome::StonyShore => (depth == 0 && q > 0.9).then_some("gravel"),
            Biome::MangroveSwamp if q > 0.22 => (depth < soil).then_some("mud"),
            // Песок, гравий и глина заменяют землю отдельными пятнами
            // после заполнения столбцов, когда видна форма дна вокруг.
            _ => (depth < soil).then_some("dirt"),
        }
    }

    /// Чем укрыт биом сверху: запись блока на такой глубине от поверхности.
    /// `None` — значит, дальше идёт камень. Пятна (подзол, лёд, кальцит,
    /// дно рек) решает мелкий шум по месту, полосы терракоты — высота.
    #[cfg(not(seedmap_core))]
    pub(super) fn surface(&self, column: &Column, x: i32, y: i32, z: i32, depth: i32) -> Option<&'static str> {
        let biome = column.biome;
        let height = column.height;
        let under_water = height < SEA;
        let patch = || self.surface_patch(x, z);
        // Материал и толщина покрова — разные поля: отбор песчаных пятен
        // не должен одновременно отбирать только толстые слои песка.
        let beach_depth = || self.soil_quantile(x, z);

        // Старые профили и внутренние уступы. Доли и толщина слоёв — по переписи
        // мира оригинала (`tools/measure/seabed_census.py`): у моря гравий
        // в один слой прямо на камне, у тёплых морей песок, у рек гравий,
        // песок и земля вперемешку, у болот земля, в озёрцах суши — земля
        // с пятнами песка и гравия. Какое пятно где, решает один и тот же
        // шум у всех биомов, поэтому на стыке реки с морем пятна не
        // обрываются, а меняется лишь их доля.
        if under_water {
            // У обычного дна глубже четырёх блоков уже камень. У пляжа
            // песчаник продолжается ниже: ранний выход не должен его стирать.
            if depth > 3 && !(self.preview && matches!(biome, Biome::Beach | Biome::SnowyBeach) && depth <= 8) {
                return None;
            }

            let (bare, gravel, clay, sand, sand_depth) = match biome {
                Biome::StonyShore => (0.44, 0.56, 0.0, 0.0, 0),
                Biome::MangroveSwamp => {
                    // Ил на два-четыре блока, местами земля.
                    let spot = patch_share(patch());

                    return match depth {
                        _ if spot < 0.06 => (depth == 0).then_some("gravel"),
                        _ if spot < 0.26 => (depth <= 1).then_some("dirt"),
                        _ => (depth <= 1 + (spot * 3.0) as i32).then_some("mud"),
                    };
                }
                Biome::DeepOcean | Biome::DeepColdOcean | Biome::DeepFrozenOcean => (0.03, 0.94, 0.01, 0.01, 1),
                Biome::Ocean | Biome::ColdOcean | Biome::FrozenOcean => (0.03, 0.76, 0.01, 0.10, 2),
                Biome::LukewarmOcean | Biome::DeepLukewarmOcean | Biome::WarmOcean => (0.02, 0.02, 0.01, 0.90, 1),
                Biome::River | Biome::FrozenRiver => (0.02, 0.39, 0.02, 0.26, 2),
                Biome::Swamp => (0.04, 0.13, 0.05, 0.01, 2),
                Biome::Beach | Biome::SnowyBeach if self.preview => (0.03, 0.20, 0.0, 0.77, 4),
                Biome::Beach | Biome::SnowyBeach | Biome::Desert => (0.03, 0.28, 0.0, 0.69, 4),
                _ => (0.10, 0.18, 0.02, 0.28, 2),
            };

            let spot = patch_share(patch());
            let sand_here = spot >= bare + gravel + clay && spot < bare + gravel + clay + sand;

            return match () {
                _ if spot < bare => None,
                // Гравий — один слой прямо на камне.
                _ if spot < bare + gravel => (depth == 0).then_some("gravel"),
                _ if spot < bare + gravel + clay => Some(if depth == 0 { "clay" } else { "dirt" }),
                // Песок в пару слоёв (у пляжей — толще, на песчанике), под
                // ним земля; у моря под песком сразу камень.
                _ if sand_here => {
                    // В трети пятен песок на слой толще; у морей он всюду
                    // в один слой.
                    let thicker = sand_depth > 1 && (spot - bare - gravel - clay) / sand < 0.33;
                    // https://minecraft.wiki/w/Beach: «sandstone».
                    // Песок не обязан занимать пять слоёв: подводная часть
                    // того же пляжа также переходит в песчаник, не в камень.
                    let (thick, bottom) = if self.preview && matches!(biome, Biome::Beach | Biome::SnowyBeach) {
                        let quantile = beach_depth();
                        (beach_sand_depth(quantile), beach_base_depth(quantile))
                    } else { (sand_depth + thicker as i32, i32::MAX) };
                    if depth >= bottom {
                        return None;
                    }

                    match depth {
                        _ if depth < thick => Some("sand"),
                        _ if sand_depth >= 4 => Some("sandstone"),
                        _ if sand_depth == 1 => None,
                        _ => Some("dirt"),
                    }
                }
                _ => (depth <= 3).then_some("dirt"),
            };
        }

        if self.preview && self.style == Style::Vanilla && matches!(biome,
            Biome::Grove | Biome::FrozenPeaks | Biome::JaggedPeaks | Biome::SnowySlopes
            | Biome::WindsweptForest | Biome::WindsweptHills | Biome::WindsweptGravellyHills)
        {
            return self.mountain_surface(column, x, z, depth);
        }

        // Оголённые крутые склоны старого профиля и каменистого берега.
        if column.steep && biome.bares_steep_slopes()
            && !(self.preview && matches!(biome, Biome::Meadow | Biome::CherryGrove)) {
            return None;
        }

        // Трава под слоем снега у оригинала «заснеженная» — с белыми боками.
        // Снег нужен только верхнему блоку и высоким кряжам — считаем лениво.
        let snowy = || self.snows_on(column, x, z);
        let grass = if depth == 0 && snowy() { "grass_block[snowy=true]" } else { "grass_block" };

        match biome {
            // https://minecraft.wiki/w/Meadow: «elevated grassy biome».
            // Высота сама по себе не снимает дёрн. Толщина почвы меняется
            // плавно: постоянные три слоя давали 96% земли на глубине −3.
            // Масштаб своего шума, точную форму пятен [проверить].
            Biome::Meadow | Biome::CherryGrove if self.preview => {
                let (mean, amplitude, scale, deepest) = if biome == Biome::Meadow {
                    (2.9, 4.5, 16.0, 3.0)
                } else { (2.75, 2.5, 16.0, 4.0) };
                let soil = (mean + self.detail.octaves(
                    x as f64 / scale + 731.0, z as f64 / scale - 419.0, 2) * amplitude)
                    .floor().clamp(1.0, deepest) as i32;
                match depth {
                    0 => Some(grass),
                    _ if depth <= soil => Some("dirt"),
                    _ => None,
                }
            }
            Biome::Beach | Biome::SnowyBeach if self.preview => {
                let quantile = beach_depth();
                let sand = beach_sand_depth(quantile);
                match depth {
                    _ if depth < sand => Some("sand"),
                    _ if depth < beach_base_depth(quantile) => Some("sandstone"),
                    _ => None,
                }
            }
            Biome::Desert | Biome::Beach => match depth {
                0..=4 => Some("sand"),
                5..=8 => Some("sandstone"),
                _ => None,
            },
            Biome::SnowyBeach => match depth {
                0..=4 => Some("sand"),
                5..=6 => Some("sandstone"),
                _ => None,
            },
            // Бесплодные земли: на низинах красный песок, выше — полосы
            // цветной терракоты; у лесистых наверху земля с травой.
            Biome::Badlands | Biome::ErodedBadlands | Biome::WoodedBadlands => {
                if biome == Biome::WoodedBadlands && height > 96 && depth <= 1 {
                    return Some(if depth == 0 && patch() > -0.1 { grass } else { "coarse_dirt" });
                }

                if depth == 0 && height < 74 {
                    return Some("red_sand");
                }

                // У сохранённого 26.3 толщина меняется между столбцами,
                // а прежний срез везде обрывал полосы ровно через 13 блоков.
                // Своя плавная модель покрытия; не параметры оригинала.
                let clay_depth = if self.preview {
                    15 + (self.detail.octaves(x as f64 / 48.0 + 21.37,
                        z as f64 / 48.0 - 43.71, 2) * 14.0).round() as i32
                } else { 12 };
                if depth <= clay_depth {
                    // Вики, Badlands: «orange terracotta under it extending to Y=63».
                    if self.preview && height < 74 && y > SEA {
                        return Some("orange_terracotta");
                    }
                    return Some(self.terracotta_band(x, y, z));
                }

                None
            }
            Biome::StonyShore => match depth {
                0..=1 if patch() > 0.35 => Some("gravel"),
                _ => None,
            },
            // Каменные пики: камень с прожилками кальцита.
            Biome::StonyPeaks => match patch() {
                n if n.abs() < 0.04 => Some("calcite"),
                _ => None,
            },
            // Морозные и зубчатые пики: снег, у морозных — пятна плотного
            // льда и льда.
            Biome::FrozenPeaks => match depth {
                0..=1 => Some(match patch() {
                    n if n > 0.3 => "packed_ice",
                    n if n < -0.4 => "ice",
                    _ => "snow_block",
                }),
                _ => None,
            },
            Biome::JaggedPeaks => match depth {
                0 => Some("snow_block"),
                _ => None,
            },
            // Заснеженные склоны: снег, местами порошковый.
            Biome::SnowySlopes => match depth {
                0 if patch() > 0.45 => Some("powder_snow"),
                0..=1 => Some("snow_block"),
                _ => None,
            },
            Biome::WindsweptGravellyHills => match depth {
                0..=1 => Some("gravel"),
                _ => None,
            },
            Biome::IceSpikes | Biome::Grove => match depth {
                0 => Some("snow_block"),
                1..=3 => Some("dirt"),
                _ => None,
            },
            Biome::MushroomFields => match depth {
                0 => Some("mycelium"),
                1..=3 => Some("dirt"),
                _ => None,
            },
            // Старые тайги: подзол с пятнами грубой земли.
            Biome::OldGrowthPineTaiga | Biome::OldGrowthSpruceTaiga => match depth {
                0 => Some(if patch() > 0.25 { "coarse_dirt" } else { "podzol" }),
                1..=3 => Some("dirt"),
                _ => None,
            },
            // Пятнистый лес 26.3: на траве пятна грубой земли (замер: 2,7 % столбцов
            // против 24,5 % травы, около десятой части земли).
            Biome::DappledForest => match depth {
                0 => Some(if patch_share(patch()) > 0.9 && !snowy() { "coarse_dirt" } else { grass }),
                1..=3 => Some("dirt"),
                _ => None,
            },
            Biome::MangroveSwamp => match depth {
                0..=3 => Some("mud"),
                _ => None,
            },
            // Глубже земли — камень; снег незачем проверять для каждого блока.
            _ if depth > 3 => None,
            // Вики, World generation: «first few layers are dirt». В разрезах
            // 26.3 лес у каменных пиков сохраняет почву и выше Y=113. Скалы
            // определяет биом выше; старый срез оставляем другим профилям.
            _ if self.density_router.is_none() && height > SEA + 50
                && !(self.preview && self.style == Style::Vanilla && matches!(biome,
                    Biome::Forest | Biome::FlowerForest | Biome::BirchForest | Biome::OldGrowthBirchForest
                    | Biome::DarkForest | Biome::Taiga | Biome::Jungle | Biome::SparseJungle
                    | Biome::BambooJungle | Biome::Plains | Biome::SunflowerPlains))
                && !(self.preview && self.style == Style::Vanilla && !column.steep
                    && matches!(biome, Biome::Savanna | Biome::SavannaPlateau | Biome::PaleGarden))
                && !snowy() => None,
            _ => match depth {
                0 => Some(grass),
                1..=3 => Some("dirt"),
                _ => None,
            },
        }
    }
}

// Глубина песчаного покрова: квантиль пятна общий для всего столбца.
// Частоты — измерение сохранённых пляжей 26.3, не параметры оригинала.
fn beach_sand_depth(quantile: f64) -> i32 {
    if quantile < 0.1 { 2 } else if quantile < 0.5 { 3 } else if quantile < 0.9 { 4 } else { 5 }
}

// Тонкая часть покрова заканчивается раньше: постоянные четыре слоя
// песчаника под песком завышали его долю на глубине −5.
fn beach_base_depth(quantile: f64) -> i32 {
    if quantile < 0.08 { 4 } else if quantile < 0.25 { 5 } else { beach_sand_depth(quantile) + 3 }
}

/// Раскладка полос терракоты для мира: 192 слоя обычной терракоты, по
/// которым разбросаны полосы оранжевой (чаще всего), жёлтой, коричневой,
/// красной, белой и светло-серой — как описывает вики для бесплодных земель.
fn terracotta_bands(seed: i64) -> [&'static str; 192] {
    let mut bands = ["terracotta"; 192];
    let mut random = Random::new(seed ^ 0x7E44_AC07_7A00);

    for (color, stripes, widest) in [
        ("orange_terracotta", 36, 1),
        ("yellow_terracotta", 8, 3),
        ("brown_terracotta", 8, 3),
        ("red_terracotta", 8, 3),
        ("white_terracotta", 5, 2),
        ("light_gray_terracotta", 5, 2),
    ] {
        for _ in 0..stripes {
            let start = (random.next() % 192) as usize;
            let width = 1 + (random.next() % widest) as usize;

            for layer in start..start + width {
                bands[layer % 192] = color;
            }
        }
    }

    bands
}

/// Своя раскладка 26.3 по частоте смены цветов в сохранённых столбцах.
/// Оранжевые отметки разделены промежутками: случайные повторные попадания
/// прежнего варианта оставляли слишком длинные одноцветные полосы.
/// Белые полосы обрамлены серыми, как в измеренных вертикальных срезах.
fn preview_terracotta_bands(seed: i64) -> [&'static str; 192] {
    let mut bands = ["terracotta"; 192];
    let mut random = Random::new(seed ^ 0x7E44_AC07_7A00);
    let mut layer = (random.next() % 3) as usize;
    while layer < bands.len() {
        bands[layer] = "orange_terracotta";
        layer += 2 + (random.next() % 3) as usize;
    }
    for color in ["yellow_terracotta", "brown_terracotta", "red_terracotta"] {
        for _ in 0..8 {
            let start = (random.next() % 192) as usize;
            let width = 1 + (random.next() % 3) as usize;
            for layer in start..start + width { bands[layer % 192] = color; }
        }
    }
    for _ in 0..5 {
        let start = (random.next() % 192) as usize;
        let width = 1 + (random.next() % 2) as usize;
        bands[(start + 191) % 192] = "light_gray_terracotta";
        for layer in start..start + width { bands[layer % 192] = "white_terracotta"; }
        bands[(start + width) % 192] = "light_gray_terracotta";
    }
    bands
}

/// Чем заполнено место пещеры.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fluid {
    Air,
    Water,
    Lava,
    /// Каменная перемычка между разными водоёмами.
    Barrier,
}

/// Запомненные клетки водоёмов: (семя, профиль генерации, клетка) →
/// уровень и род жидкости.
type FillCache = std::collections::HashMap<(i64, u64, (i32, i32, i32)), Option<(i32, Fluid)>>;

/// Своё число клетки водоёмов.
fn cell_seed((x, y, z): (i32, i32, i32)) -> i64 {
    (x as i64)
        .wrapping_mul(341_873_128_712)
        .wrapping_add((y as i64).wrapping_mul(1_640_531_527))
        .wrapping_add((z as i64).wrapping_mul(132_897_987_541))
}

/// Середина клетки водоёмов — случайно сдвинутая внутри клетки, чтобы
/// границы водоёмов не шли по сетке.
fn aquifer_middle(cell: (i32, i32, i32)) -> (f64, f64, f64) {
    let mut random = Random::new(cell_seed(cell));
    let mut part = |size: i32| (random.next() % size as u64) as f64;

    (
        (cell.0 * 16) as f64 + part(16),
        (cell.1 * 12) as f64 + part(12),
        (cell.2 * 16) as f64 + part(16),
    )
}

/// Плавная ступенька от 0 до 1: ниже нуля — 0, выше единицы — 1, между ними
/// без изломов.
fn smooth_step(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);

    t * t * (3.0 - 2.0 * t)
}

/// Растягивает значение шума на весь промежуток от -1 до 1 и сдвигает его.
/// Края обрезаются: за ними значение всё равно осталось бы крайним.
fn stretch(value: f64, times: f64, shift: f64) -> f64 {
    (value * times + shift).clamp(-1.0, 1.0)
}

/// Доля моря — по biomes_vanilla_big.tsv (26.1.2): 40,47%, глубокого —
/// 10,41%. Прежние 2,4·шум + 0,42 давали лишь 6,22% и 0,99% на четырёх
/// семенах в квадратах 16384² (terrain_census.rs). Масштаб 2400 не меняем.
///
/// На суше сохраняем прежние квантили континентальности среди сухих клеток:
/// простой сдвиг всего шума убирал бы дальнюю сушу, плато и высокие горы.
/// Ломаная непрерывна, возрастает и соединяется с морем точно на -0,19.
fn measured_continent(noise: f64) -> f64 {
    let sea = stretch(noise, 1.8, -0.12);
    if sea < -0.19 {
        return sea;
    }

    spline(
        &[
            ((-0.19 + 0.12) / 1.8, -0.19),
            (-0.03, -0.11),
            (-0.0125, 0.03),
            (0.04, 0.3),
            (0.1, 0.5),
            (0.18, 0.75),
            (0.242, 1.0),
        ],
        noise,
    )
}

/// Морские температурные пояса по той же переписи. Пороги таблицы биомов
/// (вики, «Ocean», «Temperature») остаются общими; меняется распределение
/// входного шума только в море. Айсберги читают эту же температуру, поэтому
/// их затухание у границы замёрзшего океана остаётся согласованным с биомом.
fn ocean_temperature(temperature: f64) -> f64 {
    spline(
        &[(-1.0, -1.0), (-0.23, -0.45), (-0.07, -0.15), (0.02, 0.2), (0.24, 0.55), (1.0, 1.0)],
        temperature,
    )
}

/// Ломаная по точкам: между соседними точками значение идёт ровно, за краями
/// остаётся крайним. На таких ломаных в игре держится весь рельеф.
fn spline(points: &[(f64, f64)], at: f64) -> f64 {
    let Some(&(first_x, first_y)) = points.first() else {
        return 0.0;
    };

    if at <= first_x {
        return first_y;
    }

    for pair in points.windows(2) {
        let (left_x, left_y) = pair[0];
        let (right_x, right_y) = pair[1];

        if at <= right_x {
            let part = (at - left_x) / (right_x - left_x);

            return left_y + (right_y - left_y) * part;
        }
    }

    points.last().map(|&(_, y)| y).unwrap_or(0.0)
}

/// Уровень значения по границам: сколько границ оно превысило.
fn level(value: f64, bounds: &[f64]) -> u8 {
    bounds.iter().filter(|bound| value >= **bound).count() as u8
}

/// Состояние блока по имени — то, которое игра считает обычным.
/// Частые блоки генерации — их номера находятся один раз: искать номер
/// по имени для каждого из сотни тысяч блоков чанка слишком дорого.
struct Common {
    stone: i32,
    deepslate: i32,
    water: i32,
    lava: i32,
    ice: i32,
    bedrock: i32,
}

/// Номера частых блоков.
fn common() -> &'static Common {
    static COMMON: std::sync::OnceLock<Common> = std::sync::OnceLock::new();

    COMMON.get_or_init(|| Common {
        stone: named("stone"),
        deepslate: named("deepslate"),
        water: named("water"),
        lava: named("lava"),
        ice: named("ice"),
        bedrock: named("bedrock"),
    })
}

/// При вырезании полости оставляем поверхность моря и один блок дна.
/// Вода в отдельной пещере не должна заглушать проход, а лёд на уровне
/// моря не прерывает столб (https://minecraft.wiki/w/Ocean, «sea level»).
#[cfg(not(seedmap_core))]
pub(super) fn supports_sea(chunk: &super::Chunk, x: i32, y: i32, z: i32) -> bool {
    if y > SEA { return false; }
    let c = common();
    ((y + 1).min(SEA)..=SEA).all(|h| {
        let state = chunk.block(x, h, z);
        state == c.water || h == SEA && state == c.ice
    })
}

fn named(name: &str) -> i32 {
    blocks::state_by_name(name).unwrap_or_else(|| panic!("блок {} есть в таблице", name))
}

#[cfg(test)]
mod slope_mouth_tests {
    use super::*;

    #[test]
    fn adjacent_mouth_columns_agree_across_a_negative_chunk_border() {
        // Отдельный синтетический сид. Обе стороны входа оказываются
        // в разных чанках; их запросы по одному требуют проверки каймы.
        let t = Terrain::new(340378, Style::Vanilla).with_preview(true);
        let (x, z) = (-149681_i32, -26022);
        assert_eq!(x.rem_euclid(16), 15);
        let wide = t.relief_grid(x - 16, z - 16, x + 17, z + 16);
        for u in [x + 1, x] {
            let single = t.relief_grid(u, z, u, z);
            assert_eq!(single.top(u, z), 98);
            assert_eq!(single.top(u, z), wide.top(u, z));
            for y in 72..=120 {
                assert_eq!(single.solid(u, y, z), wide.solid(u, y, z));
            }
        }
    }

    #[test]
    fn narrow_entrance_does_not_make_a_single_column_pit() {
        let t = Terrain::new(344409, Style::Vanilla).with_preview(true);
        let (x,z) = (-49813,-74668);
        let raw = t.relief_grid_inner(x,z,x,z,false);
        let guarded = t.relief_grid(x,z,x,z);
        assert_eq!(raw.top(x,z),109);
        assert_eq!(guarded.top(x,z),127);
        let larger = t.relief_grid(x-18,z-18,x+18,z+18);
        for y in 72..=130 {assert_eq!(guarded.solid(x,y,z),larger.solid(x,y,z));}
    }

    #[test]
    fn upper_cave_samples_match_full_grid_across_negative_borders() {
        let t = Terrain::new(73, Style::Vanilla).with_preview(true);
        let full = t.cave_grid(-20, -8, 8, 20, 180);
        for (x,z) in [(-17, -1), (-16, 0), (-15, 5), (0, 15), (4, 16)] {
            let small = t.cave_grid_from(x, z, x, z, 87, 152);
            for y in 87..=152 {
                assert_eq!(small.values(x,y,z),full.values(x,y,z));
            }
        }
    }
}

#[cfg(all(test, not(seedmap_core)))]
mod tests {
    use super::*;

    #[test]
    fn gorge_outlet_deepens_only_submerged_channels() {
        let bed = |continent, temperature, surface| {
            let c = Climate { continent, erosion: -0.3, weirdness: 0.0, temperature, humidity: 0.0 };
            let mut r = Relief { surface, wobble: 2.0, rugged: 0.5, wide: 0.0, cap: 70.0 };
            r.inland_river(&c);
            r.surface
        };
        let extra = |c, y| bed(c, -0.6, y) - bed(c, 0.3, y);
        assert!(extra(-0.06, 50.0) > 8.0);
        assert_eq!(extra(-0.06, 65.0), 0.0);
        assert_eq!(extra(-0.1, 50.0), 0.0);
        assert_eq!(extra(0.25, 50.0), 0.0);
    }

    #[test]
    fn river_bed_adjustment_respects_frost_and_dry_banks() {
        let sample = |temperature, erosion, weirdness| {
            let c = Climate { continent: 0.25, erosion, weirdness, temperature, humidity: 0.0 };
            let mut r = Relief { surface: 64.0, wobble: 2.0, rugged: 0.5, wide: 0.0, cap: 70.0 };
            r.inland_river(&c);
            r
        };
        let frozen = sample(-0.55, 0.2, 0.0);
        let warm = sample(0.1, 0.2, 0.0);
        assert_eq!(frozen.surface, SEA as f64 - 8.5);
        assert!((warm.surface - frozen.surface - 0.3).abs() < 1e-8);
        assert!((warm.cap - warm.surface - 1.5).abs() < 1e-8);
        assert_eq!(sample(0.1, -0.26, 0.0).surface, sample(-0.55, -0.26, 0.0).surface);
        assert_eq!(sample(0.1, 0.2, 0.2).surface, 64.0);
    }

    #[test]
    fn ridge_changes_keep_the_density_of_unrelated_landforms() {
        // Сравниваем все опорные узлы, включая соседние с нужным блоком.
        // Один изменённый угол сдвигал потолок шахты на глубине Y=49.
        let a = 1_792_932_773_345_722_119;
        let b = 100_554_032_945_340;
        for (seed, x, z) in [
            (a, -1749, 99), (a, 260, -344), (a, 976, -150), // река и два навеса
            (a, -5530, -840), (a, 610, 290), // терракотовые столбы и серные пещеры
            (b, -168, -1384), (b, -586, -1568), // древний город и луг с лагерем
        ] {
            let terrain = Terrain::new(seed, Style::Vanilla).with_preview(true);
            for dx in [0, CELL_WIDTH] {
                for dz in [0, CELL_WIDTH] {
                    let (u, v) = ((x & !3) + dx, (z & !3) + dz);
                    let c = terrain.climate_at(u, v);
                    let base = terrain.relief_for(&c, u, v, false);
                    let shaped = terrain.relief_at(&c, u, v);
                    for y in (40..=160).step_by(CELL_HEIGHT as usize) {
                        assert_eq!(terrain.density(&base, u, y, v), terrain.density(&shaped, u, y, v),
                            "изменился узел {u} {y} {v}");
                    }
                }
            }
        }
    }

    #[test]
    fn old_ridge_density_at_edges_and_current_density_in_unexplored_country() {
        let fresh = Terrain::new(13, Style::Vanilla).with_preview(true);
        let mut upgraded = Terrain::new(13, Style::Vanilla).with_preview(true);
        upgraded.edges = Some(crate::world::terrain_edges::fixture(&[(-1, -1)]));
        assert_ne!(fresh.generation_profile(), upgraded.generation_profile());
        for erosion in [-0.55, 0.5] {
            let c = Climate { continent: 0.35, erosion, weirdness: 0.48, temperature: -0.35, humidity: 0.0 };
            let mut partial = false;
            for x in (-16..=128).step_by(4) {
                let base = fresh.relief_for(&c, x, -8, false);
                let latest = fresh.relief_at(&c, x, -8);
                let sample = upgraded.relief_at(&c, x, -8);
                let values = |r: &Relief| [r.surface, r.wobble, r.rugged, r.wide, r.cap];
                if x <= 8 {
                    assert_eq!(values(&sample), values(&base));
                } else if x >= 104 {
                    assert_eq!(values(&sample), values(&latest));
                } else {
                    partial |= values(&sample) != values(&base) && values(&sample) != values(&latest);
                }
            }
            assert!(partial, "не сработал плавный переход при эрозии {erosion}");
        }
    }

    #[test]
    fn ridge_changes_fade_out_in_humid_taiga() {
        let terrain = Terrain::new(1_792_932_773_345_722_119, Style::Vanilla).with_preview(true);
        // Одна и та же граница у снежного гребня и у ветреных холмов.
        for erosion in [-0.5, 0.5] {
            for temperature in [-0.42, -0.31, -0.18] {
                let relief = |humidity, shape| {
                    let c = Climate { continent: 0.35, erosion, weirdness: 0.6, temperature, humidity };
                    terrain.relief_for(&c, 48, -32, shape)
                };
                let dry = relief(0.1, true);
                let edge = relief(0.2, true);
                let forest = relief(0.4, true);
                let base = relief(0.4, false);
                assert!((edge.surface - dry.surface) * (forest.surface - edge.surface) > 0.0);
                for y in (48..=160).step_by(CELL_HEIGHT as usize) {
                    assert_eq!(terrain.density(&forest, 48, y, -32), terrain.density(&base, 48, y, -32));
                }
            }
        }
    }

    #[test]
    fn windswept_ridge_preserves_the_aquifer_reference_level() {
        let terrain = Terrain::new(1_792_932_773_345_722_119, Style::Vanilla).with_preview(true);
        let mut changed = 0;
        for cx in 7..20 {
            for cz in -39..-26 {
                let (x, z) = (cx * 16 + 8, cz * 16 + 8);
                let c = terrain.climate_at(x, z);
                let base = terrain.relief_for(&c, x, z, false);
                let shaped = terrain.relief_at(&c, x, z);
                let level = |r: Relief| r.surface.min(r.cap).floor() as i32;
                assert_eq!(terrain.rough_surface(cx, cz), level(base));
                changed += usize::from(level(shaped) != level(base));
            }
        }
        assert!(changed > 40, "в выборке не осталось выраженного хребта");
    }

    #[test]
    fn shallow_bay_keeps_connected_sand_without_a_four_block_grid() {
        // Выравниваем только высоту, сохраняя биомы бухты. На мелководье
        // без пятен глины и гравия проверяем саму границу двух грунтов.
        const SIDE: usize = 136;
        let terrain = Terrain::new(1_792_932_773_345_722_119, Style::Vanilla).with_preview(true);
        let mut sand = Vec::with_capacity(SIDE * SIDE);
        for z in -1036..-900 {
            for x in 2996..3132 {
                let mut column = Column { biome: terrain.biome_at(x, z), ..Column::flat(SEA - 3) };
                column.biome = terrain.cover_biome(&column, x, z, column.height);
                sand.push(terrain.seabed(&column, x, z, 0) == Some("sand"));
            }
        }
        let area = sand.iter().filter(|&&sandy| sandy).count();
        let (mut isolated, mut edges, mut grid) = (0, 0, 0);
        for i in SIDE..sand.len() - SIDE {
            let (x, z) = (i % SIDE, i / SIDE);
            if x == 0 || x == SIDE - 1 { continue; }
            if [i - 1, i + 1, i - SIDE, i + SIDE].iter().all(|&j| sand[i] != sand[j]) {
                isolated += 1;
            }
            for (j, axis) in [(i + 1, x), (i + SIDE, z)] {
                if sand[i] != sand[j] {
                    edges += 1;
                    if axis % 4 == 3 { grid += 1; }
                }
            }
        }
        assert!((5000..7500).contains(&area), "песок занял {area} столбцов");
        assert!(isolated <= 12, "одиночных столбцов на мелководье {isolated}");
        assert!((450..1100).contains(&edges), "длина края {edges}");
        assert!(grid * 2 < edges, "граница повторяет сетку в {grid} из {edges} мест");
    }

    #[test]
    fn shelf_selection_is_local_and_preserves_weather_land_and_lower_ledges() {
        for (style, preview) in [(Style::Vanilla, true), (Style::Vanilla, false), (Style::Smooth, true)] {
            let terrain = Terrain::new(1_792_932_773_345_722_119, style).with_preview(preview);
            let edges = (-33..=33).flat_map(|x| [-33, -32, -1, 0, 15, 16].map(|z| (x, z)));
            let bay = (2996..3132).flat_map(|x| [-1028, -967].map(|z| (x, z)));
            let mut changed = 0;
            for (x, z) in edges.chain(bay) {
                let column = Column { biome: terrain.biome_at(x, z), ..Column::flat(SEA - 3) };
                let (cx, cz) = terrain.shelf_cell(x, z);
                assert_eq!((cx & 3, cz & 3), (0, 0));
                assert!((-2..=5).contains(&(x - cx)) && (-2..=5).contains(&(z - cz)));
                let roll = terrain.surface_roll(x, z);
                let weather = terrain.biome_at(x + (roll % 5) as i32 - 2, z + ((roll >> 8) % 5) as i32 - 2);
                assert_eq!(terrain.weather_biome(&column, x, z), weather);
                for depth in [-2, 0, 1, 3, 10, 11, 24] {
                    let top = SEA - depth;
                    let level = Column { height: top, ..column };
                    let shallow = preview && style == Style::Vanilla && (1..=10).contains(&depth);
                    let expected = if shallow { terrain.biome_at(cx, cz) } else { weather };
                    if expected != weather { changed += 1; }
                    assert_eq!(terrain.cover_biome(&level, x, z, top), expected);
                    assert_eq!(terrain.cover_biome(&level, x, z, top - 1), weather);
                }
            }
            assert_eq!(changed > 0, preview && style == Style::Vanilla);
        }
    }

    #[test]
    fn submerged_cover_transitions_from_soil_to_a_single_deep_layer() {
        let terrain = Terrain::smooth(37).with_preview(true);
        let at = |biome, water, depth, x| {
            let column = Column { biome, ..Column::flat(SEA - water) };
            terrain.seabed(&column, x, -47, depth)
        };
        let mut gravel = 0;
        for x in -256..256 {
            let q = terrain.soil_quantile(x, -47);
            let soil = beach_sand_depth(q);
            for biome in [Biome::River, Biome::ColdOcean, Biome::LukewarmOcean] {
                assert_eq!(at(biome, 5 + soil, soil - 1, x), Some("dirt"));
                assert_eq!(at(biome, 5 + soil, soil, x), None);
                assert_eq!(at(biome, 6 + soil, 1, x), None);
            }
            for biome in [Biome::Beach, Biome::SnowyBeach, Biome::WarmOcean] {
                assert_eq!(at(biome, 2, soil - 1, x), Some("sand"));
                assert_eq!(at(biome, 2, soil, x), Some("sandstone"));
                assert_eq!(at(biome, 2, beach_base_depth(q), x), None);
            }
            let cold = at(Biome::ColdOcean, 18, 0, x);
            assert!(matches!(cold, None | Some("gravel")));
            gravel += i32::from(cold.is_some());
            for biome in [Biome::WarmOcean, Biome::LukewarmOcean, Biome::DeepLukewarmOcean] {
                assert_eq!(at(biome, 18, 0, x), cold.map(|_| "sand"));
                assert_eq!(at(biome, 18, 1, x), None);
            }
        }
        assert!(gravel >= 450, "не сплошное дно на глубине: {gravel}/512");
    }

    /// Независимый контроль формы в готовых чанках: биомы и природный верх,
    /// а не совпадение координат с оригиналом. Границы — перепись регионов,
    /// допуск высоты прежний, пять блоков. Пока корень A5 не исправлен,
    /// этот воспроизводитель должен явно оставаться незакрытым [проверить].
    #[test]
    #[ignore = "A5: полки и профили гор пока вне допуска переписи [проверить]"]
    fn preview_a5_high_terrain_profiles_match_saved_regions() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../testdata/world-profile/genaudit-26.3/batch-a5/regression-plan.json")).unwrap();
        let generator = crate::world::Generator::Normal(
            Terrain::new(fixture["seed"].as_i64().unwrap(), Style::Vanilla).with_preview(true));
        let natural = |name: &str| {
            matches!(name, "grass_block" | "dirt" | "coarse_dirt" | "rooted_dirt" | "podzol" | "mycelium"
                | "mud" | "clay" | "sand" | "red_sand" | "sandstone" | "red_sandstone" | "gravel"
                | "stone" | "granite" | "diorite" | "andesite" | "deepslate" | "tuff" | "calcite"
                | "terracotta" | "snow_block" | "powder_snow" | "ice" | "packed_ice" | "blue_ice"
                | "moss_block" | "pale_moss_block" | "netherrack" | "soul_sand" | "soul_soil"
                | "basalt" | "blackstone" | "end_stone" | "bedrock" | "obsidian" | "sulfur" | "cinnabar")
                || name.ends_with("_ore") || name.ends_with("_terracotta") || name.starts_with("raw_")
        };
        let mut failures = Vec::new();
        for case in fixture["cases"].as_array().unwrap() {
            let biome = Biome::by_name(case["biome"].as_str().unwrap(), true).unwrap();
            let mut heights = Vec::new();
            for window in case["windows"].as_array().unwrap() {
                let [x0, z0, x1, z1] = std::array::from_fn(|i| window[i].as_i64().unwrap() as i32);
                for cx in x0..=x1 { for cz in z0..=z1 {
                    let chunk = crate::world::Chunk::generated(&generator, cx, cz);
                    for x in 0..16 { for z in 0..16 {
                        let top = (BOTTOM..BOTTOM + crate::world::WORLD_HEIGHT).rev().find(|&y| {
                            crate::blocks::block_at_state(chunk.block(x, y, z)).is_some_and(natural)
                        }).unwrap();
                        if chunk.biome(x, top, z) == biome.number() as u16 { heights.push(top); }
                    } }
                } }
            }
            assert!(heights.len() >= case["minimum_columns"].as_u64().unwrap() as usize,
                "{}: недостаточная выборка {}", biome.name(), heights.len());
            heights.sort_unstable();
            let maximum = *heights.last().unwrap();
            let median = f64::from(heights[(heights.len()-1)/2] + heights[heights.len()/2]) / 2.0;
            println!("{}: {} столбцов, медиана {median}, максимум {maximum}", biome.name(), heights.len());
            if case["maximum_height"].as_i64().is_some_and(|limit| i64::from(maximum) > limit)
                || case["median_height_min"].as_f64().is_some_and(|limit| median < limit)
                || case["median_height_max"].as_f64().is_some_and(|limit| median > limit) {
                failures.push(format!("{}: медиана {median}, максимум {maximum}", biome.name()));
            }
        }
        assert!(failures.is_empty(), "A5 [проверить]: {}", failures.join("; "));
    }

    /// Регрессии переписи: считаем готовые блоки в своём биоме, а не
    /// совпадение координат с оригиналом. Малые окна имеют широкий допуск;
    /// строгие пять процентных пунктов проверяются полной переписью.
    #[test]
    fn preview_a3_surface_regressions_in_generated_chunks() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../testdata/world-profile/genaudit-26.3/batch-a3/regression-plan.json")).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let terrain = Terrain::new(case["seed"].as_i64().unwrap(), Style::Vanilla).with_preview(true);
            let biome = Biome::by_name(case["biome"].as_str().unwrap(), true).unwrap();
            let depth = case["depth"].as_i64().unwrap() as i32;
            let (cx, cz) = (case["centre_chunk"][0].as_i64().unwrap() as i32,
                case["centre_chunk"][1].as_i64().unwrap() as i32);
            let radius = case["radius"].as_i64().unwrap() as i32;
            let generator = crate::world::Generator::Normal(terrain);
            let crate::world::Generator::Normal(terrain) = &generator else { unreachable!() };
            let (mut matching, mut total) = (0, 0);
            for cx in cx-radius..=cx+radius { for cz in cz-radius..=cz+radius {
                let grid = terrain.relief_grid(cx*16-1, cz*16-1, cx*16+16, cz*16+16);
                let chunk = crate::world::Chunk::generated(&generator, cx, cz);
                for x in 0..16 { for z in 0..16 {
                    let column = terrain.column_in(cx*16+x, cz*16+z, Some(&grid));
                    if chunk.biome(x, column.height, z) != biome.number() as u16 { continue; }
                    total += 1;
                    matching += usize::from(crate::blocks::block_at_state(
                        chunk.block(x, column.height-depth, z)) == case["block"].as_str());
                } }
            } }
            assert!(total >= 64, "{}: недостаточная выборка {total}", biome.name());
            let percent = matching as f64 * 100.0 / total as f64;
            assert!((case["minimum_percent"].as_f64().unwrap()..=case["maximum_percent"].as_f64().unwrap()).contains(&percent),
                "{} -{depth}: {matching}/{total} = {percent}%", biome.name());
        }
    }

    /// Сохранённые чанки трёх семян: до исправления потоков состав этих
    /// клеток не совпадал. Допуск — одна клетка на границе, а не блоки мира.
    #[test]
    fn preview_named_climate_streams_reach_generated_chunk_biomes() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../testdata/world-profile/genaudit-26.3/batch-a-phase.json")).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let terrain = Terrain::new(case["seed"].as_i64().unwrap(),Style::Vanilla).with_preview(true);
            let generator = crate::world::Generator::Normal(terrain);
            let (cx,cz) = (case["chunk"][0].as_i64().unwrap() as i32,case["chunk"][1].as_i64().unwrap() as i32);
            let chunk = crate::world::Chunk::generated(&generator,cx,cz);
            let mut counts = std::collections::BTreeMap::<&str,i64>::new();
            for z in (2..16).step_by(4) { for x in (2..16).step_by(4) {
                let id = chunk.biome(x,case["sample_y"].as_i64().unwrap() as i32,z);
                let biome = Biome::ALL.iter().chain(Biome::PREVIEW.iter())
                    .find(|biome|biome.number() as u16==id).unwrap();
                *counts.entry(biome.name()).or_default() += 1;
            } }
            for (biome,count) in &counts {
                let reference = case["quart_biomes"][*biome].as_i64().unwrap_or(0);
                assert!((count-reference).abs() <= 1,"{} {cx}/{cz}: {biome} {count}/{reference}",case["label"]);
            }
            for (biome,count) in case["quart_biomes"].as_object().unwrap() {
                assert!((counts.get(biome.as_str()).copied().unwrap_or(0)-count.as_i64().unwrap()).abs() <= 1);
            }
        }
    }

    /// Доли считаются по двум квадратам вместе: перестановка биомов не
    /// превращает несовпадение координат в ошибку состава мира.
    #[test]
    fn preview_common_biome_shares_follow_region_census() {
        let reference: serde_json::Value = serde_json::from_str(include_str!(
            "../../testdata/world-profile/genaudit-26.3/batch-a.json")).unwrap();
        let mut counts = std::collections::BTreeMap::<&str,usize>::new();
        let mut total = 0;
        for (seed,x0,z0) in [(1_792_932_773_345_722_119,-2064,-1440),(100_554_032_945_340,-1072,-1568)] {
            let terrain = Terrain::new(seed,Style::Vanilla).with_preview(true);
            for z in (z0..z0+3088).step_by(16) { for x in (x0..x0+3088).step_by(16) {
                *counts.entry(terrain.biome_at(x+2,z+2).name()).or_default() += 1;
                total += 1;
            } }
        }
        for (name,value) in reference["pooled_reference_surface_percent"].as_object().unwrap() {
            let measured = *counts.get(name.as_str()).unwrap_or(&0) as f64 * 100.0 / total as f64;
            assert!((measured-value.as_f64().unwrap()).abs() <= 1.0,"{name}: {measured}, оригинал {value}");
        }
    }

    /// Незатронутые рамкой пятна: на втором семени прежняя поправка
    /// давала 4456 м² вместо 64. Один общий порог не ловил эту регрессию.
    #[test]
    fn preview_desert_patches_are_not_single_cell_boundary_noise() {
        for (seed,x0,z0,reference) in [
            (1_792_932_773_345_722_119,-2064,-1440,5024.0_f64),
            (100_554_032_945_340,-1072,-1568,64.0_f64),
        ] {
        let terrain = Terrain::new(seed,Style::Vanilla).with_preview(true);
        let side = 3088/4;
        let mut desert = vec![false;side*side];
        for z in 0..side { for x in 0..side {
            desert[z*side+x] = terrain.biome_at(x0+x as i32*4+2,z0+z as i32*4+2) == Biome::Desert;
        } }
        let mut areas = Vec::new();
        for start in 0..desert.len() {
            if !desert[start] { continue; }
            desert[start] = false;
            let mut stack = vec![start]; let mut area = 0; let mut edge = false;
            while let Some(at) = stack.pop() {
                area += 16;
                let (x,z) = (at%side,at/side);
                edge |= x==0 || z==0 || x+1==side || z+1==side;
                for next in [(x>0).then(||at-1),(x+1<side).then_some(at+1),
                    (z>0).then(||at-side),(z+1<side).then_some(at+side)].into_iter().flatten() {
                    if desert[next] { desert[next] = false; stack.push(next); }
                }
            }
            if !edge { areas.push(area); }
        }
        areas.sort_unstable();
        assert!(areas.len()>=5);
        let median = f64::from(areas[(areas.len()-1)/2]+areas[areas.len()/2])/2.0;
        assert!((median-reference).abs() <= 64.0,"семя {seed}: {median}, оригинал {reference}");
        }
    }

    /// Совместные квантили двух семян, настоящая сетка плотности чанков.
    #[test]
    fn preview_relief_has_low_common_hills_and_a_high_peak_tail() {
        let mut heights = Vec::new();
        for (seed,x0,z0) in [(1_792_932_773_345_722_119,-2064,-1440),(100_554_032_945_340,-1072,-1568)] {
            let terrain = Terrain::new(seed,Style::Vanilla).with_preview(true);
            for z in (z0..z0+3088).step_by(128) { for x in (x0..x0+3088).step_by(128) {
                let grid = terrain.relief_grid(x,z,x+15,z+15);
                for dz in (0..16).step_by(4) { for dx in (0..16).step_by(4) {
                    heights.push(terrain.column_in(x+dx,z+dz,Some(&grid)).height);
                } }
            } }
        }
        heights.sort_unstable();
        let reference: serde_json::Value = serde_json::from_str(include_str!(
            "../../testdata/world-profile/genaudit-26.3/batch-a.json")).unwrap();
        let p95 = heights[(heights.len()-1)*95/100];
        assert!((p95-reference["reference_height_pooled"]["95"].as_i64().unwrap() as i32).abs() <= 5,"p95={p95}");
        assert!(*heights.last().unwrap() >= 140,"потерян хвост высоких пиков");
    }

    /// На третьем семени здесь обычное море, а не тёплое. Точные
    /// расстояния с шагом 4 и допуск 16 считает отдельная перепись.
    #[test]
    fn preview_warm_oceans_are_not_hundreds_of_blocks_wide_on_every_seed() {
        for (seed,x0,z0) in [(1_792_932_773_345_722_119,-2064,-1440),(100_554_032_945_340,-1072,-1568),(20_261_025,-1072,-1568)] {
            let terrain = Terrain::new(seed,Style::Vanilla).with_preview(true);
            let mut land = Vec::new(); let mut warm = Vec::new();
            for z in (z0..z0+3088).step_by(32) { for x in (x0..x0+3088).step_by(32) {
                let biome = terrain.biome_at(x+2,z+2);
                if !biome.is_ocean() { land.push((x,z)); }
                if biome == Biome::WarmOcean || (seed == 20_261_025 && biome == Biome::Ocean) { warm.push((x,z)); }
            } }
            let mut distances = Vec::new();
            for (x,z) in warm {
                let squared = land.iter().map(|&(lx,lz)| (lx-x).pow(2)+(lz-z).pow(2)).min().unwrap();
                let edge = (x-x0+16).min(z-z0+16).min(x0+3088-x).min(z0+3088-z);
                if squared < edge*edge { distances.push(squared); }
            }
            distances.sort_unstable();
            assert!(distances.len()>50);
            assert!(distances[distances.len()/2] <= 200*200,"семя {seed}: море слишком широкое");
        }
    }

    /// Проверяется сохранённый результат генератора, а не только классификатор.
    #[test]
    fn preview_dappled_chunk_contains_biome_and_poplar_logs() {
        let reference: serde_json::Value = serde_json::from_str(include_str!(
            "../../testdata/world-profile/genaudit-26.3/batch-a.json")).unwrap();
        let sample = &reference["dappled_chunk"];
        let (cx,cz) = (sample["x"].as_i64().unwrap() as i32,sample["z"].as_i64().unwrap() as i32);
        let terrain = Terrain::new(sample["seed"].as_i64().unwrap(),Style::Vanilla).with_preview(true);
        let generator = crate::world::Generator::Normal(terrain);
        let chunk = crate::world::Chunk::generated(&generator,cx,cz);
        let mut cells = 0; let mut logs = 0;
        for z in (2..16).step_by(4) { for x in (2..16).step_by(4) {
            cells += usize::from(chunk.biome(x,80,z) == Biome::DappledForest.number() as u16);
        } }
        for z in 0..16 { for x in 0..16 { for y in 62..180 {
            logs += usize::from(crate::blocks::block_at_state(chunk.block(x,y,z)) == Some("poplar_log"));
        } } }
        assert_eq!(cells,16);
        assert!(logs>0,"пятнистый лес без тополей");
    }

    #[test]
    fn preview_dappled_accepts_the_entire_positive_weirdness_band() {
        for weirdness in [-0.1,0.0,0.01,0.2,0.39,0.6] {
            let climate = Climate { continent:0.2,temperature:-0.3,humidity:-0.5,erosion:0.7,weirdness };
            assert_eq!(dappled_climate(&climate),weirdness>0.0);
        }
    }

    /// До исправления климата биом был вообще недостижим; проверяем
    /// настоящий чанк и сушу с мицелием, а не ручной Climate ниже порога.
    #[test]
    fn preview_mushroom_island_reaches_generated_chunks() {
        let sample: serde_json::Value = serde_json::from_str(include_str!(
            "../../testdata/world-profile/genaudit-26.3/batch-a-mushroom.json")).unwrap();
        let seed = sample["seed"].as_i64().unwrap();
        let (cx,cz) = (sample["chunk"][0].as_i64().unwrap() as i32,sample["chunk"][1].as_i64().unwrap() as i32);
        let terrain = Terrain::new(seed,Style::Vanilla).with_preview(true);
        let old = Terrain::new(seed,Style::Vanilla);
        assert_ne!(old.biome_at(cx*16+8,cz*16+8),Biome::MushroomFields);
        let grid = terrain.relief_grid(cx*16,cz*16,cx*16+15,cz*16+15);
        let columns: Vec<_> = (0..16).flat_map(|z|(0..16).map(move |x|(x,z))).map(|(x,z)|
            (x,z,terrain.column_in(cx*16+x,cz*16+z,Some(&grid)))).collect();
        let generator = crate::world::Generator::Normal(terrain);
        let chunk = crate::world::Chunk::generated(&generator,cx,cz);
        let mut mushroom = 0; let mut dry_mycelium = 0;
        for (x,z,col) in columns {
            if col.biome != Biome::MushroomFields { continue; }
            mushroom += 1;
            if col.height >= SEA && crate::blocks::block_at_state(chunk.block(x,col.height,z)) == Some("mycelium") {
                dry_mycelium += 1;
            }
        }
        assert!(mushroom>64,"остров не появился");
        assert!(dry_mycelium>16,"остров остался под водой");
    }

    #[test]
    fn preview_mushroom_shore_keeps_mycelium_above_water() {
        let terrain = Terrain::new(42,Style::Vanilla).with_preview(true);
        for height in [50,61,62,68] {
            let column = Column { biome:Biome::MushroomFields,..Column::flat(height) };
            if height < SEA {
                assert_ne!(terrain.surface(&column,0,height,0,0),Some("mycelium"));
            } else {
                assert_eq!(terrain.surface(&column,0,height,0,0),Some("mycelium"));
            }
        }
    }

    /// Свежие сохранённые чанки для независимой переписи; миры вне репозитория.
    #[test]
    #[ignore]
    fn export_batch_a_263_chunks() {
        let plan: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
            std::env::var("BATCH_A_PLAN").expect("BATCH_A_PLAN")).unwrap()).unwrap();
        for sample in plan["samples"].as_array().unwrap() {
            let seed = sample["seed"].as_i64().unwrap();
            let root = std::path::Path::new(sample["output"].as_str().unwrap());
            let region = root.join("region");
            assert!(!root.join("level.dat").exists(),"нужен свежий каталог");
            std::fs::create_dir_all(&region).unwrap();
            let terrain = Terrain::new(seed, Style::Vanilla).with_preview(true);
            let spawn = crate::world::spawn_search::find_preview(|x,z| terrain.column_at(x,z));
            std::fs::write(root.join("level.dat"), format!("seed={seed}\nspawn={} {} {}\n", spawn.0,spawn.1,spawn.2)).unwrap();
            let generator = crate::world::Generator::Normal(terrain);
            for pair in sample["chunks"].as_array().unwrap() {
                let (x,z) = (pair[0].as_i64().unwrap() as i32,pair[1].as_i64().unwrap() as i32);
                let chunk = crate::world::Chunk::generated(&generator,x,z);
                crate::world::region::write(&region,x,z,&chunk.to_bytes()).unwrap();
            }
            println!("{}: {} чанков",seed,sample["chunks"].as_array().unwrap().len());
        }
    }

    /// Глубина выбирает вариант моря, а не другой температурный пояс.
    #[test]
    fn preview_ocean_temperature_bands_are_shared_across_depths() {
        let terrain = Terrain::new(42, Style::Vanilla).with_preview(true);
        for i in -100..=100 {
            let shallow = Climate { continent: -0.3, temperature: f64::from(i) / 100.0,
                humidity: 0.0, erosion: 0.0, weirdness: 0.0 };
            let deep = Climate { continent: -0.6, ..shallow };
            let a = terrain.biome_climate(&shallow);
            let b = terrain.biome_climate(&deep);
            assert_eq!(a.temperature, b.temperature);
            assert_eq!(biome_of(&a) == Biome::WarmOcean, biome_of(&b) == Biome::WarmOcean);
        }
    }

    /// Высокое плато не покрывается новыми столбами; они только в низинах.
    #[test]
    fn hoodoo_relief_is_lowland_only_and_seeded_in_world_coordinates() {
        let a = Terrain::new(42, Style::Vanilla).with_preview(true);
        let b = Terrain::new(43, Style::Vanilla).with_preview(true);
        let mut raised = 0; let mut different = 0;
        for x in -40..40 { for z in -40..40 {
            let h = a.hoodoo_top(x, z, 70);
            assert!((70..=118).contains(&h));
            raised += usize::from(h > 82);
            different += usize::from(h != b.hoodoo_top(x, z, 70));
            for base in [50, 112, 180] { assert_eq!(a.hoodoo_top(x, z, base), base); }
        } }
        assert!(raised > 0 && different > 0, "поднято {raised}, отличается {different}");
    }

    /// Срез 70→63 повторяет измеренные низины: песок, затем оранжевая глина.
    #[test]
    fn preview_badlands_low_floor_is_orange_below_red_sand() {
        let terrain = Terrain::new(42, Style::Vanilla).with_preview(true);
        for biome in [Biome::Badlands, Biome::ErodedBadlands, Biome::WoodedBadlands] {
            let column = Column { biome, ..Column::flat(70) };
            assert_eq!(terrain.surface(&column, 0, 70, 0, 0), Some("red_sand"));
            for y in 63..70 {
                assert_eq!(terrain.surface(&column, 0, y, 0, 70-y), Some("orange_terracotta"));
            }
        }
        let reset = Terrain::new(42, Style::Vanilla).with_preview(true).with_preview(false);
        assert_eq!(reset.bands, Terrain::new(42, Style::Vanilla).bands);
    }

    /// Поверхность любого биома на любой глубине и высоте — существующий
    /// блок: в проверочных чанках попадаются не все биомы, а неизвестное
    /// имя уронило бы генерацию.
    #[test]
    fn every_surface_block_exists() {
        let terrain = Terrain::new(31_337, Style::Vanilla);

        for biome in Biome::ALL {
            for height in [40, 63, 70, 100, 150, 200] {
                let column = Column { height, biome, steep: false, ..Column::flat(height) };

                for (x, z) in [(0, 0), (17, -5), (-300, 90), (1234, 4321)] {
                    for depth in 0..14 {
                        if let Some(name) = terrain.surface(&column, x, height - depth, z, depth) {
                            let known = if name.contains('[') {
                                crate::blocks::state_from_text(name).is_some()
                            } else {
                                crate::blocks::state_by_name(name).is_some()
                            };

                            assert!(known, "{:?}: нет блока {}", biome, name);
                        }
                    }
                }
            }
        }
    }

    /// Биом один на всю клетку 4×4 — и в сетке чанка, и у отдельно
    /// посчитанного столбца: иначе земля и цвета у клиента расходились бы
    /// на стыках биомов.
    #[test]
    fn biome_is_one_per_cell() {
        for style in [Style::Vanilla, Style::Smooth] {
            let terrain = Terrain::new(7_777, style);

            for (cell_x, cell_z) in [(0, 0), (-3, 5), (250, -410), (-777, -1)] {
                let (x0, z0) = (cell_x * 4, cell_z * 4);
                let biome = terrain.column_at(x0 + 2, z0 + 2).biome;
                let grid = terrain.relief_grid(x0 - 1, z0 - 1, x0 + 4, z0 + 4);

                for x in x0..x0 + 4 {
                    for z in z0..z0 + 4 {
                        assert_eq!(terrain.column_at(x, z).biome, biome, "{:?}: {} {}", style, x, z);

                        if style == Style::Vanilla {
                            assert_eq!(terrain.column_in(x, z, Some(&grid)).biome, biome);
                        }
                    }
                }
            }
        }
    }

    /// Жидкость водоёма нигде не стоит вплотную к воздуху или чужой
    /// жидкости сбоку или сверху: иначе только что сложенный чанк сразу
    /// течёт в пещеры (так было: сотня мест на чанк, 130 блоков текущей
    /// воды). Над водой воздух может быть — это гладь водоёма.
    #[test]
    fn aquifer_fluid_does_not_touch_air_from_the_side() {
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);

        for x in -24..24 {
            for z in -24..24 {
                for y in -60..60 {
                    let here = terrain.aquifer_at(x, y, z);

                    if !matches!(here, Fluid::Water | Fluid::Lava) {
                        continue;
                    }

                    for (dx, dy, dz) in [(0, -1, 0), (-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)] {
                        let beside = terrain.aquifer_at(x + dx, y + dy, z + dz);

                        assert!(
                            beside == here || beside == Fluid::Barrier,
                            "{:?} в {} {} {} рядом с {:?}",
                            here, x, y, z, beside
                        );
                    }
                }
            }
        }
    }

    /// Профили не делят кэш аквиферов, даже при чередовании генераторов.
    #[test]
    fn aquifer_cache_distinguishes_generation_profiles() {
        let legacy = Terrain::new(100_554_032_945_340, Style::Vanilla);
        let preview = Terrain::new(100_554_032_945_340, Style::Vanilla).with_preview(true);
        let mut differences = 0;

        for x in -8..8 {
            for z in -8..8 {
                for y in 0..2 {
                    let cell = (x, y, z);
                    let old = legacy.decide_fill(cell);
                    let new = preview.decide_fill(cell);
                    differences += usize::from(old != new);

                    for (terrain, expected) in [(&legacy, old), (&preview, new), (&legacy, old), (&preview, new)] {
                        assert_eq!(terrain.aquifer_fill(cell), expected);
                    }
                }
            }
        }

        assert!(differences > 0, "выборка должна различать правила профилей");
    }

    /// Мир повторяется: одно семя — один и тот же рельеф.
    #[test]
    fn the_same_seed_gives_the_same_world() {
        let one = Terrain::smooth(1234);
        let same = Terrain::smooth(1234);
        let other = Terrain::smooth(1235);

        let mut differs = false;

        for step in 0..64 {
            let (x, z) = (step * 7, step * 13);

            assert_eq!(one.column_at(x, z).height, same.column_at(x, z).height);
            differs |= one.column_at(x, z).height != other.column_at(x, z).height;
        }

        assert!(differs, "разные семена дали один и тот же мир");
    }

    /// Поверхность не проваливается за пределы мира и не упирается в потолок.
    #[test]
    fn the_surface_stays_in_the_world() {
        let terrain = Terrain::smooth(99);

        for step in 0..3000 {
            let x = (step * 37) % 6000 - 3000;
            let z = (step * 53) % 6000 - 3000;
            let height = terrain.column_at(x, z).height;

            assert!(height > BOTTOM + 8, "поверхность у дна мира: {}", height);
            assert!(height < 250, "поверхность под небом: {}", height);
        }
    }

    /// Ломаная идёт через свои точки и не выходит за края.
    #[test]
    fn a_spline_goes_through_its_points() {
        let points = [(-1.0, 10.0), (0.0, 20.0), (1.0, 40.0)];

        assert_eq!(spline(&points, -1.0), 10.0);
        assert_eq!(spline(&points, 0.0), 20.0);
        assert_eq!(spline(&points, 1.0), 40.0);
        assert_eq!(spline(&points, -5.0), 10.0, "за левым краем");
        assert_eq!(spline(&points, 5.0), 40.0, "за правым краем");
        assert_eq!(spline(&points, 0.5), 30.0, "посередине");
    }

    /// Уровни считаются по границам с вики.
    #[test]
    fn levels_match_the_wiki() {
        let cold = Climate {
            continent: 0.0,
            erosion: 0.0,
            weirdness: 0.0,
            temperature: -1.0,
            humidity: -1.0,
        };

        assert_eq!(cold.temperature_level(), 0);
        assert_eq!(cold.humidity_level(), 0);

        let hot = Climate { temperature: 0.9, humidity: 0.9, ..cold };

        assert_eq!(hot.temperature_level(), 4);
        assert_eq!(hot.humidity_level(), 4);

        // Границы эрозии: семь уровней.
        let flat = Climate { erosion: 0.9, ..cold };
        let steep = Climate { erosion: -0.9, ..cold };

        assert_eq!(flat.erosion_level(), 6);
        assert_eq!(steep.erosion_level(), 0);
    }

    /// Гребни и долины считаются по формуле с вики.
    #[test]
    fn peaks_and_valleys_follow_the_formula() {
        let climate = |weirdness| Climate {
            continent: 0.0,
            erosion: 0.0,
            weirdness,
            temperature: 0.0,
            humidity: 0.0,
        };

        // При странности 0 значение -1: это дно долины.
        assert!((climate(0.0).peaks_valleys() + 1.0).abs() < 1e-9);
        // При 2/3 — единица: это гребень.
        assert!((climate(2.0 / 3.0).peaks_valleys() - 1.0).abs() < 1e-9);
        // Формула симметрична: знак странности не важен.
        assert_eq!(climate(0.5).peaks_valleys(), climate(-0.5).peaks_valleys());
    }

    /// Низины залиты водой до уровня моря, и ни каплей выше.
    #[test]
    fn the_sea_fills_the_lowlands() {
        let terrain = Terrain::smooth(77);
        let water = named("water");
        let ice = named("ice");

        let mut seen_water = false;

        for step in 0..3000 {
            let x = (step * 61) % 3000 - 1500;
            let z = (step * 29) % 3000 - 1500;
            let column = terrain.column_at(x, z);

            if column.height < SEA {
                let top = terrain.block_at(&column, x, SEA, z);

                assert!(top == water || top == ice, "низина не залита: {}", top);
                assert_eq!(terrain.block_at(&column, x, SEA + 1, z), AIR);
                seen_water = true;
            }
        }

        assert!(seen_water, "во всём мире не нашлось воды");
    }

    /// Под поверхностью камень, а глубже нуля — глубинный сланец.
    #[test]
    fn stone_below_and_deepslate_deeper() {
        let terrain = Terrain::smooth(8);
        let column = terrain.column_at(500, 500);

        assert_eq!(terrain.block_at(&column, 500, column.height - 12, 500), named("stone"));
        assert_eq!(terrain.block_at(&column, 500, -20, 500), named("deepslate"));
    }

    /// Дно мира сплошное, а над ним бедрок с прорехами.
    #[test]
    fn the_bottom_is_solid_bedrock() {
        let terrain = Terrain::smooth(5);
        let bedrock = named("bedrock");

        for x in 0..40 {
            let column = terrain.column_at(x, x);

            assert_eq!(terrain.block_at(&column, x, BOTTOM, x), bedrock);
            assert_ne!(terrain.block_at(&column, x, BOTTOM + 5, x), bedrock);
        }
    }

    /// Биомы встречаются разные, и у моря он морской.
    #[test]
    fn the_world_has_different_biomes() {
        let terrain = Terrain::smooth(2024);
        let mut seen: Vec<Biome> = Vec::new();

        for step in 0..20000 {
            let x = (step * 43) % 12000 - 6000;
            let z = (step * 71) % 12000 - 6000;
            let column = terrain.column_at(x, z);

            if !seen.contains(&column.biome) {
                seen.push(column.biome);
            }
        }

        assert!(seen.len() >= 8, "биомов слишком мало: {:?}", seen);
        assert!(seen.iter().any(|biome| biome.is_ocean()), "нет ни одного моря");
    }

    /// В списке ALL нет пропусков: любой биом, который может выбрать
    /// генератор, имеет номер. Пропущенный уходил бы клиенту чужим биомом.
    #[test]
    fn no_biome_is_missing_from_the_list() {
        let terrain = Terrain::smooth(31337);

        for step in 0..20000 {
            let x = (step * 43) % 12000 - 6000;
            let z = (step * 71) % 12000 - 6000;

            // Паникует, если биома нет в списке.
            terrain.column_at(x, z).biome.number();
        }

        // И прямая проверка каждого вида, какой умеет выбирать генератор.
        for biome in [
            Biome::Badlands,
            Biome::ErodedBadlands,
            Biome::WoodedBadlands,
            Biome::PaleGarden,
            Biome::MushroomFields,
            Biome::WindsweptSavanna,
        ] {
            biome.number();
        }
    }

    /// Гнёзда повторяются от семени, лежат в своём промежутке высот (с поправкой
    /// на размер гнезда) и попадают только в свой чанк.
    #[test]
    fn ore_blobs_stay_where_the_wiki_puts_them() {
        let terrain = Terrain::smooth(42);
        let again = Terrain::smooth(42);

        for (chunk_x, chunk_z) in [(0, 0), (-3, 5), (12, -7)] {
            let found = terrain.ore_blocks_in(chunk_x, chunk_z, i32::MAX);

            assert!(!found.is_empty(), "в чанке нет ни одного гнезда");

            let repeat = again.ore_blocks_in(chunk_x, chunk_z, i32::MAX);
            assert_eq!(found.len(), repeat.len(), "гнёзда не повторяются от семени");

            for (x, y, z, placement) in found {
                assert_eq!(
                    (x.div_euclid(16), z.div_euclid(16)),
                    (chunk_x, chunk_z),
                    "блок вне чанка"
                );

                let reach = blob_reach(placement.size);

                assert!(
                    y >= placement.low.max(BOTTOM) - reach && y <= placement.high + reach,
                    "{} на высоте {} вне {}…{}",
                    placement.block,
                    y,
                    placement.low,
                    placement.high
                );
            }
        }
    }

    #[test]
    fn preview_emerald_attempts_are_mostly_empty_or_single() {
        let start = (0, 0, 0);
        let mut counts = [0; 5];
        for seed in 0..10_000 {
            let mut random = Random::new(seed);
            let count = emerald_count(&mut random);
            assert_eq!(count, emerald_count(&mut Random::new(seed)));
            counts[count as usize] += 1;

            if count > 1 {
                let vein = grow_blob(&mut random, start, count, blob_reach(3));
                assert_eq!(vein.len(), count as usize);
            }

            // Размер 3 в старом профиле по-прежнему даёт один или два блока.
            assert!((1..=2).contains(&blob(seed as u64, start, 3, false).len()));
        }
        let total: usize = counts.iter().enumerate().map(|(size, count)| size * count).sum();
        assert!((4300..=4800).contains(&total), "{counts:?}");
        assert!(counts[0] > counts[1] && counts[1] > 8 * counts[2], "{counts:?}");
        assert!(counts[3] > 0 && counts[4] > 0, "{counts:?}");
    }

    /// Гнездо не больше наибольшего по таблице вики и не меньше половины.
    #[test]
    fn a_blob_keeps_to_its_size() {
        for size in [3, 4, 8, 9, 17, 33, 64] {
            let most = blob_blocks(size) as usize;

            for seed in 0..20 {
                let blocks = blob(seed, (0, 0, 0), size, false);

                assert!(
                    blocks.len() <= most,
                    "размер {}: {} блоков",
                    size,
                    blocks.len()
                );
                let least = if size <= 9 { most * 3 / 10 } else { most / 2 };
                assert!(
                    blocks.len() >= least.max(1),
                    "размер {}: всего {} блоков",
                    size,
                    blocks.len()
                );

                let mut sorted = blocks.clone();
                sorted.sort_unstable();
                sorted.dedup();
                assert_eq!(sorted.len(), blocks.len(), "блок положен дважды");
            }
        }
    }

    /// У каждого биома свой номер, и имена не повторяются.
    #[test]
    fn every_biome_has_its_own_number() {
        for (i, biome) in Biome::ALL.iter().enumerate() {
            assert_eq!(biome.number(), i as i32);
        }

        // Незер — после своих: номер «осеннего леса» не сдвинулся.
        assert_eq!(autumn_forest_number() as usize, Biome::ALL.len());
        for (i, biome) in Biome::NETHER.iter().enumerate() {
            assert_eq!(biome.number() as usize, Biome::ALL.len() + CUSTOM_BIOMES.len() + i);
        }
        for (i, biome) in Biome::END.iter().enumerate() {
            assert_eq!(biome.number() as usize, Biome::ALL.len() + CUSTOM_BIOMES.len() + Biome::NETHER.len() + i);
        }
        // Биомы 26.3 — после Энда: прежние номера не сдвинулись.
        for (i, biome) in Biome::PREVIEW.iter().enumerate() {
            assert_eq!(biome.number() as usize, Biome::ALL.len() + CUSTOM_BIOMES.len() + Biome::NETHER.len() + Biome::END.len() + i);
        }
        assert_eq!(Biome::EndBarrens.number() as usize + 1, Biome::DappledForest.number() as usize);
        assert_eq!(Biome::SulfurCaves.number() as usize + 1, biome_registry_size_preview());
        assert_eq!(Biome::EndBarrens.number() as usize + 1, biome_registry_size());

        let mut names: Vec<&str> = Biome::ALL.iter().chain(&Biome::NETHER).chain(&Biome::END).map(|biome| biome.name()).collect();
        let count = names.len();

        names.sort_unstable();
        names.dedup();

        assert_eq!(names.len(), count, "имена биомов повторяются");
    }
}

#[cfg(all(test, not(seedmap_core)))]
mod survey {
    use super::*;
    use std::collections::HashMap;

    /// Разведка: печатает, из чего складывается мир — доли биомов и разброс
    /// высот. Не проверка, а инструмент настройки; запускается вручную:
    /// `cargo test survey -- --ignored --nocapture`.
    /// Резкость рельефа, как её меряет робот у оригинала: сколько соседних
    /// столбцов отличаются больше чем на 3 и на 6 блоков. Три тех же места.
    /// `cargo test roughness -- --ignored --nocapture`.
    /// Рельеф по полосам высоты — ступеньки между соседями и нависания,
    /// как их меряет робот у оригинала (tools/research/terrain-measured.md):
    /// `cargo test --release relief_bands -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn relief_bands() {
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);

        // Места — те же биомы, что робот нашёл у оригинала через /locate
        // (tools/research/terrain-measured.md): для каждого — ближайшая
        // к началу мира точка этого биома. Шаг обхода не кратен масштабам
        // шумов: в узлах решётки шум Перлина равен нулю.
        let wanted = [
            Biome::Plains,
            Biome::SunflowerPlains,
            Biome::Meadow,
            Biome::WindsweptHills,
            Biome::WindsweptGravellyHills,
            Biome::JaggedPeaks,
            Biome::FrozenPeaks,
            Biome::StonyPeaks,
            Biome::Badlands,
            Biome::SavannaPlateau,
        ];
        let mut spots: Vec<(i32, i32)> = Vec::new();

        for x in (-8000..=8000).step_by(97) {
            for z in (-8000..=8000).step_by(89) {
                spots.push((x, z));
            }
        }

        spots.sort_unstable_by_key(|&(x, z)| (x as i64).pow(2) + (z as i64).pow(2));

        let mut places = Vec::new();

        for biome in wanted {
            match spots.iter().find(|&&(x, z)| terrain.column_at(x, z).biome == biome) {
                Some(&(x, z)) => places.push((x, z)),
                None => println!("{:?}: не нашлось в пределах 8000", biome),
            }
        }

        let band = |height: i32| match height {
            ..70 => 0,
            70..100 => 1,
            100..140 => 2,
            _ => 3,
        };
        let (mut pairs, mut over3, mut over6, mut most) =
            ([0u64; 4], [0u64; 4], [0u64; 4], [0i32; 4]);
        let (mut columns, mut overhangs, mut rock) = ([0u64; 4], [0u64; 4], [0u64; 4]);
        let mut highest = 0;

        for (cx, cz) in places {
            let climate = terrain.climate_at(cx, cz);
            let relief = terrain.relief_at(&climate, cx, cz);

            println!(
                "место {:?} у {} {}: C {:.2} E {:.2} PV {:.2} → поверхность {:.0}, раскачка {:.0}",
                terrain.column_at(cx, cz).biome,
                cx,
                cz,
                climate.continent,
                climate.erosion,
                climate.peaks_valleys(),
                relief.surface,
                relief.wobble
            );
            const SIZE: i32 = 112;
            let (x0, z0) = (cx - SIZE / 2, cz - SIZE / 2);
            let grid = terrain.relief_grid(x0, z0, x0 + SIZE - 1, z0 + SIZE - 1);
            let caves = terrain.cave_grid(x0, z0, x0 + SIZE - 1, z0 + SIZE - 1, 320);
            let mut heights = vec![0; (SIZE * SIZE) as usize];

            for dx in 0..SIZE {
                for dz in 0..SIZE {
                    let (x, z) = (x0 + dx, z0 + dz);
                    let top = grid.top(x, z);

                    heights[(dx * SIZE + dz) as usize] = top;
                    highest = highest.max(top);

                    // Под верхним камнем — пустота, а под ней снова камень,
                    // в пределах 30 блоков.
                    let open = |y: i32| {
                        !grid.solid(x, y, z)
                            || (top - y > CAVE_ROOF
                                && caves.hollow(x, y, z, top - y)
                                && terrain.aquifer_at(x, y, z) == Fluid::Air)
                    };
                    let gap = (top - 30..top).rev().position(open);
                    let hangs =
                        gap.is_some_and(|gap| (top - 30..top - 1 - gap as i32).any(|y| !open(y)));
                    let bare = (top - 30..top).rev().position(|y| !grid.solid(x, y, z));
                    let rock_hangs = bare.is_some_and(|gap| {
                        (top - 30..top - 1 - gap as i32).any(|y| grid.solid(x, y, z))
                    });

                    rock[band(top)] += u64::from(rock_hangs);

                    columns[band(top)] += 1;
                    overhangs[band(top)] += u64::from(hangs);
                }
            }

            let mut sorted = heights.clone();
            sorted.sort_unstable();
            let at = |part: f64| sorted[((sorted.len() - 1) as f64 * part) as usize];

            println!("    высоты p5/p25/p50/p75/p95/макс: {} / {} / {} / {} / {} / {}", at(0.05), at(0.25), at(0.5), at(0.75), at(0.95), at(1.0));
            let (mut place_pairs, mut place_over3) = (0u64, 0u64);

            for dx in 0..SIZE {
                for dz in 0..SIZE {
                    let here = heights[(dx * SIZE + dz) as usize];

                    for (nx, nz) in [(dx + 1, dz), (dx, dz + 1)] {
                        if nx >= SIZE || nz >= SIZE {
                            continue;
                        }

                        let there = heights[(nx * SIZE + nz) as usize];
                        let (step, index) = ((here - there).abs(), band(here.min(there)));

                        pairs[index] += 1;
                        place_pairs += 1;
                        place_over3 += u64::from(step > 3);
                        over3[index] += u64::from(step > 3);
                        over6[index] += u64::from(step > 6);
                        most[index] = most[index].max(step);
                    }
                }
            }

            println!("    ступенек >3 на месте: {:.2}%", 100.0 * place_over3 as f64 / place_pairs.max(1) as f64);
        }

        for (index, name) in ["ниже 70", "70-99", "100-139", "140+"].iter().enumerate() {
            let share = |count: u64, of: u64| 100.0 * count as f64 / of.max(1) as f64;

            println!(
                "{}: ступенек >3 {:.2}%, >6 {:.2}%, самая большая {}; нависаний {:.1}% (без пещер {:.1}%) из {} столбцов",
                name,
                share(over3[index], pairs[index]),
                share(over6[index], pairs[index]),
                most[index],
                share(overhangs[index], columns[index]),
                share(rock[index], columns[index]),
                columns[index]
            );
        }

        println!("самая высокая точка {}", highest);
        println!(
            "оригинал: ниже 70: 0.79% / 0.45% / 66, нависаний 8.8%; 70-99: 2.65% / 1.35% / 39, 13.2%;"
        );
        println!(
            "          100-139: 1.52% / 0.38% / 23, 18.1%; 140+: 1.01% / 0.32% / 15, 22.1%; самая высокая 182"
        );
    }

    /// Рельеф по биомам, как во втором замере оригинала
    /// (tools/research/terrain-measured-2.md): у каждого биома до трёх мест
    /// не ближе 1000 блоков друг к другу, высоты и ступеньки — по всем
    /// местам биома вместе:
    /// `cargo test --release relief_biomes -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn relief_biomes() {
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);
        let wanted = [
            Biome::Plains,
            Biome::SunflowerPlains,
            Biome::Meadow,
            Biome::WindsweptHills,
            Biome::WindsweptGravellyHills,
            Biome::JaggedPeaks,
            Biome::FrozenPeaks,
            Biome::StonyPeaks,
            Biome::Badlands,
            Biome::SavannaPlateau,
            Biome::SnowySlopes,
            Biome::Grove,
            Biome::StonyShore,
            Biome::Beach,
            Biome::River,
            Biome::OldGrowthSpruceTaiga,
            Biome::DarkForest,
            Biome::Desert,
            Biome::Savanna,
        ];
        let mut spots: Vec<(i32, i32)> = Vec::new();

        for x in (-9000..=9000).step_by(97) {
            for z in (-9000..=9000).step_by(89) {
                spots.push((x, z));
            }
        }

        spots.sort_unstable_by_key(|&(x, z)| (x as i64).pow(2) + (z as i64).pow(2));

        let columns: Vec<Column> = spots.iter().map(|&(x, z)| terrain.column_at(x, z)).collect();
        let biomes: Vec<Biome> = columns.iter().map(|column| column.biome).collect();

        // Высоты биома по всему грубому обходу — не зависят от того, какие
        // три места попали в замер.
        for biome in wanted {
            let mut heights: Vec<i32> = columns.iter().filter(|c| c.biome == biome).map(|c| c.height).collect();

            if heights.is_empty() {
                continue;
            }

            heights.sort_unstable();
            let at = |part: f64| heights[((heights.len() - 1) as f64 * part) as usize];

            println!(
                "обход {:?}: {} точек ({:.2}%), p25 / p50 / p75 = {} / {} / {}",
                biome,
                heights.len(),
                100.0 * heights.len() as f64 / columns.len() as f64,
                at(0.25),
                at(0.5),
                at(0.75)
            );
        }

        println!("биом | мест | p5 / p25 / p50 / p75 / p95 / макс | ступенек >3 / >6");

        for biome in wanted {
            let mut places: Vec<(i32, i32)> = Vec::new();

            for (index, &spot) in spots.iter().enumerate() {
                let far = places.iter().all(|&(x, z)| ((x - spot.0) as i64).pow(2) + ((z - spot.1) as i64).pow(2) >= 1_000_000);

                if biomes[index] == biome && far {
                    places.push(spot);

                    if places.len() == 3 {
                        break;
                    }
                }
            }

            let (mut all, mut pairs, mut over3, mut over6) = (Vec::new(), 0u64, 0u64, 0u64);

            for &(cx, cz) in &places {
                const SIZE: i32 = 112;
                let (x0, z0) = (cx - SIZE / 2, cz - SIZE / 2);
                let grid = terrain.relief_grid(x0, z0, x0 + SIZE - 1, z0 + SIZE - 1);
                let top = |dx: i32, dz: i32| grid.top(x0 + dx, z0 + dz);

                for dx in 0..SIZE {
                    for dz in 0..SIZE {
                        let here = top(dx, dz);

                        all.push(here);

                        for (nx, nz) in [(dx + 1, dz), (dx, dz + 1)] {
                            if nx < SIZE && nz < SIZE {
                                let step = (here - top(nx, nz)).abs();

                                pairs += 1;
                                over3 += u64::from(step > 3);
                                over6 += u64::from(step > 6);
                            }
                        }
                    }
                }
            }

            if all.is_empty() {
                println!("{:?} | 0", biome);
                continue;
            }

            all.sort_unstable();
            let at = |part: f64| all[((all.len() - 1) as f64 * part) as usize];

            println!(
                "{:?} | {} | {} / {} / {} / {} / {} / {} | {:.2}% / {:.2}%",
                biome,
                places.len(),
                at(0.05),
                at(0.25),
                at(0.5),
                at(0.75),
                at(0.95),
                at(1.0),
                100.0 * over3 as f64 / pairs as f64,
                100.0 * over6 as f64 / pairs as f64
            );
        }
    }

    /// Сколько пустот на разной глубине — сравнить с замером оригинала:
    /// `cargo test --release cave_bands -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cave_bands() {
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);
        let bands = [
            ("ниже -54", -59, -55),
            ("-54..-40", -54, -40),
            ("-39..-10", -39, -10),
            ("выше -10", -9, 61),
        ];
        let mut hollow = [0u64; 4];
        let (mut water, mut lava) = ([0u64; 4], [0u64; 4]);

        for (cx, cz) in [(0, 0), (2000, 2000), (-2400, 1600)] {
            let caves = terrain.cave_grid(cx - 104, cz - 104, cx + 103, cz + 103, SEA);

            for x in cx - 104..cx + 104 {
                for z in cz - 104..cz + 104 {
                    let column = terrain.column_at(x, z);

                    for (index, (_, from, to)) in bands.iter().enumerate() {
                        for y in *from..=(*to).min(column.height - CAVE_ROOF - 1) {
                            if caves.hollow(x, y, z, column.height - y) {
                                match terrain.aquifer_at(x, y, z) {
                                    Fluid::Water => water[index] += 1,
                                    Fluid::Lava => lava[index] += 1,
                                    Fluid::Air => {}
                                    Fluid::Barrier => continue,
                                }

                                hollow[index] += 1;
                            }
                        }
                    }
                }
            }
        }

        for (index, (name, _, _)) in bands.iter().enumerate() {
            println!(
                "{}: {} (вода {}, лава {})",
                name, hollow[index], water[index], lava[index]
            );
        }

        println!(
            "оригинал: ниже -54: 10125 (лава 10121); -54..-40: 188709 (вода 5458, лава 496); -39..-10: 462929 (вода 18957, лава 9510); выше -10: 889944 (вода 216685, лава 657)"
        );
    }

    #[test]
    #[ignore]
    fn roughness() {
        for style in [Style::Vanilla, Style::Smooth] {
            let terrain = Terrain::new(100_554_032_945_340, style);
            let (mut pairs, mut over3, mut over6, mut most) = (0u64, 0u64, 0u64, 0);
            let mut islets = 0u64;
            let mut heights = Vec::new();

            for (cx, cz) in [(0, 0), (2000, 2000), (-2400, 1600)] {
                let size = 208;
                let mut row: Vec<Vec<i32>> = Vec::new();

                for dx in 0..size {
                    let mut line = Vec::new();

                    for dz in 0..size {
                        let height = terrain.column_at(cx - 104 + dx, cz - 104 + dz).height;

                        line.push(height);
                        heights.push(height);
                    }

                    row.push(line);
                }

                // Одинокий клочок суши среди воды: сам над морем, все четыре
                // соседа под ним.
                for dx in 1..size as usize - 1 {
                    for dz in 1..size as usize - 1 {
                        let dry = |x: usize, z: usize| row[x][z] >= SEA;

                        islets += u64::from(
                            dry(dx, dz)
                                && !dry(dx - 1, dz)
                                && !dry(dx + 1, dz)
                                && !dry(dx, dz - 1)
                                && !dry(dx, dz + 1),
                        );
                    }
                }

                for dx in 0..size as usize {
                    for dz in 0..size as usize {
                        for (nx, nz) in [(dx + 1, dz), (dx, dz + 1)] {
                            if nx >= size as usize || nz >= size as usize {
                                continue;
                            }

                            let step = (row[dx][dz] - row[nx][nz]).abs();

                            pairs += 1;
                            over3 += u64::from(step > 3);
                            over6 += u64::from(step > 6);
                            most = most.max(step);
                        }
                    }
                }
            }

            heights.sort_unstable();
            let at = |part: f64| heights[((heights.len() - 1) as f64 * part) as usize];

            println!(
                "{:?}: высоты {} / {} / {} / {} / {}; ступенек >3: {:.2}%, >6: {:.2}%, самая большая {}; одиноких клочков {}",
                style,
                at(0.0),
                at(0.25),
                at(0.5),
                at(0.75),
                at(1.0),
                100.0 * over3 as f64 / pairs as f64,
                100.0 * over6 as f64 / pairs as f64,
                most,
                islets
            );
        }

        println!(
            "оригинал: высоты 9 / 61 / 65 / 71 / 132; ступенек >3: 1.73%, >6: 0.56%, самая большая 39"
        );
    }

    #[test]
    #[ignore]
    fn what_the_world_is_made_of() {
        let terrain = Terrain::smooth(100_554_032_945_340);

        let mut biomes: HashMap<&str, u32> = HashMap::new();
        let mut heights: Vec<i32> = Vec::new();
        let mut under_water = 0;
        let mut total = 0;

        // Шаг в четыре блока: как ячейка биома в пакете чанка.
        for x in (-4000..4000).step_by(16) {
            for z in (-4000..4000).step_by(16) {
                let column = terrain.column_at(x, z);

                *biomes.entry(column.biome.name()).or_default() += 1;
                heights.push(column.height);

                if column.height < SEA {
                    under_water += 1;
                }

                total += 1;
            }
        }

        heights.sort_unstable();

        println!("мест просмотрено: {}", total);
        println!("под водой: {:.1}%", 100.0 * under_water as f64 / total as f64);
        println!(
            "высоты: нижняя {}, четверть {}, середина {}, три четверти {}, верхняя {}",
            heights[0],
            heights[heights.len() / 4],
            heights[heights.len() / 2],
            heights[heights.len() * 3 / 4],
            heights[heights.len() - 1]
        );

        // Руду и пустоты считает разведка мира (`world::speed::underground`):
        // руда кладётся проходом по чанку, и видна только в сложенном чанке.

        let mut sorted: Vec<(&str, u32)> = biomes.into_iter().collect();
        sorted.sort_by_key(|(_, count)| std::cmp::Reverse(*count));

        println!("биомы:");
        for (name, count) in sorted {
            println!("  {:>6.2}%  {}", 100.0 * count as f64 / total as f64, name);
        }
    }

    /// Островки снега: сколько на карте отдельных пятен биомов, где снег
    /// лежит на уровне моря, и каких они размеров (в клетках 4×4).
    ///
    /// `cargo test --release snow_islands -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn snow_islands() {
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);
        let side = 1024usize;
        let snowy: Vec<bool> = (0..side * side)
            .map(|index| {
                let (x, z) = ((index % side) as i32 * 4 - 2046, (index / side) as i32 * 4 - 2046);

                terrain.cell_biome(&terrain.climate_at(x, z), x, z).snows_at(SEA + 1)
            })
            .collect();

        let mut seen = vec![false; side * side];
        let mut sizes = Vec::new();
        let mut small = std::collections::BTreeMap::<&str, usize>::new();

        for start in 0..side * side {
            if !snowy[start] || seen[start] {
                continue;
            }

            let (mut stack, mut size, mut cells) = (vec![start], 0, Vec::new());
            seen[start] = true;

            while let Some(at) = stack.pop() {
                size += 1;
                cells.push(at);
                let (x, z) = (at % side, at / side);

                for (dx, dz) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, nz) = (x as i32 + dx, z as i32 + dz);

                    if nx < 0 || nz < 0 || nx >= side as i32 || nz >= side as i32 {
                        continue;
                    }

                    let next = nz as usize * side + nx as usize;

                    if snowy[next] && !seen[next] {
                        seen[next] = true;
                        stack.push(next);
                    }
                }
            }

            let mut heights: Vec<f64> = cells
                .iter()
                .map(|at| {
                    let (x, z) = ((at % side) as i32 * 4 - 2046, (at / side) as i32 * 4 - 2046);
                    terrain.relief_at(&terrain.climate_at(x, z), x, z).surface
                })
                .collect();
            heights.sort_by(f64::total_cmp);

            if size < 256 {
                let (x, z) = ((cells[0] % side) as i32 * 4 - 2046, (cells[0] / side) as i32 * 4 - 2046);
                let climate = terrain.climate_at(x, z);
                println!(
                    "  пятно {:>3} клеток у {:>5} {:>5}: {:<13} высота {:.0}..{:.0}, T{}",
                    size,
                    x,
                    z,
                    terrain.cell_biome(&climate, x, z).name(),
                    heights[0],
                    heights[heights.len() - 1],
                    climate.temperature_level()
                );
            }

            if size < 64 {
                for at in cells {
                    let (x, z) = ((at % side) as i32 * 4 - 2046, (at / side) as i32 * 4 - 2046);
                    *small.entry(terrain.cell_biome(&terrain.climate_at(x, z), x, z).name()).or_default() += 1;
                }
            }

            sizes.push(size);
        }

        println!("в пятнах меньше 64 клеток: {small:?}");
        let share = snowy.iter().filter(|snow| **snow).count() as f64 / snowy.len() as f64;
        println!("снег на {:.1}% клеток, пятен {}", 100.0 * share, sizes.len());

        for (low, high) in [(1, 4), (4, 16), (16, 64), (64, 256), (256, 1024), (1024, usize::MAX)] {
            let count = sizes.iter().filter(|size| (low..high).contains(*size)).count();
            println!("  {:>5}..{:<6} клеток: {}", low, if high == usize::MAX { "∞".into() } else { high.to_string() }, count);
        }
    }

    /// Ширина рек: длины отрезков биома реки и воды в нём вдоль строк
    /// через каждые 64 блока. Сверять с `tools/research/underwater-vanilla.md`.
    ///
    /// `cargo test --release river_widths -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn river_widths() {
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);
        let (mut biome_runs, mut water_runs, mut depths) = (Vec::new(), Vec::new(), Vec::new());
        // Высота берега над морем на расстоянии 1..16 от воды реки.
        let mut bank = [(0i64, 0i64); 65];

        for along_x in [true, false] {
            for row in 0..48 {
                let fixed = row * 64 - 1536;
                let line: Vec<Column> = (-2048..2048)
                    .map(|step| if along_x { terrain.column_at(step, fixed) } else { terrain.column_at(fixed, step) })
                    .collect();
                let wet: Vec<bool> = line
                    .iter()
                    .map(|column| matches!(column.biome, Biome::River | Biome::FrozenRiver) && column.height < SEA)
                    .collect();
                let (mut biome_run, mut water_run) = (0, 0);

                for (at, column) in line.iter().enumerate() {
                    if matches!(column.biome, Biome::River | Biome::FrozenRiver) {
                        biome_run += 1;
                    } else if biome_run > 0 {
                        biome_runs.push(biome_run);
                        biome_run = 0;
                    }

                    if wet[at] {
                        water_run += 1;
                        depths.push(SEA + 1 - column.height);
                    } else if water_run > 0 {
                        water_runs.push(water_run);
                        water_run = 0;
                    }

                    if !wet[at] && column.height > SEA {
                        let near = (1..=64).find(|far| {
                            (at >= *far && wet[at - far]) || (at + far < wet.len() && wet[at + far])
                        });

                        if let Some(far) = near {
                            bank[far].0 += (column.height - SEA - 1) as i64;
                            bank[far].1 += 1;
                        }
                    }
                }
            }
        }

        for (name, runs) in [("биом реки", &mut biome_runs), ("вода в реке", &mut water_runs), ("глубина", &mut depths)] {
            runs.sort();
            let at = |part: f64| runs[((runs.len() - 1) as f64 * part) as usize];
            println!(
                "{name}: {} шт., 10% {}, медиана {}, 90% {}, наиб. {}",
                runs.len(),
                at(0.1),
                at(0.5),
                at(0.9),
                runs[runs.len() - 1]
            );
        }

        let profile: Vec<String> = [1, 2, 4, 8, 16, 24, 32, 48, 64]
            .into_iter()
            .map(|far| format!("{:.1}", bank[far].0 as f64 / bank[far].1.max(1) as f64))
            .collect();
        let mut land: Vec<i32> = (0..64 * 64)
            .map(|index| terrain.column_at((index % 64) * 64 - 2048 + 7, (index / 64) * 64 - 2048 + 7).height)
            .filter(|height| *height > SEA)
            .collect();
        land.sort();
        let at = |part: f64| land[((land.len() - 1) as f64 * part) as usize];
        println!("суша: 10% {}, 25% {}, медиана {}, 75% {}, 90% {}", at(0.1), at(0.25), at(0.5), at(0.75), at(0.9));
        println!("берег над морем, 1,2,4,8,16,24,32,48,64 блока от воды: {}", profile.join(" "));
    }

    /// Соседство биомов: доли, пятна и границы — в том же виде, что
    /// `tools/measure/biome_census.py` у мира оригинала. Сравнение:
    /// `tools/measure/biome_compare.py`.
    ///
    /// `cargo test --release biome_neighbours -- --ignored --nocapture | grep -P '^(share|patch|pair)\t'`.
    #[test]
    #[ignore]
    fn biome_neighbours() {
        use std::collections::HashMap;

        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);
        // Квадраты 1024×1024 с центрами через 8192 блока — там же, где их
        // сгенерировал у оригинала `tools/measure/pregen.py`; в центре — 2048×2048.
        let mut places = Vec::new();

        for (center_x, center_z) in (-1..=1).flat_map(|i| (-1..=1).map(move |j| (i * 8192, j * 8192))) {
            let half = if (center_x, center_z) == (0, 0) { 1024 } else { 512 };

            for x in (center_x - half..center_x + half).step_by(4) {
                for z in (center_z - half..center_z + half).step_by(4) {
                    places.push((x + 2, z + 2));
                }
            }
        }

        let columns: Vec<(i32, i32, &'static str, i32)> = places
            .iter()
            .map(|&(x, z)| {
                let column = terrain.column_at(x, z);

                (x >> 2, z >> 2, terrain.cell_biome(&terrain.climate_at(x, z), x, z).name(), column.height)
            })
            .collect();
        let mut heights: HashMap<&str, Vec<i32>> = HashMap::new();

        for (_, _, name, height) in &columns {
            heights.entry(name).or_default().push(*height);
        }

        let mut names: Vec<_> = heights.keys().copied().collect();
        names.sort();

        for name in names {
            let values = heights.get_mut(name).unwrap();
            values.sort();
            let at = |part: f64| values[((values.len() - 1) as f64 * part) as usize];
            println!("height\t{}\t{}\t{}\t{}\t{}\t{}", name, at(0.05), at(0.25), at(0.5), at(0.75), at(0.95));
        }

        let grid: HashMap<(i32, i32), &'static str> = columns.iter().map(|(x, z, name, _)| ((*x, *z), *name)).collect();

        let mut share: HashMap<&str, usize> = HashMap::new();

        for name in grid.values() {
            *share.entry(name).or_default() += 1;
        }

        let mut shares: Vec<_> = share.iter().collect();
        shares.sort_by(|a, b| b.1.cmp(a.1));

        for (name, count) in shares {
            println!("share\t{}\t{:.4}", name, *count as f64 / grid.len() as f64);
        }

        let mut seen = std::collections::HashSet::new();
        let mut patches: HashMap<&str, Vec<usize>> = HashMap::new();

        for (&start, &name) in &grid {
            if !seen.insert(start) {
                continue;
            }

            let (mut stack, mut size) = (vec![start], 0);

            while let Some((x, z)) = stack.pop() {
                size += 1;

                for near in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
                    if grid.get(&near) == Some(&name) && seen.insert(near) {
                        stack.push(near);
                    }
                }
            }

            patches.entry(name).or_default().push(size);
        }

        let mut names: Vec<_> = patches.keys().copied().collect();
        names.sort();

        for name in names {
            let sizes = patches.get_mut(name).unwrap();
            sizes.sort();
            let small = sizes.iter().filter(|size| **size <= 3).count();
            println!(
                "patch\t{}\t{}\t{}\t{}\t{}\t{:.3}",
                name,
                sizes.len(),
                sizes[sizes.len() / 2],
                sizes[(sizes.len() - 1) * 9 / 10],
                sizes[sizes.len() - 1],
                small as f64 / sizes.len() as f64
            );
        }

        let mut pairs: HashMap<&str, HashMap<&str, usize>> = HashMap::new();

        for (&(x, z), &name) in &grid {
            for near in [(x + 1, z), (x, z + 1)] {
                if let Some(&other) = grid.get(&near)
                    && other != name
                {
                    *pairs.entry(name).or_default().entry(other).or_default() += 1;
                    *pairs.entry(other).or_default().entry(name).or_default() += 1;
                }
            }
        }

        for (name, others) in &pairs {
            let edges: usize = others.values().sum();

            for (other, count) in others {
                println!("pair\t{}\t{}\t{:.4}", name, other, *count as f64 / edges as f64);
            }
        }
    }

    /// Какая доля болот и мангров залита водой. У оригинала (перепись
    /// сохранённого мира): болото 52%, мангры 29%.
    /// `cargo test --release wet_share -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn wet_share() {
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);
        let mut counts = std::collections::HashMap::<&str, (u32, u32)>::new();

        for index in 0..1024 * 1024 {
            let (x, z) = ((index % 1024) * 8 - 4096, (index / 1024) * 8 - 4096);
            let column = terrain.column_at(x, z);

            if matches!(column.biome, Biome::Swamp | Biome::MangroveSwamp) {
                let entry = counts.entry(column.biome.name()).or_default();
                entry.0 += 1;
                entry.1 += (column.height < SEA) as u32;
            }
        }

        for (name, (all, wet)) in counts {
            println!("{name}: столбцов {all}, под водой {:.0}%", 100.0 * wet as f64 / all as f64);
        }
    }

    /// Откуда вода в клетках суши: рядом с рекой, с морем или сама по
    /// себе (озёра), и какой она глубины.
    /// `cargo test --release land_water -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn land_water() {
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);
        let mut groups: std::collections::BTreeMap<&str, Vec<i32>> = Default::default();

        for index in 0..512 * 512 {
            let (x, z) = ((index % 512) * 8 - 2048, (index / 512) * 8 - 2048);
            let column = terrain.column_at(x, z);

            if column.height >= SEA || column.biome.is_ocean() || matches!(column.biome, Biome::River | Biome::FrozenRiver | Biome::Beach | Biome::SnowyBeach | Biome::StonyShore | Biome::Swamp | Biome::MangroveSwamp) {
                continue;
            }

            let near = |wanted: fn(Biome) -> bool| {
                (-3..=3).any(|dx| (-3..=3).any(|dz| wanted(terrain.column_at(x + dx * 4, z + dz * 4).biome)))
            };
            let group = if near(|b| matches!(b, Biome::River | Biome::FrozenRiver)) {
                "у реки"
            } else if near(|b| b.is_ocean() || matches!(b, Biome::Beach | Biome::SnowyBeach | Biome::StonyShore)) {
                "у моря"
            } else {
                "сама по себе"
            };

            groups.entry(group).or_default().push(SEA + 1 - column.height);
        }

        for (group, mut depths) in groups {
            depths.sort();
            println!("{group}: {} столбцов, глубина медиана {}, 90% {}", depths.len(), depths[depths.len() / 2], depths[depths.len() * 9 / 10]);
        }
    }

    /// Карта биомов вокруг места (буквы — первые буквы названий) и климат
    /// в нём: для разбора того, что пользователь увидел в мире.
    /// `PLACE="x z" SEED=… cargo test --release biome_map -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn biome_map() {
        let seed: i64 = std::env::var("SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(100_554_032_945_340);
        let place = std::env::var("PLACE").unwrap_or_else(|_| "0 0".into());
        let mut parts = place.split_whitespace().map(|v| v.parse::<i32>().unwrap_or(0));
        let (cx, cz) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        let terrain = Terrain::new(seed, Style::Vanilla);
        let mut legend = std::collections::BTreeMap::new();

        for row in -24..=24 {
            let line: String = (-40..=40)
                .map(|col| {
                    let (x, z) = (cx + col * 8, cz + row * 8);
                    let column = terrain.column_at(x, z);
                    let name = column.biome.name();
                    let letter = name.chars().next().unwrap_or('?');
                    let letter = if name.contains("ocean") { '~' } else if name == "river" { '=' } else { letter };
                    legend.insert(letter, name);
                    if (row, col) == (0, 0) { '@' } else { letter }
                })
                .collect();
            println!("{line}");
        }

        let climate = terrain.climate_at(cx, cz);
        let column = terrain.column_at(cx, cz);
        println!("{:?}", legend);
        println!(
            "в {cx} {cz}: {} высота {} T{} H{} E{} PV {:.2} C {:.2} W {:.2} (t {:.2} h {:.2} e {:.2})",
            column.biome.name(),
            column.height,
            climate.temperature_level(),
            climate.humidity_level(),
            climate.erosion_level(),
            climate.peaks_valleys(),
            climate.continent,
            climate.weirdness,
            climate.temperature,
            climate.humidity,
            climate.erosion
        );
    }

    /// Доля обычного леса, ставшая осенней, и сколько отдельных пятен.
    /// `cargo test --release autumn_share -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn autumn_share() {
        AUTUMN_FORESTS.store(true, std::sync::atomic::Ordering::Relaxed);
        let terrain = Terrain::new(100_554_032_945_340, Style::Vanilla);
        let (mut forest, mut autumn) = (0, 0);

        for index in 0..512 * 512 {
            let (x, z) = ((index % 512) * 16 - 4096, (index / 512) * 16 - 4096);

            if terrain.cell_biome(&terrain.climate_at(x, z), x, z) == Biome::Forest {
                forest += 1;
                autumn += terrain.autumn_at(x, z) as u32;
            }
        }

        println!("осенних {:.1}% леса ({} из {})", 100.0 * autumn as f64 / forest as f64, autumn, forest);
    }

    /// Откуда течёт вода в только что сложенных чанках: каждое место
    /// жидкости, рядом с которым пусто (снизу или сбоку), разбирается по
    /// роду — море/река, водоносный слой, лава дна — и по тому, что рядом.
    /// `cargo test --release leaks_at_load -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn leaks_at_load() {
        use crate::fluids;
        use std::collections::BTreeMap;

        let seed = 100_554_032_945_340;
        let path = std::env::temp_dir().join(format!("mc-leaks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let mut world = crate::world::World::open(&path, Some(seed), crate::config::server_properties::WorldKind::Normal)
            .expect("мир открылся");

        for chunk_x in 0..10 {
            for chunk_z in -10..0 {
                world.ensure(chunk_x, chunk_z);
            }
        }

        let terrain = Terrain::new(seed, Style::Vanilla);
        let grid = terrain.relief_grid(0, -160, 159, -1);
        let nearest = |x: i32, y: i32, z: i32| {
            let (cell_x, cell_y, cell_z) = (x.div_euclid(16), y.div_euclid(12), z.div_euclid(16));
            let mut best = (f64::MAX, (0, 0, 0));
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let cell = (cell_x + dx, cell_y + dy, cell_z + dz);
                        let (mx, my, mz) = aquifer_middle(cell);
                        let d = (mx - x as f64).powi(2) + (my - y as f64).powi(2) + (mz - z as f64).powi(2);
                        if d < best.0 {
                            best = (d, cell);
                        }
                    }
                }
            }
            best.1
        };
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();

        for x in 0..160 {
            for z in -160..0 {
                for y in crate::world::MIN_Y..200 {
                    let Some((kind, _)) = fluids::fluid_at(world.get_block(x, y, z)) else {
                        continue;
                    };
                    for (dx, dy, dz) in [(0, -1, 0), (-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)] {
                        let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                        if !(0..160).contains(&nx) || !(-160..0).contains(&nz) {
                            continue;
                        }
                        let there = world.get_block(nx, ny, nz);
                        let open = match fluids::fluid_at(there) {
                            Some((other, _)) => other != kind,
                            None => fluids::can_flow_into(there),
                        };
                        if !open {
                            continue;
                        }
                        let from = if !grid.solid(x, y, z) {
                            "море"
                        } else if y <= LAVA_LEVEL {
                            "лава дна"
                        } else {
                            "водоносный"
                        };
                        let to = if fluids::fluid_at(there).is_some() {
                            "другая жидкость".to_string()
                        } else if !grid.solid(nx, ny, nz) {
                            "воздух над землёй".to_string()
                        } else if terrain.aquifer_at(nx, ny, nz) == Fluid::Air {
                            if from == "водоносный" {
                                let (a, b) = (nearest(x, y, z), nearest(nx, ny, nz));
                                if a == b { "пещера, та же клетка".to_string() } else { "пещера, другая клетка".to_string() }
                            } else {
                                "пещера".to_string()
                            }
                        } else {
                            // Пустота, которую прорезала не пещера: жеода или данж.
                            format!("пустота не пещеры ({:?})", terrain.aquifer_at(nx, ny, nz))
                        };
                        let side = if dy < 0 { "вниз" } else { "вбок" };
                        let border = if nx.div_euclid(16) != x.div_euclid(16) || nz.div_euclid(16) != z.div_euclid(16) {
                            ", через край"
                        } else {
                            ""
                        };
                        *counts.entry(format!("{:?} {} → {} {}{}", kind, from, to, side, border)).or_insert(0) += 1;
                    }
                }
            }
        }

        for (what, count) in counts {
            println!("{:6} {}", count, what);
        }
        println!("до правки перемычек (2026-09-27): 219 мест на внутренние 64 чанка, все — вода или лава клетки у воздуха соседней клетки");
        let _ = std::fs::remove_dir_all(&path);
    }
}
