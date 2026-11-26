//! Decimal handling — the money rule. Strict string parsing, canonical output.
//!
//! Accepted: `-?\d+\.\d{2,18}` exactly (no exponent, no whitespace, no grouping).
//! Canonical output: always 18 decimal places, e.g. "1.100000000000000000".

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct Dec(pub Decimal);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseDecError;

impl std::fmt::Display for Dec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_canonical_string())
    }
}

impl std::ops::Add for Dec {
    type Output = Dec;
    fn add(self, rhs: Dec) -> Dec {
        Dec(self.0 + rhs.0)
    }
}
impl std::ops::Sub for Dec {
    type Output = Dec;
    fn sub(self, rhs: Dec) -> Dec {
        Dec(self.0 - rhs.0)
    }
}
impl std::ops::AddAssign for Dec {
    fn add_assign(&mut self, rhs: Dec) {
        self.0 += rhs.0;
    }
}
impl std::ops::SubAssign for Dec {
    fn sub_assign(&mut self, rhs: Dec) {
        self.0 -= rhs.0;
    }
}

impl std::ops::Neg for Dec {
    type Output = Dec;
    fn neg(self) -> Dec {
        Dec(-self.0)
    }
}

impl Dec {
    pub const ZERO: Dec = Dec(Decimal::ZERO);

    /// Strict parse of a decimal string. Rejects integers, 1dp, exponents,
    /// whitespace, thousands separators — anything that is not exactly
    /// `-?[0-9]+\.[0-9]{2,18}`.
    pub fn from_strict(s: &str) -> Result<Dec, ParseDecError> {
        let body = s.strip_prefix('-').unwrap_or(s);
        let valid = {
            let Some((int_part, frac_part)) = body.split_once('.') else {
                return Err(ParseDecError);
            };
            !int_part.is_empty()
                && int_part.bytes().all(|b| b.is_ascii_digit())
                && (2..=18).contains(&frac_part.len())
                && frac_part.bytes().all(|b| b.is_ascii_digit())
        };
        if !valid {
            return Err(ParseDecError);
        }
        let mut d = Decimal::from_str_exact(s).map_err(|_| ParseDecError)?;
        d.normalize_assign();
        d.rescale(18);
        Ok(Dec(d))
    }

    /// Canonical wire form: 18 decimal places, no exponent, always a plain
    /// decimal string. This is what crosses every boundary.
    pub fn to_canonical_string(&self) -> String {
        let mut d = self.0;
        d.rescale(18);
        d.to_string()
    }

    pub fn is_negative(&self) -> bool {
        self.0.is_sign_negative() && !self.0.is_zero()
    }

    /// Lower-bound P&L check helper: is this strictly positive?
    pub fn is_positive(&self) -> bool {
        !self.0.is_sign_negative() && !self.0.is_zero()
    }

    pub fn abs(self) -> Dec {
        Dec(self.0.abs())
    }
}

impl From<String> for Dec {
    fn from(s: String) -> Dec {
        Dec::from_strict(&s).unwrap_or(Dec::ZERO)
    }
}
impl From<&str> for Dec {
    fn from(s: &str) -> Dec {
        Dec::from_strict(s).unwrap_or(Dec::ZERO)
    }
}
impl From<Dec> for String {
    fn from(d: Dec) -> String {
        d.to_canonical_string()
    }
}
