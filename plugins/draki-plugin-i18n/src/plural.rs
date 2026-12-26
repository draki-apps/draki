use derive_more::Display;
use serde::{Deserialize, Serialize};

use crate::locale::Locale;

/// CLDR cardinal plural category.
#[derive(
    Debug, Display, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[display("{}", self.as_str())]
#[serde(rename_all = "lowercase")]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl PluralCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "zero" => Some(Self::Zero),
            "one" => Some(Self::One),
            "two" => Some(Self::Two),
            "few" => Some(Self::Few),
            "many" => Some(Self::Many),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Computes the CLDR cardinal [`PluralCategory`] for `locale` and numeric value `n`.
pub fn plural_category(locale: &Locale, n: f64) -> PluralCategory {
    if !n.is_finite() {
        return PluralCategory::Other;
    }
    let abs = n.abs();
    let is_int = abs.fract() == 0.0;

    match locale.language() {
        "zh" | "ja" | "ko" | "vi" | "th" | "id" | "ms" | "lo" | "km" | "my" => {
            PluralCategory::Other
        }
        "fr" | "hy" | "ff" | "kab" => {
            if abs < 2.0 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        "ru" | "uk" | "be" | "sr" | "hr" | "bs" => east_slavic_plural(abs, is_int),
        "pl" => polish_plural(abs, is_int),
        "ar" => arabic_plural(abs, is_int),
        _ => {
            if is_int && abs == 1.0 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
    }
}

fn int_mod_10_100(abs: f64) -> (u64, u64) {
    // Use floating-point remainder before casting so finite integers >= 2^64 (e.g. `1e20`)
    // never saturate to `u64::MAX` (`...615`).
    let mod100 = (abs % 100.0) as u64;
    let mod10 = mod100 % 10;
    (mod10, mod100)
}

fn east_slavic_plural(abs: f64, is_int: bool) -> PluralCategory {
    if !is_int {
        return PluralCategory::Other;
    }
    let (mod10, mod100) = int_mod_10_100(abs);
    if mod10 == 1 && mod100 != 11 {
        PluralCategory::One
    } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
        PluralCategory::Few
    } else {
        PluralCategory::Many
    }
}

fn polish_plural(abs: f64, is_int: bool) -> PluralCategory {
    if !is_int {
        return PluralCategory::Other;
    }
    if abs == 1.0 {
        return PluralCategory::One;
    }
    let (mod10, mod100) = int_mod_10_100(abs);
    if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
        PluralCategory::Few
    } else {
        PluralCategory::Many
    }
}

fn arabic_plural(abs: f64, is_int: bool) -> PluralCategory {
    if !is_int {
        return PluralCategory::Other;
    }
    if abs == 0.0 {
        return PluralCategory::Zero;
    }
    if abs == 1.0 {
        return PluralCategory::One;
    }
    if abs == 2.0 {
        return PluralCategory::Two;
    }
    let (_, mod100) = int_mod_10_100(abs);
    if (3..=10).contains(&mod100) {
        PluralCategory::Few
    } else if (11..=99).contains(&mod100) {
        PluralCategory::Many
    } else {
        PluralCategory::Other
    }
}
