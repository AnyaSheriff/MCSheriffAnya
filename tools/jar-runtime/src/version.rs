//! Условия версий в depends из fabric.mod.json, схема 1.
//! Это профили перевода, без поиска установленных программ. См. contracts/versions.md.
use std::cmp::Ordering;

use serde_json::Value;

const MAX_ALTERNATIVES: usize = 32;
const MAX_BYTES: usize = 256;
const MAX_TERMS: usize = 16;

// Согласно SemanticVersion.getVersionComponent недостающие числа равны нулю.
// Все целевые профили стабильные. Суффиксы возможны только в условиях мода.
type Version = [i32; 8];
const MINECRAFT: &[Version] = &[[1, 21, 11, 0, 0, 0, 0, 0], [26, 3, 0, 0, 0, 0, 0, 0]];
const JAVA: &[Version] = &[[25, 0, 0, 0, 0, 0, 0, 0]];
const LOADER: &[Version] = &[[0, 18, 4, 0, 0, 0, 0, 0]];

#[derive(Clone, Copy)]
enum Op { Equal, Less, LessEqual, Greater, GreaterEqual, Major, Minor, Prefix(usize) }

struct Term {
    op: Op,
    bound: Version,
    prerelease: bool,
}

// SemVer 2.0.0, п. 9–10. Строка ограничена MAX_BYTES. Цифровые части
// суффикса проверяем без преобразования в число и без выделения памяти.
fn split_suffix(text: &str, separator: char) -> Option<(&str, bool)> {
    let Some((left, suffix)) = text.split_once(separator) else { return Some((text, false)) };
    for part in suffix.split('.') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        if separator == '-' && part.len() > 1 && part.starts_with('0')
            && part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    Some((left, true))
}

impl Term {
    fn parse(token: &str) -> Option<Self> {
        let (op, body) = [
            (">=", Op::GreaterEqual), ("<=", Op::LessEqual), (">", Op::Greater), ("<", Op::Less),
            ("=", Op::Equal), ("^", Op::Major), ("~", Op::Minor),
        ].into_iter().find_map(|(prefix, op)| token.strip_prefix(prefix).map(|s| (op, s)))
            .unwrap_or((Op::Equal, token));
        // Разбираем сборку первой, поскольку в её имени возможен дефис.
        let (version, _) = split_suffix(body, '+')?;
        let (core, prerelease) = split_suffix(version, '-')?;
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
        Some(Self { op: prefix.map_or(op, Op::Prefix), bound, prerelease })
    }

    fn accepts(&self, v: &Version) -> bool {
        let b = &self.bound;
        // SemVer 2.0.0, п. 11. При совпадении чисел версия релиза выше
        // версии предварительного выпуска. Метаданные сборки не влияют на порядок.
        let order = match v.cmp(b) {
            Ordering::Equal if self.prerelease => Ordering::Greater,
            other => other,
        };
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
fn alternative(text: &str, targets: &[Version]) -> Option<bool> {
    if text.len() > MAX_BYTES { return None; }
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
    let targets: &[Version] = match name {
        "minecraft" => MINECRAFT,
        "java" => JAVA,
        "fabricloader" => LOADER,
        // У модулей нет числового профиля. Подходит только отдельная строка "*".
        id if fabric_api_module(id) => &[],
        _ => return false,
    };
    let choices = match requirement {
        Value::String(_) => std::slice::from_ref(requirement),
        Value::Array(values) if values.len() <= MAX_ALTERNATIVES => values.as_slice(),
        _ => return false,
    };
    let mut accepted = false;
    for choice in choices {
        let Some(matches) = choice.as_str().and_then(|s| alternative(s, targets)) else { return false };
        accepted |= matches;
    }
    accepted
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
