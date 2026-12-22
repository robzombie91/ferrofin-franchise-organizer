//! Item, node and franchise ids.

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, str::FromStr};

/// A GUID. Read with or without dashes; written without, as Jellyfin's API does. Ordering is by the text form, which is
/// also how .NET compares GUIDs, so ties break the same way as in the C# plugin.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Id(pub u128);

impl Id {
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// A new random (version 4) GUID.
    pub fn random() -> Self {
        use std::hash::{BuildHasher, RandomState};
        let half = || u128::from(RandomState::new().hash_one(std::time::Instant::now()));
        Self(((half() << 64 | half()) & !(0xf << 76 | 0x3 << 62)) | 0x4 << 76 | 0x2 << 62)
    }
}

impl FromStr for Id {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, ()> {
        let dashed = s.len() == 36 && s.bytes().enumerate().all(|(i, b)| (b == b'-') == matches!(i, 8 | 13 | 18 | 23));
        let hex: String = if dashed { s.replace('-', "") } else { s.to_owned() };
        if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(());
        }
        u128::from_str_radix(&hex, 16).map(Self).map_err(drop)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if crate::json::dashed() {
            let t = self.to_string();
            return s.collect_str(&format_args!("{}-{}-{}-{}-{}", &t[..8], &t[8..12], &t[12..16], &t[16..20], &t[20..]));
        }
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        text.parse().map_err(|()| de::Error::custom("not a GUID"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_forms_and_writes_the_short_one() {
        let id: Id = "D89AE449-6231-413b-b41c-3b68a8d851ca".parse().unwrap();
        assert_eq!(id, "d89ae4496231413bb41c3b68a8d851ca".parse().unwrap());
        assert_eq!(id.to_string(), "d89ae4496231413bb41c3b68a8d851ca");
        for bad in ["", "x", "d89ae4496231413bb41c3b68a8d851c", "+89ae4496231413bb41c3b68a8d851ca", "d89ae449-6231-413b-b41c3b68-a8d851ca", "../../../etc/passwd/aaaaaaaaaaaa"] {
            assert!(bad.parse::<Id>().is_err(), "{bad}");
        }
    }
}
