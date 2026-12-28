//! Условия версий в depends из fabric.mod.json, схема 1.
//! Профили перевода и версии доступных библиотек. См. contracts/versions.md.
use std::cmp::Ordering;

use serde_json::Value;

const MAX_ALTERNATIVES: usize = 32;
pub(crate) const MAX_BYTES: usize = 256;
const MAX_TERMS: usize = 16;

// Согласно SemanticVersion.getVersionComponent недостающие числа равны нулю.
struct Version<'a> {
    numbers: [i32; 8],
    prerelease: Option<&'a str>,
}

const fn stable(numbers: [i32; 8]) -> Version<'static> {
    Version { numbers, prerelease: None }
}

const MINECRAFT: &[Version<'_>] = &[stable([1, 21, 11, 0, 0, 0, 0, 0]), stable([26, 3, 0, 0, 0, 0, 0, 0])];
const JAVA: &[Version<'_>] = &[stable([25, 0, 0, 0, 0, 0, 0, 0])];
const LOADER: &[Version<'_>] = &[stable([0, 18, 4, 0, 0, 0, 0, 0])];

#[derive(Clone, Copy)]
enum Op { Equal, Less, LessEqual, Greater, GreaterEqual, Major, Minor, Prefix(usize) }

struct Term<'a> {
    op: Op,
    bound: Version<'a>,
}

// SemVer 2.0.0, п. 9–10. Строка ограничена MAX_BYTES. Цифровые части
// суффикса проверяем без преобразования в число и без выделения памяти.
fn split_suffix(text: &str, separator: char) -> Option<(&str, Option<&str>)> {
    let Some((left, suffix)) = text.split_once(separator) else { return Some((text, None)) };
    for part in suffix.split('.') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        if separator == '-' && part.len() > 1 && part.starts_with('0')
            && part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    Some((left, Some(suffix)))
}

// https://semver.org/spec/v2.0.0.html, п. 11. У чисел нет ведущих нулей,
// поэтому для сравнения любой длины достаточно числа цифр и порядка ASCII.
fn prerelease_order(left: Option<&str>, right: Option<&str>) -> Ordering {
    let (Some(a), Some(b)) = (left, right) else {
        // Стабильный выпуск выше предварительного.
        return left.is_none().cmp(&right.is_none());
    };
    let mut parts = b.split('.');
    for x in a.split('.') {
        let Some(y) = parts.next() else { return Ordering::Greater };
        if x == y { continue; }
        let numeric = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
        return match (numeric(x), numeric(y)) {
            (true, true) => x.len().cmp(&y.len()).then_with(|| x.cmp(y)),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => x.cmp(y),
        };
    }
    if parts.next().is_some() { Ordering::Less } else { Ordering::Equal }
}

impl<'a> Term<'a> {
    fn parse(token: &'a str) -> Option<Self> {
        let (op, body) = [
            (">=", Op::GreaterEqual), ("<=", Op::LessEqual), (">", Op::Greater), ("<", Op::Less),
            ("=", Op::Equal), ("^", Op::Major), ("~", Op::Minor),
        ].into_iter().find_map(|(prefix, op)| token.strip_prefix(prefix).map(|s| (op, s)))
            .unwrap_or((Op::Equal, token));
        // Разбираем сборку первой, поскольку в её имени возможен дефис.
        let (version, _) = split_suffix(body, '+')?;
        // В границах Fabric встречается «>=1.21.11- <1.21.12-»: пустой
        // суффикс идёт перед любым предварительным выпуском этого номера.
        // Не принимаем такое сокращение за версию самой библиотеки.
        let (core, prerelease) = if matches!(op, Op::Less | Op::LessEqual | Op::Greater | Op::GreaterEqual)
            && let Some(number) = body.strip_suffix('-').filter(|s| !s.contains(['-', '+'])) {
            (number, Some(""))
        } else { split_suffix(version, '-')? };
        let mut bound = [0; 8];
        let mut prefix = None;
        for (i, part) in core.split('.').enumerate() {
            let slot = bound.get_mut(i)?;
            if matches!(part, "x" | "X" | "*") {
                // Маска допустима после одного или двух чисел без оператора и суффиксов.
                // Дополнительные маски справа не меняют условие.
                if token != core || (prefix.is_none() && !(1..=2).contains(&i)) { return None; }
                prefix.get_or_insert(i);
            } else {
                if prefix.is_some() || !part.bytes().all(|b| b.is_ascii_digit())
                    || (part.len() > 1 && part.starts_with('0')) { return None; }
                *slot = part.parse().ok()?;
            }
        }
        Some(Self { op: prefix.map_or(op, Op::Prefix), bound: Version { numbers: bound, prerelease } })
    }

    fn accepts(&self, version: &Version<'_>) -> bool {
        let v = &version.numbers;
        let b = &self.bound.numbers;
        let order = v.cmp(b).then_with(|| prerelease_order(version.prerelease, self.bound.prerelease));
        match self.op {
            Op::Equal => order.is_eq(),
            Op::Less => order.is_lt(),
            Op::LessEqual => order.is_le(),
            Op::Greater => order.is_gt(),
            Op::GreaterEqual => order.is_ge(),
            // Fabric не меняет правило ^ для нулевой старшей части.
            Op::Major => order.is_ge() && v[0] == b[0],
            Op::Minor => order.is_ge() && v[..2] == b[..2],
            Op::Prefix(n) => v[..n] == b[..n],
        }
    }
}

// None означает синтаксическую ошибку или неподдерживаемую форму записи.
// Даже при совпадении одной альтернативы разбираем все остальные.
fn alternative(text: &str, targets: &[Version<'_>]) -> Option<bool> {
    if text == "*" { return Some(true); }
    let mut terms = Vec::new();
    for token in text.split(' ').filter(|s| !s.is_empty()) {
        if terms.len() == MAX_TERMS { return None; }
        terms.push(Term::parse(token)?);
    }
    if terms.is_empty() { return None; }
    // Для Minecraft обе границы должны подходить одной и той же версии.
    Some(targets.iter().any(|v| terms.iter().all(|term| term.accepts(v))))
}

pub(crate) fn fabric_api_module(name: &str) -> bool {
    matches!(name, "fabric-api" | "fabric-api-base" | "fabric-lifecycle-events-v1" | "fabric-entity-events-v1" |
        "fabric-networking-api-v1" | "fabric-command-api-v2" | "fabric-events-interaction-v0")
}

pub(crate) fn supports(name: &str, requirement: &Value) -> bool {
    let targets: &[Version<'_>] = match name {
        "minecraft" => MINECRAFT,
        "java" => JAVA,
        "fabricloader" => LOADER,
        // У модулей нет числового профиля. Подходит только отдельная строка "*".
        id if fabric_api_module(id) => &[],
        _ => return false,
    };
    choices_match(requirement, |text| alternative(text, targets))
}

// Не превращаем ошибку в числовой версии или маску в произвольное имя.
// Например, nightly-42 и v2.1 можно сопоставить буквально, а 2.1-rc.01 нельзя.
fn label(text: &str) -> bool {
    let core = text.split(['-', '+']).next().unwrap_or_default();
    core.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && core.bytes().any(|c| c.is_ascii_alphabetic())
        && core.split('.').all(|part| !matches!(part, "" | "x" | "X"))
        && text.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-' | b'+'))
}

enum Parsed<'a> { Numeric(Version<'a>), Label }

fn parse_version(version: &str) -> Option<Parsed<'_>> {
    if version.len() > MAX_BYTES { return None; }
    match Term::parse(version) {
        Some(term) if version.as_bytes().first().is_some_and(u8::is_ascii_digit)
            && matches!(term.op, Op::Equal) => Some(Parsed::Numeric(term.bound)),
        _ if label(version) => Some(Parsed::Label),
        _ => None,
    }
}

pub(crate) fn valid_version(version: &str) -> bool {
    parse_version(version).is_some()
}

/// Только для версии уже найденной библиотеки. Наличие зависимости
/// и принадлежность имени проверяет вызывающий код.
pub(crate) fn supports_library(version: &str, requirement: &Value) -> bool {
    let numeric = match parse_version(version) {
        Some(Parsed::Numeric(v)) => Some(v),
        Some(Parsed::Label) => None,
        None => return false,
    };
    // Массив может объединять числа и имена. Корректная альтернатива
    // другого типа просто не подходит. Ошибку синтаксиса не скрываем.
    choices_match(requirement, |text| {
        let literal = text.strip_prefix('=').unwrap_or(text);
        if label(literal) { return Some(numeric.is_none() && literal == version); }
        alternative(text, numeric.as_slice())
    })
}

fn choices_match(requirement: &Value, accepts: impl Fn(&str) -> Option<bool>) -> bool {
    let choices = match requirement {
        Value::String(_) => std::slice::from_ref(requirement),
        Value::Array(values) if values.len() <= MAX_ALTERNATIVES => values.as_slice(),
        _ => return false,
    };
    let mut accepted = false;
    for choice in choices {
        let Some(text) = choice.as_str().filter(|s| s.len() <= MAX_BYTES) else { return false };
        let Some(matches) = accepts(text) else { return false };
        accepted |= matches;
    }
    accepted
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn concrete_library_checks_the_supplied_version_without_registering_a_profile() {
        let peer = "2.10.1+build-003.01";
        for rule in ["*", "2.10.1", "=2.10.1.0+build-004", ">=2.9 <2.11", "^2.9", "~2.10.1-rc.2",
                     "2.10.x", "2.* >2.10.1-rc.10"] {
            assert!(supports_library(peer, &json!(rule)), "{rule}");
        }
        for rule in ["<=2.10.1-beta.3", ">2.10.1+other", "2.10", "2.9.*", "~2.9", "<2.10 >2.9"] {
            assert!(!supports_library(peer, &json!(rule)), "{rule}");
        }
        assert!(supports_library(peer, &json!(["<1", ">=2.10 <3"])));
        assert!(!supports("concrete-library", &json!("*")));
        assert!(!supports("fabric-api", &json!("2.10.1")));
    }

    #[test]
    fn prerelease_library_precedence_compares_each_identifier_without_overflow() {
        let ordered = ["2.0.0-0", "2.0.0-9", "2.0.0-10", "2.0.0-999999999999999999999999999999",
                       "2.0.0-1000000000000000000000000000000", "2.0.0-Z", "2.0.0-alpha",
                       "2.0.0-alpha.0", "2.0.0-alpha.2", "2.0.0-alpha.10", "2.0.0-alpha.a",
                       "2.0.0-rc.1", "2.0.0", "2.0.1-alpha"];
        for (i, peer) in ordered.iter().enumerate() {
            for (j, bound) in ordered.iter().enumerate() {
                assert_eq!(supports_library(peer, &json!(format!("<{bound}"))), i < j, "{peer} < {bound}");
                assert_eq!(supports_library(peer, &json!(format!(">{bound}"))), i > j, "{peer} > {bound}");
                assert_eq!(supports_library(peer, &json!(format!("={bound}"))), i == j, "{peer} = {bound}");
            }
        }
        let peer = "1.3.0-beta.10+ci.004";
        for rule in ["*", "=1.3-beta.10+other", ">=1.3-beta.2 <1.3", "^1.3-beta", "~1.3-beta.10", "1.3.x"] {
            assert!(supports_library(peer, &json!(rule)), "{rule}");
        }
        for rule in ["1.3", "^1.3", "~1.3", ">=1.3-beta.11", "=1.3-beta.1", "1.4.x"] {
            assert!(!supports_library(peer, &json!(rule)), "{rule}");
        }
    }

    #[test]
    fn mixed_version_alternatives_work_in_either_order_without_hiding_errors() {
        for rule in [json!(["nightly", "1.2"]), json!([">=1.2 <2", "=nightly"])] {
            for peer in ["1.2", "nightly"] {
                assert!(supports_library(peer, &rule), "{peer} {rule}");
            }
            for peer in ["other", "1.0", "2.0"] {
                assert!(!supports_library(peer, &rule), "{peer} {rule}");
            }
        }
        for bad in ["=1.2-rc.01", ">=nightly", "1..2", ">=", "=x"] {
            assert!(!supports_library("1.2", &json!(["1.2", bad])), "{bad}");
        }
    }

    #[test]
    fn textual_library_versions_are_case_sensitive_and_have_no_ordering() {
        for peer in ["nightly", "v2.1", "preview_4-dev+tag", "23w14a"] {
            assert!(supports_library(peer, &json!("*")));
            assert!(supports_library(peer, &json!(peer)));
            assert!(supports_library(peer, &json!(["1.2", format!("={peer}")])));
            for rule in ["NIGHTLY", "other", ">nightly", "^nightly", ">=0", "1.x", "night*"] {
                assert!(!supports_library(peer, &json!(rule)), "{peer} {rule}");
            }
        }
        assert!(!supports("java", &json!(["*", "nightly"])));
    }

    #[test]
    fn library_limits_and_invalid_alternatives_fail_closed() {
        for peer in ["", " ", "two words", "a\nb", "*", "=1", ">=1", "1.x", "2.1.*", "x", "1..0",
                     "01.2", "1.0+", "2.1-rc.01", "2.0-rc+bad..tag", "2147483648", "1.2.3.4.5.6.7.8.9"] {
            assert!(!supports_library(peer, &json!("*")), "{peer:?}");
        }
        for peer in ["3.0+ci", "3.0-rc.1", "nightly"] {
            for rule in [json!([]), json!(null), json!({"version": "*"}), json!(["*", null]), json!(["*", ""]),
                         json!(["*", "1..2"]), json!(["*", ">=nightly"]), json!(["*", "2.0-rc.01"]),
                         json!(["*", "a".repeat(MAX_BYTES+1)]), json!(vec!["*"; MAX_ALTERNATIVES+1]),
                         json!(["*", ">=0 ".repeat(MAX_TERMS+1)])] {
                assert!(!supports_library(peer, &rule), "{peer} {rule}");
            }
            assert!(supports_library(peer, &json!(vec!["*"; MAX_ALTERNATIVES])));
        }
        for prefix in ["2.0+", "2.0-", "tag-"] {
            let version = format!("{prefix}{}", "a".repeat(MAX_BYTES - prefix.len()));
            assert!(supports_library(&version, &json!(version)));
            assert!(!supports_library(&format!("{version}a"), &json!("*")));
        }
    }

    #[test]
    fn exact_and_ordered_comparisons_use_numbers_and_zero_padding() {
        for range in ["25", "=25", "25.0.0", ">=25 <=25.0", ">9 <25.0.0.1", "  >21  <=25 "] {
            assert!(supports("java", &json!(range)), "{range}");
        }
        for range in ["=21", "<25", ">25.0", ">=25.0.1", "<=9"] {
            assert!(!supports("java", &json!(range)), "{range}");
        }
        assert!(supports("fabricloader", &json!(">=0.9 <0.18.5")));
        assert!(supports("fabricloader", &json!("0.18.4.0")));
        assert!(!supports("fabricloader", &json!("0.18")));
        assert!(!supports("fabricloader", &json!(">=0.18.4.1")));
    }

    #[test]
    fn one_minecraft_target_must_satisfy_every_term_of_an_alternative() {
        for range in ["1.21.11", "=26.3.0", ">1.21.10 <1.22", ">26.2 <=26.3"] {
            assert!(supports("minecraft", &json!(range)), "{range}");
        }
        for range in ["1.21", "26", ">1.21.11 <26.3", "1.x >=26", "26.3 <2"] {
            assert!(!supports("minecraft", &json!(range)), "{range}");
        }
        assert!(supports("minecraft", &json!(["<1.20", ">=26.3 <27"])));
        assert!(!supports("minecraft", &json!(["<1.20", ">26.3"])));
    }

    #[test]
    fn masks_and_compatible_ranges_keep_their_declared_prefix() {
        for range in ["*", "1.x", "26.X", "1.21.*", "26.3.X.*", "1.x.x", "~1.21.10", "~26.3", "^1.20.9"] {
            assert!(supports("minecraft", &json!(range)), "{range}");
        }
        for range in ["1.22.*", "25.x", "~1.20.9", "~1.21.12", "^1.22", "^26.4"] {
            assert!(!supports("minecraft", &json!(range)), "{range}");
        }
        assert!(supports("fabricloader", &json!("^0.15.0")));
        assert!(supports("fabricloader", &json!("~0.18.3")));
        assert!(!supports("fabricloader", &json!("~0.17.3")));
        assert!(!supports("fabricloader", &json!("^0.18.5")));
    }

    #[test]
    fn empty_prerelease_bounds_cover_exactly_one_release_series() {
        let range = serde_json::json!(">=1.21.11- <1.21.12-");
        assert!(supports("minecraft", &range));
        for version in ["1.21.11-0", "1.21.11-alpha.1", "1.21.11", "1.21.11+build"] {
            assert!(supports_library(version, &range), "{version}");
        }
        for version in ["1.21.10", "1.21.11-", "1.21.12-0", "1.21.12-beta", "1.21.12", "26.3"] {
            assert!(!supports_library(version, &range), "{version}");
        }
        for bad in ["1.21.11-", "=1.21.11-", ">=1.x-", ">=-", ">=1.21.11-+build", ">=1.21.12- <26.3-"] {
            assert!(!supports("minecraft", &serde_json::json!(bad)), "{bad}");
        }
    }

    #[test]
    fn stable_profiles_rank_above_prereleases_of_the_same_core() {
        for range in [
            ">=1.21.5-beta.3", ">=1.21.5-beta.3 <1.22", ">1.21.11-beta.1",
            ">1.21.11-beta.1 <1.22", "^1.21.11-beta.1", "~1.21.11-rc.3+build",
            ">26.3.0-rc", "~26.3-preview.0",
        ] {
            assert!(supports("minecraft", &json!(range)), "{range}");
        }
        for range in [
            "<1.21.11-beta.1", "<=1.21.11-beta.1", "=1.21.11-beta.1", "26.3-preview.0",
            ">=1.21.12-beta.1 <1.22", "^1.21.12-beta", "~26.3.1-beta.0", ">=26.4-preview",
        ] {
            assert!(!supports("minecraft", &json!(range)), "{range}");
        }
        assert!(supports("java", &json!([">=26-preview", "=25"])));
        assert!(supports("fabricloader", &json!(">0.18.4-rc1+test.42 <=0.18.4")));
        assert!(!supports("fabricloader", &json!("~0.17.4-beta")));
    }

    #[test]
    fn checked_build_tags_do_not_change_precedence() {
        for range in ["25+build", "=25.0+build-2.0003", ">=25+ci-2 <=25.0.0+ABC",
                      ">25-0.01a+build-42", ">25-rc1+002", ">25-123456789012345678901234567890"] {
            assert!(supports("java", &json!(range)), "{range}");
        }
        assert!(!supports("java", &json!(">25+build-1")));
        assert!(!supports("java", &json!("<25+build-1")));
        assert!(!supports("java", &json!("=25-rc1+build")));
        assert!(!supports("fabric-api", &json!("25+build")));
        let at_limit = format!("25+{}", "x".repeat(MAX_BYTES - 3));
        assert!(supports("java", &json!(at_limit)));
        assert!(!supports("java", &json!(["*", format!("{at_limit}x")])));
    }

    #[test]
    fn malformed_suffixes_and_suffixed_masks_invalidate_the_whole_requirement() {
        for invalid in [
            "25-", "25+", "25-+build", "25-beta+", "25+build+extra", "25-.beta", "25+.",
            "25-beta..2", "25+build..3", "25-beta.01", "25-00", "25-01+build", "25-rc_1",
            "25+build_2", "25-бета", "25+💡", "25-rc/1", "25..0-rc", "25.+build",
            "25.x-beta.1", "25.0.*+build", "25.X.x-rc+meta", "*+build", "25-rc.*",
        ] {
            assert!(!supports("java", &json!(["25", invalid])), "{invalid:?}");
        }
    }

    #[test]
    fn invalid_or_unsupported_choices_are_never_hidden_by_a_match() {
        for invalid in [
            "", "  ", "* ", "x", "25.", ".25", "25..0", "025", ">= 25", "=*", "25.0.0.x",
            "25.*.1", ">=25.*", "25 || 26", "25,26", "25\t<26", "25\n", "25-rc.", "25+build.",
            "25-", ">=25 ?", "=>25", "25.0.0.0.0.0.0.0.0", "2147483648", "-25", "+25", "２５",
        ] {
            assert!(!supports("java", &json!(["*", invalid])), "{invalid:?}");
        }
        for invalid in [json!([]), json!(null), json!(25), json!({"version": "25"}),
                        json!(["25", null]), json!([["25"]]), json!(["*", false])] {
            assert!(!supports("java", &invalid));
        }
    }

    #[test]
    fn alternatives_bytes_and_terms_are_bounded_without_truncating() {
        assert!(supports("java", &json!(vec!["25"; MAX_ALTERNATIVES])));
        assert!(!supports("java", &json!(vec!["25"; MAX_ALTERNATIVES + 1])));
        let text = format!("25{}", " ".repeat(MAX_BYTES - 2));
        assert!(supports("java", &json!(text)));
        assert!(!supports("java", &json!(format!("{text} "))));
        assert!(supports("java", &json!("25 ".repeat(MAX_TERMS))));
        assert!(!supports("java", &json!("25 ".repeat(MAX_TERMS + 1))));
        assert!(supports("java", &json!("25.0.0.0.0.0.0.0 <2147483647")));
    }

    #[test]
    fn known_modules_require_an_explicit_unrestricted_alternative() {
        for module in ["fabric-api", "fabric-api-base", "fabric-lifecycle-events-v1", "fabric-entity-events-v1",
            "fabric-networking-api-v1", "fabric-command-api-v2", "fabric-events-interaction-v0"] {
            assert!(supports(module, &json!("*")));
            assert!(supports(module, &json!(["1.2", "*"])));
            assert!(!supports(module, &json!(">=0")));
            assert!(!supports(module, &json!("0.x")));
            assert!(!supports(module, &json!(["*", "broken"])));
        }
        assert!(!supports("fabric", &json!("*")));
        assert!(!supports("fabric-unknown-v1", &json!("*")));
    }
}
