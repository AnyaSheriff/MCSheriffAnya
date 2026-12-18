// Загрузка server.properties, в старых установках — config/server.properties.
//
// Формат файла — key=value, по одной паре на строку.
// Строки, начинающиеся с '#', и пустые строки считаются комментариями
// и игнорируются (как в оригинальном server.properties).

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use crate::{log_info, log_warn};

/// Настройки сервера, загружаемые из server.properties.
#[derive(Debug, Clone)]
pub struct ServerProperties {
    pub motd: String,
    pub max_players: i32,
    pub server_port: u16,
    pub server_ip: String,
    /// Проверять Java-профиль у sessionserver перед допуском в мир.
    pub online_mode: bool,
    /// Передавать адрес клиента при проверке сессии (вики, server.properties).
    pub prevent_proxy_connections: bool,

    /// Начальный режим для нового игрока; сохранённый режим имеет приоритет.
    pub game_mode: GameMode,

    /// Сколько чанков вокруг себя видит игрок. Считается в каждую сторону:
    /// при десяти игроку уходит квадрат 21×21.
    pub view_distance: i32,

    /// На сколько чанков вокруг игрока мир живёт: течёт вода, работает
    /// редстоун. Дальше него ничего не пересчитывается.
    pub simulation_distance: i32,

    /// Семя мира из настроек. Пусто — мир получит случайное семя, а число
    /// или слово задают его наверняка. У уже сложенного мира своё семя
    /// записано в level.dat, и настройка его не перебивает.
    pub level_seed: Option<i64>,

    /// Тип мира — настройка `level-type`, как у оригинала, плюс наш.
    pub world_kind: WorldKind,

    /// Сложность: 0 — мирная, 1 — лёгкая, 2 — обычная, 3 — сложная.
    /// От неё зависит, зажигает ли молния огонь.
    pub difficulty: u8,

    /// Порог сжатия пакетов, `network-compression-threshold`: пакеты не
    /// короче него идут сжатыми; −1 (или любое отрицательное) — без сжатия.
    pub compression_threshold: i32,

    /// Пауза без игроков через столько секунд; 0 и отрицательные отключают.
    pub pause_when_empty_seconds: i32,
}

/// Обычная сложность: с неё молния зажигает огонь (вики, Lightning).
pub const DIFFICULTY_NORMAL: u8 = 2;

/// Четыре режима Java; недопустимое значение не попадает в bootstrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum GameMode {
    Survival = 0,
    Creative = 1,
    Adventure = 2,
    Spectator = 3,
}

impl GameMode {
    pub(crate) fn java_id(self) -> i32 { self as i32 }

    fn from_property(value: &str) -> Option<Self> {
        // Внешняя проба оригинала26.3: legacy ID0–3 тоже выбирают режим.
        if let Ok(id) = value.parse::<i32>() {
            return match id {
                0 => Some(Self::Survival),
                1 => Some(Self::Creative),
                2 => Some(Self::Adventure),
                3 => Some(Self::Spectator),
                _ => None,
            };
        }
        match value {
            "survival" => Some(Self::Survival),
            "creative" => Some(Self::Creative),
            "adventure" => Some(Self::Adventure),
            "spectator" => Some(Self::Spectator),
            _ => None,
        }
    }
}

/// Сложность из настройки: словом, как у оригинала, или числом.
fn difficulty_of(value: &str) -> Option<u8> {
    match value.trim() {
        "peaceful" | "0" => Some(0),
        "easy" | "1" => Some(1),
        "normal" | "2" => Some(2),
        "hard" | "3" => Some(3),
        _ => None,
    }
}

impl Default for ServerProperties {
    fn default() -> Self {
        ServerProperties {
            motd: "My Rust Server".to_string(),
            max_players: 20,
            server_port: 25565,
            server_ip: "0.0.0.0".into(),
            online_mode: true,
            prevent_proxy_connections: false,
            game_mode: GameMode::Survival,
            // Значения по умолчанию — те же, что у оригинала.
            view_distance: 10,
            simulation_distance: 10,
            level_seed: None,
            world_kind: WorldKind::Normal,
            difficulty: 1,
            compression_threshold: 256,
            pause_when_empty_seconds: 300,
        }
    }
}

/// Загружает настройки из файла по указанному пути.
///
/// Если файл не существует, он создаётся со значениями по умолчанию,
/// после чего эти значения и возвращаются вызывающему коду.
pub fn load_server_properties(path: &str) -> io::Result<ServerProperties> {
    let file_path = Path::new(path);

    if !file_path.try_exists()? {
        create_default_properties(file_path)?;
    }

    let content = fs::read_to_string(file_path)?;
    refresh_notes(file_path, &content);
    let values = parse_properties(&content);
    let defaults = ServerProperties::default();

    let motd = values.get("motd").cloned().unwrap_or(defaults.motd);

    let max_players = values
        .get("max-players")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(defaults.max_players);

    let server_port = values
        .get("server-port")
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(defaults.server_port);

    // Минимум 2 для обеих дальностей подтверждён пакетами Login оригинала
    // 26.3. Прежнюю верхнюю границу 32 сохраняем.
    let view_distance = distance(&values, "view-distance", defaults.view_distance);
    let simulation_distance = distance(
        &values,
        "simulation-distance",
        defaults.simulation_distance,
    );

    let level_seed = values.get("level-seed").and_then(|value| seed_of(value));

    let world_kind = values
        .get("level-type")
        .map(|value| WorldKind::from_setting(value))
        .unwrap_or(WorldKind::Normal);

    Ok(ServerProperties {
        server_ip: values.get("server-ip").filter(|s| !s.is_empty()).cloned().unwrap_or(defaults.server_ip),
        motd,
        max_players,
        server_port,
        online_mode: boolean(&values, "online-mode", defaults.online_mode),
        prevent_proxy_connections: boolean(&values, "prevent-proxy-connections", defaults.prevent_proxy_connections),
        game_mode: values.get("gamemode").and_then(|value| GameMode::from_property(value)).unwrap_or(defaults.game_mode),
        view_distance,
        simulation_distance,
        level_seed,
        world_kind,
        difficulty: values.get("difficulty").and_then(|value| difficulty_of(value)).unwrap_or(defaults.difficulty),
        pause_when_empty_seconds: empty_pause(&values, defaults.pause_when_empty_seconds),
        compression_threshold: values
            .get("network-compression-threshold")
            .and_then(|value| value.trim().parse::<i32>().ok())
            .map_or(defaults.compression_threshold, |value| value.max(-1)),
    })
}

/// Стандартное поле: существующие60с сохраняем, непонятное заменяем значением по умолчанию.
fn empty_pause(values: &HashMap<String, String>, default: i32) -> i32 {
    values.get("pause-when-empty-seconds")
        .and_then(|value| value.trim().parse::<i32>().ok()).unwrap_or(default)
}

/// Тип мира.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WorldKind {
    /// Обычный — `minecraft:normal`, рельеф как у оригинала.
    Normal,
    /// Суперплоский — `minecraft:flat`.
    Flat,
    /// «Супер плавность» — `mcsheriffanya:super_smooth`, наш мягкий рельеф.
    SuperSmooth,
    /// Незер — `minecraft:the_nether`. Настройкой не выбирается: так
    /// записан мир незера рядом с обычным.
    Nether,
    /// Энд — `minecraft:the_end`. Так же не выбирается настройкой.
    End,
}

impl WorldKind {
    /// Разбирает значение `level-type`. В файле двоеточие принято закрывать
    /// косой чертой, поэтому её убираем. Типы, которых у нас ещё нет
    /// (большие биомы, расширенный), пока складываются обычным миром.
    pub fn from_setting(value: &str) -> WorldKind {
        let value = value.replace('\\', "");
        let value = value.trim().to_ascii_lowercase();
        let name = value.strip_prefix("minecraft:").unwrap_or(&value);

        match name {
            "flat" => WorldKind::Flat,
            "mcsheriffanya:super_smooth" | "super_smooth" => WorldKind::SuperSmooth,
            "the_nether" => WorldKind::Nether,
            "the_end" => WorldKind::End,
            _ => WorldKind::Normal,
        }
    }

    /// Как тип записывается в level.dat и в настройки.
    pub fn name(self) -> &'static str {
        match self {
            WorldKind::Normal => "minecraft:normal",
            WorldKind::Flat => "minecraft:flat",
            WorldKind::SuperSmooth => "mcsheriffanya:super_smooth",
            WorldKind::Nether => "minecraft:the_nether",
            WorldKind::End => "minecraft:the_end",
        }
    }
}

/// Семя мира из настройки: число берётся как есть, слово превращается
/// в число — так же, как в игре, где семенем может быть любая строка.
/// Пустая настройка означает «любое»: мир получит случайное семя.
fn seed_of(value: &str) -> Option<i64> {
    let value = value.trim();

    if value.is_empty() {
        return None;
    }

    if let Ok(number) = value.parse::<i64>() {
        return Some(number);
    }

    // Простая свёртка строки в число: важно лишь, чтобы одно и то же слово
    // всегда давало один и тот же мир.
    let mut hash: i64 = 0;

    for byte in value.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(byte as i64);
    }

    Some(hash)
}

/// Дальность в чанках из настроек: число от 2 до 32.
///
/// Всё, что вне этих границ или вовсе не число, заменяется значением
/// по умолчанию: лучше работать, чем падать из-за опечатки в настройках.
fn distance(values: &HashMap<String, String>, key: &str, default: i32) -> i32 {
    const LEAST: i32 = 2;
    const MOST: i32 = 32;

    values
        .get(key)
        .and_then(|value| value.parse::<i32>().ok())
        .filter(|distance| (LEAST..=MOST).contains(distance))
        .unwrap_or(default)
}

// Метка UTF-8 относится ко всему файлу, а не к первому ключу.
// При записи оставляем её на месте, даже если перед ключом добавится комментарий.
fn split_bom(text: &str) -> (&str, &str) {
    match text.strip_prefix('\u{feff}') {
        Some(body) => ("\u{feff}", body),
        None => ("", text),
    }
}

pub(super) fn line_ending(text: &str) -> &'static str {
    match text.split_once('\n') {
        Some((head, _)) if head.ends_with('\r') => "\r\n",
        _ => "\n",
    }
}

fn split_ending(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") { (body, "\r\n") }
    else if let Some(body) = line.strip_suffix('\n') { (body, "\n") }
    else { (line, "") }
}

/// Правим только выбранное свойство. У существующих строк сохраняем даже
/// разные окончания, для новых берём первое окончание в файле.
pub(crate) fn update_property(original: &str, key: &str, value: &str) -> String {
    let (bom, body) = split_bom(original);
    let mut updated = String::from(bom);
    let mut done = false;
    for line in body.split_inclusive('\n') {
        if line.split_once('=').is_some_and(|(name, _)| name.trim() == key) {
            let (_, end) = split_ending(line);
            updated.push_str(&format!("{key}={value}{end}"));
            done = true;
        } else {
            updated.push_str(line);
        }
    }
    if !done {
        let end = line_ending(body);
        if !body.is_empty() && !body.ends_with('\n') { updated.push_str(end); }
        updated.push_str(&format!("{key}={value}{end}"));
    }
    updated
}

/// Разбирает содержимое файла в формате key=value в HashMap.
/// Пустые строки и строки, начинающиеся с '#', пропускаются.
pub(crate) fn parse_properties(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();

    let (_, body) = split_bom(content);
    for line in body.lines() {
        let trimmed = line.trim();

        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if let Some((key, value)) = trimmed.split_once('=') {
            map.insert(key.trim().to_string(), value.trim().to_string());
        }
    }

    map
}

/// Все настройки файла по порядку — так же, как их пишет оригинальный
/// сервер: по алфавиту, каждая со значением по умолчанию.
///
/// Список взят с minecraft.wiki (страница Server.properties, раздел «Default
/// content»). Мы пишем его целиком, чтобы файл выглядел привычно и его можно
/// было править теми же средствами, что и обычный. Но честно: сервер пока
/// слушается лишь части настроек — какие именно, сказано в примечании
/// в самом файле.
const DEFAULT_PROPERTIES: &[(&str, &str)] = &[
    ("accepts-transfers", "false"),
    ("allow-flight", "false"),
    ("broadcast-console-to-ops", "true"),
    ("broadcast-rcon-to-ops", "true"),
    ("bug-report-link", ""),
    ("chat-spam-threshold-seconds", "10"),
    ("command-spam-threshold-seconds", "10"),
    ("difficulty", "easy"),
    ("enable-code-of-conduct", "false"),
    ("enable-jmx-monitoring", "false"),
    ("enable-query", "false"),
    ("enable-rcon", "false"),
    ("enable-status", "true"),
    ("enforce-secure-profile", "true"),
    ("enforce-whitelist", "false"),
    ("entity-broadcast-range-percentage", "100"),
    ("force-gamemode", "false"),
    ("function-permission-level", "2"),
    ("gamemode", "survival"),
    ("generate-structures", "true"),
    ("generator-settings", "{}"),
    ("hardcore", "false"),
    ("hide-online-players", "false"),
    ("initial-disabled-packs", ""),
    ("initial-enabled-packs", "vanilla"),
    ("level-name", "world"),
    ("level-seed", ""),
    ("level-type", "minecraft\\:normal"),
    ("log-ips", "true"),
    ("max-chained-neighbor-updates", "1000000"),
    ("max-players", "20"),
    ("max-tick-time", "60000"),
    ("max-world-size", "29999984"),
    // Приветствие своё: выдавать себя за чужой сервер незачем.
    ("motd", "MCSheriffAnya Server"),
    ("network-compression-threshold", "256"),
    ("online-mode", "true"),
    ("op-permission-level", "4"),
    ("pause-when-empty-seconds", "300"),
    ("player-idle-timeout", "0"),
    ("prevent-proxy-connections", "false"),
    ("query.port", "25565"),
    ("rate-limit", "0"),
    ("rcon.password", ""),
    ("rcon.port", "25575"),
    ("region-file-compression", "deflate"),
    ("require-resource-pack", "false"),
    ("resource-pack", ""),
    ("resource-pack-id", ""),
    ("resource-pack-prompt", ""),
    ("resource-pack-sha1", ""),
    ("server-ip", ""),
    ("server-port", "25565"),
    ("simulation-distance", "10"),
    ("spawn-protection", "16"),
    ("status-heartbeat-interval", "0"),
    ("sync-chunk-writes", "true"),
    ("text-filtering-config", ""),
    ("text-filtering-version", "0"),
    ("use-native-transport", "true"),
    ("view-distance", "10"),
    ("white-list", "false"),
];

/// Настройки, которые сервер сейчас действительно слушается.
///
/// Всё остальное в файле лежит для вида: имена и значения по умолчанию
/// настоящие, но поведение за ними пока не стоит.
const HONOURED: &[&str] = &[
    "level-name",
    "motd",
    "gamemode",
    "max-players",
    "server-port",
    "server-ip",
    "view-distance",
    "simulation-distance",
    "pause-when-empty-seconds",
    "level-seed",
    "level-type",
];

/// Создаёт файл server.properties со значениями по умолчанию
/// (используется, если файл ещё не существует).
fn create_default_properties(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let mut content = format!(
        "{}\n\
         #{}\n\
         #Названия настроек — как у оригинального сервера; пауза без игроков по умолчанию 300 с.\n\
         {}\n\
         #Остальные лежат для вида: поведения за ними ещё нет.\n\
         {}\n",
        TITLE,
        written_at(),
        honoured_note(),
        OWN_SETTINGS_NOTE
    );

    for (key, value) in DEFAULT_PROPERTIES {
        content.push_str(&format!("{}={}\n", key, value));
    }

    // Между проверкой и созданием файл уже могла записать панель.
    let mut file = fs::File::create_new(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;

    log_info!("Создан файл настроек по умолчанию: {}", path.display());

    Ok(())
}

/// Первая строка файла.
const TITLE: &str = "#MCSheriffAnya server properties";

/// Начало строки-пояснения о том, каких настроек сервер слушается.
const HONOURED_NOTE: &str = "#Сервер пока слушается этих настроек: ";

/// Строка-пояснение целиком — с нынешним списком.
fn honoured_note() -> String {
    let keys = HONOURED.iter().copied().filter(|key|
        *key != "level-name" || crate::layout::properties() != crate::layout::LEGACY_PROPERTIES);
    format!("{}{}.", HONOURED_NOTE, keys.collect::<Vec<_>>().join(", "))
}

/// Строка-пояснение: где лежат настройки, которых у оригинала нет.
const OWN_SETTINGS_NOTE: &str = "#Дополнительные настройки MCSheriffAnya находятся в config/mcsa.properties.";

/// Освежает пояснения в файле, созданном прежней версией сервера: старое
/// название в первой строке, устаревший список настроек, которых сервер
/// слушается, нет строки про mcsa.properties. Сами настройки не меняются.
/// Не записалось — не беда, файл читается и так.
fn refresh_notes(path: &Path, content: &str) {
    let (bom, body) = split_bom(content);
    let mut text = String::from(bom);
    let mut head = 0;
    for line in body.split_inclusive('\n').take_while(|line| line.starts_with('#')) {
        let (comment, ending) = split_ending(line);
        if comment.starts_with("#RustCraft server properties") {
            text.push_str(TITLE);
        } else if comment.starts_with(HONOURED_NOTE) {
            text.push_str(&honoured_note());
        } else if comment.starts_with("#Дополнительные настройки MCSheriffAnya (которых нет у оригинала)") {
            text.push_str(OWN_SETTINGS_NOTE);
        } else {
            text.push_str(comment);
        }
        text.push_str(ending);
        head += line.len();
    }
    if !content.contains("mcsa.properties") {
        let ending = line_ending(body);
        if head != 0 && !text.ends_with('\n') { text.push_str(ending); }
        text.push_str(OWN_SETTINGS_NOTE);
        if body.is_empty() || head != body.len() || body.ends_with('\n') { text.push_str(ending); }
    }
    text.push_str(&body[head..]);

    if text == content {
        return;
    }

    if let Err(error) = replace_properties(path, content, &text) {
        log_warn!("{}: пояснения не обновлены: {}", path.display(), error);
    }
}

/// От level-name зависит выбор мира при следующем запуске. До публикации
/// нового файла исходный должен пережить и обрыв записи, и нехватку места.
pub(crate) fn replace_properties(path: &Path, original: &str, text: &str) -> io::Result<()> {
    replace_with(path, original, |file| file.write_all(text.as_bytes()))
}

fn replace_with(path: &Path, original: &str, write: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<()> {
    // При символьной ссылке заменяем сам файл в его каталоге, сохраняя
    // выбранную администратором ссылку, в том числе относительную.
    let target = path.canonicalize()?;
    let meta = target.symlink_metadata()?;
    crate::layout::check_world_file(&target, &meta, true)?;
    if meta.permissions().readonly() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "файл настроек доступен только для чтения"));
    }
    // Одного права на запись в каталог недостаточно для правки настроек.
    let mut access = fs::OpenOptions::new();
    access.write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        access.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    drop(access.open(&target)?);

    let mut nonce = [0u8; 16];
    aws_lc_rs::rand::fill(&mut nonce).map_err(|_| io::Error::other("не удалось выбрать имя временного файла"))?;
    let temp = target.with_file_name(format!(".mcsa-properties-{:032x}.tmp", u128::from_le_bytes(nonce)));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let result = (|| {
        write(&mut file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, fchown};
            let fresh = file.metadata()?;
            if (fresh.uid(), fresh.gid()) != (meta.uid(), meta.gid()) {
                fchown(&file, Some(meta.uid()), Some(meta.gid()))?;
            }
        }
        file.set_permissions(meta.permissions())?;
        file.sync_all()?;
        drop(file);

        // Панель могла переключить ссылку или поменять файл вручную.
        let current = target.symlink_metadata()?;
        crate::layout::check_world_file(&target, &current, true)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let identity = |m: &fs::Metadata| (m.dev(), m.ino(), m.uid(), m.gid());
            if identity(&current) != identity(&meta) {
                return Err(io::Error::other("файл настроек заменён во время записи"));
            }
        }
        if path.canonicalize()? != target || current.permissions() != meta.permissions()
            || fs::read(&target)? != original.as_bytes() {
            return Err(io::Error::other("файл настроек изменился во время записи"));
        }
        fs::rename(&temp, &target)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    // После rename новый файл уже виден. В случае ошибки синхронизации
    // предупреждаем о риске при сбое питания, не откатываем настройку в памяти.
    #[cfg(unix)]
    if let Some(parent) = target.parent()
        && let Err(error) = fs::File::open(parent).and_then(|dir| dir.sync_all()) {
        log_warn!("{}: настройки записаны, каталог не синхронизирован ({})", path.display(), error);
    }
    Ok(())
}

/// Время создания файла — в том же виде, в каком его пишет оригинальный
/// сервер: «Сб сен 20 10:05:00 MSK 2026», только по-английски.
#[cfg(windows)]
fn written_at() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    use windows_sys::Win32::System::Time::GetTimeZoneInformation;

    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

    // SAFETY: обе функции только заполняют переданные структуры.
    let (now, bias) = unsafe {
        let mut now: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut now);

        let mut zone: windows_sys::Win32::System::Time::TIME_ZONE_INFORMATION = std::mem::zeroed();
        let bias = match GetTimeZoneInformation(&mut zone) {
            // Идёт летнее время — к общему сдвигу добавляется его поправка.
            2 => zone.Bias + zone.DaylightBias,
            _ => zone.Bias + zone.StandardBias,
        };

        (now, bias)
    };

    // Bias — минуты «UTC минус местное»; у имени пояса на Windows своего
    // короткого вида нет, поэтому пишем сдвиг.
    let east = -bias;
    let sign = if east < 0 { '-' } else { '+' };

    format!(
        "{} {} {:02} {:02}:{:02}:{:02} UTC{}{:02}:{:02} {}",
        DAYS[usize::from(now.wDayOfWeek) % 7],
        MONTHS[usize::from(now.wMonth).saturating_sub(1) % 12],
        now.wDay,
        now.wHour,
        now.wMinute,
        now.wSecond,
        sign,
        east.abs() / 60,
        east.abs() % 60,
        now.wYear
    )
}

#[cfg(unix)]
fn written_at() -> String {
    /// Сколько байт хватит на строку времени.
    const ROOM: usize = 64;

    let seconds = match std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
    {
        Ok(passed) => passed.as_secs() as libc::time_t,
        Err(_) => return String::new(),
    };

    let mut broken_down: libc::tm = unsafe { std::mem::zeroed() };

    // SAFETY: система пишет в переданную структуру и нигде её не сохраняет.
    if unsafe { libc::localtime_r(&seconds, &mut broken_down) }.is_null() {
        return String::new();
    }

    let mut text = [0u8; ROOM];
    let format = c"%a %b %d %H:%M:%S %Z %Y";

    // SAFETY: система пишет не больше ROOM байт в наш же буфер.
    let written = unsafe {
        libc::strftime(
            text.as_mut_ptr() as *mut libc::c_char,
            ROOM,
            format.as_ptr(),
            &broken_down,
        )
    };

    String::from_utf8_lossy(&text[..written]).into_owned()
}

fn boolean(values: &HashMap<String, String>, key: &str, default: bool) -> bool {
    values.get(key).and_then(|value| value.trim().parse().ok()).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Server, tests::Scratch};

    #[test]
    fn bom_on_first_world_key_survives_comment_refresh_and_restart() {
        let dir = Scratch::new();
        let path = dir.0.join("server.properties");
        let body = "level-name = Мой мир\r\nmotd=Проверка\r\n# последняя строка";
        fs::create_dir(dir.0.join("Мой мир")).unwrap();
        fs::write(&path, format!("\u{feff}{body}")).unwrap();
        let expected = format!("\u{feff}{OWN_SETTINGS_NOTE}\r\n{body}");
        for _ in 0..2 {
            assert_eq!(Server::detect(&dir.0).unwrap().world, Path::new("Мой мир"));
            assert_eq!(load_server_properties(path.to_str().unwrap()).unwrap().motd, "Проверка");
            assert_eq!(fs::read_to_string(&path).unwrap(), expected);
            assert!(!dir.0.join("world").exists());
        }
    }

    #[test]
    fn header_updates_keep_bom_and_each_line_ending() {
        let dir = Scratch::new();
        let path = dir.0.join("server.properties");
        let tail = "# заметка\nlevel-name=Север\r\nmotd=Остров";
        let original = format!("\u{feff}#RustCraft server properties\r\n{tail}");
        fs::write(&path, &original).unwrap();
        refresh_notes(&path, &original);
        assert_eq!(fs::read_to_string(path).unwrap(),
            format!("\u{feff}{TITLE}\r\n# заметка\n{OWN_SETTINGS_NOTE}\r\nlevel-name=Север\r\nmotd=Остров"));
    }

    #[test]
    fn interrupted_settings_write_preserves_the_world_on_restart() {
        let dir = Scratch::new();
        let path = dir.0.join("server.properties");
        let original = "motd=Наш сервер\nlevel-name=Мой мир\n";
        fs::write(&path, original).unwrap();
        let result = replace_with(&path, original, |file| {
            file.write_all(b"motd=partial")?;
            Err(io::Error::other("обрыв записи"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(Server::detect(&dir.0).unwrap().world, Path::new("Мой мир"));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn concurrent_panel_changes_win_over_pending_settings() {
        let dir = Scratch::new();
        let path = dir.0.join("server.properties");
        let original = "level-name=первый\n";
        fs::write(&path, original).unwrap();
        let result = replace_with(&path, original, |file| {
            file.write_all(original.as_bytes())?;
            fs::write(&path, "level-name=второй\n")
        });
        assert!(result.is_err());
        assert_eq!(Server::detect(&dir.0).unwrap().world, Path::new("второй"));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn comment_refresh_preserves_relative_symlink_and_target_permissions() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
        let dir = Scratch::new();
        let path = dir.0.join("server.properties");
        let relative = Path::new("panel/settings");
        let target = dir.0.join(relative);
        fs::create_dir(dir.0.join("panel")).unwrap();
        fs::write(&target, "level-name=Север\n").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(relative, &path).unwrap();
        let before = target.metadata().unwrap();
        load_server_properties(path.to_str().unwrap()).unwrap();
        let after = target.metadata().unwrap();
        assert_eq!(fs::read_link(&path).unwrap(), relative);
        assert_eq!((after.uid(), after.gid(), after.mode()), (before.uid(), before.gid(), before.mode()));
        assert!(fs::read_to_string(&target).unwrap().contains(OWN_SETTINGS_NOTE));
        assert_eq!(Server::detect(&dir.0).unwrap().world, Path::new("Север"));
    }

    #[cfg(unix)]
    #[test]
    fn settings_with_another_hardlink_or_read_only_mode_are_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::new();
        let path = dir.0.join("server.properties");
        let other = dir.0.join("panel.properties");
        let original = "level-name=Север\n";
        fs::write(&path, original).unwrap();
        fs::hard_link(&path, &other).unwrap();
        assert!(replace_properties(&path, original, "level-name=Юг\n").is_err());
        assert_eq!(fs::read_to_string(&other).unwrap(), original);
        fs::remove_file(other).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        load_server_properties(path.to_str().unwrap()).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }

    #[test]
    fn startup_game_mode_loader_applies_property_without_rewriting_it() {
        let directory = std::env::temp_dir().join(format!("mcsa-startup-mode-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("server.properties");
        assert_eq!(load_server_properties(path.to_str().unwrap()).unwrap().game_mode, GameMode::Survival);
        for (setting, expected) in [
            ("gamemode=survival\n", GameMode::Survival),
            ("gamemode=creative\n", GameMode::Creative),
            ("gamemode=adventure\n", GameMode::Adventure),
            ("gamemode=spectator\n", GameMode::Spectator),
            ("gamemode=0\n", GameMode::Survival),
            ("gamemode=1\n", GameMode::Creative),
            ("gamemode=2\n", GameMode::Adventure),
            ("gamemode=3\n", GameMode::Spectator),
            ("gamemode=4\n", GameMode::Survival),
            ("gamemode=-1\n", GameMode::Survival),
            ("", GameMode::Survival),
            ("gamemode=Creative\n", GameMode::Survival),
            ("gamemode=invalid\n", GameMode::Survival),
            ("gamemode=\n", GameMode::Survival),
        ] {
            fs::write(&path, setting).unwrap();
            let properties = load_server_properties(path.to_str().unwrap()).unwrap();
            assert_eq!(properties.game_mode, expected, "{setting:?}");
            assert!(fs::read_to_string(&path).unwrap().ends_with(setting));
        }
        assert_eq!([GameMode::Survival, GameMode::Creative, GameMode::Adventure, GameMode::Spectator].map(GameMode::java_id), [0, 1, 2, 3]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn empty_pause_default_existing_and_disabled_values() {
        let default = ServerProperties::default().pause_when_empty_seconds;
        assert_eq!(default, 300);
        assert_eq!(empty_pause(&parse_properties(""), default), 300);
        assert_eq!(empty_pause(&parse_properties("pause-when-empty-seconds=60"), default), 60);
        for value in [0, -1, i32::MIN, 1, i32::MAX] {
            assert_eq!(empty_pause(&parse_properties(&format!("pause-when-empty-seconds={value}")), default), value);
        }
        for value in ["no", "1.5", "2147483648"] {
            assert_eq!(empty_pause(&parse_properties(&format!("pause-when-empty-seconds={value}")), default), 300);
        }
        assert_eq!(DEFAULT_PROPERTIES.iter().find(|(key,_)| *key == "pause-when-empty-seconds").map(|(_,v)| *v), Some("300"));
    }

    #[test]
    fn empty_pause_loader_keeps_existing_60_second_setting() {
        let directory = std::env::temp_dir().join(format!("mcsa-idle-props-{}",std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("server.properties");
        fs::write(&path,"pause-when-empty-seconds=60\n").unwrap();
        let properties = load_server_properties(path.to_str().unwrap()).unwrap();
        assert_eq!(properties.pause_when_empty_seconds,60);
        assert!(fs::read_to_string(&path).unwrap().contains("pause-when-empty-seconds=60"));
        fs::remove_dir_all(directory).unwrap();
    }

    /// Сложность читается словом и числом; непонятное — не сложность.
    #[test]
    fn difficulty_is_read_by_name_and_number() {
        assert_eq!(difficulty_of("peaceful"), Some(0));
        assert_eq!(difficulty_of("normal"), Some(DIFFICULTY_NORMAL));
        assert_eq!(difficulty_of("3"), Some(3));
        assert_eq!(difficulty_of("insane"), None);
    }

    /// В новом файле и в старом, где пояснения ещё не было, есть строка про
    /// mcsa.properties; сами настройки при этом не меняются.
    #[test]
    fn the_file_points_to_our_own_settings() {
        let directory = std::env::temp_dir().join(format!("mcsheriffanya-props-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("папка");

        let fresh = directory.join("fresh.properties");
        load_server_properties(fresh.to_str().expect("путь")).expect("читается");
        assert!(fs::read_to_string(&fresh).expect("есть").contains("mcsa.properties"));

        let old = directory.join("old.properties");
        fs::write(&old, "#старый заголовок\n#ещё строка\nmotd=Мой\nview-distance=12\n").expect("пишется");
        let properties = load_server_properties(old.to_str().expect("путь")).expect("читается");
        let text = fs::read_to_string(&old).expect("есть");

        assert_eq!(properties.motd, "Мой");
        assert_eq!(properties.view_distance, 12);
        assert_eq!(text.lines().nth(2), Some(OWN_SETTINGS_NOTE), "{}", text);
        assert!(text.ends_with("view-distance=12\n"), "{}", text);

        // Второй раз пояснение не дописывается.
        load_server_properties(old.to_str().expect("путь")).expect("читается");
        assert_eq!(fs::read_to_string(&old).expect("есть"), text);

        // Старое название и устаревший список освежаются, настройки — нет.
        let renamed = directory.join("renamed.properties");
        fs::write(&renamed, "#RustCraft server properties\n#Сервер пока слушается этих настроек: motd.\nmotd=Мой\n").expect("пишется");
        load_server_properties(renamed.to_str().expect("путь")).expect("читается");
        let text = fs::read_to_string(&renamed).expect("есть");
        assert_eq!(text, format!("{}\n{}\n{}\nmotd=Мой\n", TITLE, honoured_note(), OWN_SETTINGS_NOTE));

        let _ = fs::remove_dir_all(&directory);
    }

    /// Дальности читаются из файла, а негодные значения заменяются
    /// значением по умолчанию: опечатка в настройках не должна ронять сервер.
    #[test]
    fn distances_come_from_the_file() {
        let read = |text: &str| {
            let values = parse_properties(text);

            (
                distance(&values, "view-distance", 10),
                distance(&values, "simulation-distance", 10),
            )
        };

        assert_eq!(read("view-distance=8\nsimulation-distance=6"), (8, 6));

        // Слишком мало, слишком много и вовсе не число.
        assert_eq!(read("view-distance=1"), (10, 10));
        assert_eq!(read("view-distance=100"), (10, 10));
        assert_eq!(read("view-distance=далеко"), (10, 10));

        // Настройки нет вовсе — берётся значение по умолчанию, как у игры.
        assert_eq!(read("motd=привет"), (10, 10));
    }

    /// Проверяем настоящий путь чтения файла, включая прежние fallback-значения.
    #[test]
    fn distances_two_are_loaded_from_file() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).expect("часы")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "mcsa-simulation-distance-{}-{unique}", std::process::id()
        ));
        fs::create_dir(&directory).expect("своя временная папка");
        let path = directory.join("server.properties");
        let defaults = ServerProperties::default();
        let cases = [
            ("view-distance=8\nsimulation-distance=2\n", 8, 2),
            ("view-distance=2\nsimulation-distance=2\n", 2, 2),
            ("view-distance=3\nsimulation-distance=3\n", 3, 3),
            ("view-distance=32\nsimulation-distance=32\n", 32, 32),
            ("view-distance=8\n", 8, defaults.simulation_distance),
            ("simulation-distance=2\n", defaults.view_distance, 2),
            ("motd=проверка\n", defaults.view_distance, defaults.simulation_distance),
        ];
        for (text, view, simulation) in cases {
            fs::write(&path, text).expect("настройки");
            let actual = load_server_properties(path.to_str().expect("путь"))
                .expect("прочитать настройки");
            assert_eq!((actual.view_distance, actual.simulation_distance),
                (view, simulation), "{text}");
        }
        for invalid in ["", "-1", "0", "1", "33", "100", "2.5", "далеко"] {
            fs::write(&path, format!(
                "view-distance=2\nsimulation-distance={invalid}\n"
            )).expect("негодные настройки");
            let actual = load_server_properties(path.to_str().expect("путь"))
                .expect("прочитать негодные настройки");
            assert_eq!((actual.view_distance, actual.simulation_distance),
                (2, defaults.simulation_distance), "simulation-distance={invalid}");
            fs::write(&path, format!(
                "view-distance={invalid}\nsimulation-distance=2\n"
            )).expect("негодная дальность вида");
            let actual = load_server_properties(path.to_str().expect("путь"))
                .expect("прочитать негодную дальность вида");
            assert_eq!((actual.view_distance, actual.simulation_distance),
                (defaults.view_distance, 2), "view-distance={invalid}");
        }
        fs::remove_dir_all(&directory).expect("удалить только свою папку");
    }

    /// Строки с решёткой — примечания, и они не попадают в настройки.
    #[test]
    fn comments_are_skipped() {
        let values = parse_properties("# view-distance=3\nview-distance=12\n");

        assert_eq!(distance(&values, "view-distance", 10), 12);
    }

    /// Файл по умолчанию выглядит как оригинальный: те же названия настроек,
    /// по алфавиту, и он читается обратно.
    #[test]
    fn the_default_file_looks_like_the_original() {
        let path = std::env::temp_dir().join("mcsheriffanya_props_default/server.properties");
        let _ = fs::remove_dir_all(path.parent().expect("есть директория"));

        let properties = load_server_properties(path.to_str().expect("путь из букв"))
            .expect("создать и прочитать");

        let text = fs::read_to_string(&path).expect("файл на месте");

        // Настройки идут по алфавиту — как их пишет оригинал.
        let keys: Vec<&str> = DEFAULT_PROPERTIES.iter().map(|(key, _)| *key).collect();
        let mut sorted = keys.clone();
        sorted.sort();

        assert_eq!(keys, sorted, "настройки не по алфавиту");

        // Все они попали в файл.
        for (key, _) in DEFAULT_PROPERTIES {
            assert!(text.contains(&format!("\n{}=", key)), "нет настройки {}", key);
        }

        // Первая строка — примечание, как и у оригинала.
        assert!(text.starts_with('#'));

        // И прочитанное совпадает со значениями по умолчанию из файла.
        assert_eq!(properties.max_players, 20);
        assert_eq!(properties.server_port, 25565);
        assert_eq!(properties.view_distance, 10);
        assert_eq!(properties.simulation_distance, 10);
        assert_eq!(properties.pause_when_empty_seconds, 300);
    }

    /// Настройки, которые сервер слушается, есть и в самом файле: иначе
    /// в примечании стояло бы обещание, которого файл не выполняет.
    #[test]
    fn honoured_settings_are_in_the_file() {
        for key in HONOURED {
            assert!(
                DEFAULT_PROPERTIES.iter().any(|(name, _)| name == key),
                "настройки {} нет в файле",
                key
            );
        }
    }
}

#[cfg(test)]
mod online_tests {
    use super::*;

    #[test]
    fn authentication_defaults_and_overrides() {
        let defaults = ServerProperties::default();
        assert!(defaults.online_mode);
        assert!(!defaults.prevent_proxy_connections);
        let values = parse_properties("online-mode=false\nprevent-proxy-connections=true\n");
        assert!(!boolean(&values, "online-mode", defaults.online_mode));
        assert!(boolean(&values, "prevent-proxy-connections", defaults.prevent_proxy_connections));
        let values = parse_properties("online-mode=invalid\n");
        assert!(boolean(&values, "online-mode", defaults.online_mode));
        assert!(boolean(&HashMap::new(), "online-mode", defaults.online_mode));
    }
}
