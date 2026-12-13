//! Callsign prefix lookup from AD1C's cty.dat (see `vendor/cty/VENDORED.md`).
//!
//! The result is an estimate from the callsign alone. cty.dat has no ARRL DXCC
//! entity numbers, so entities are identified by name and primary prefix.
//! Large countries have one default zone (United States: CQ 5, ITU 8) except
//! for calls the file lists individually; prefer a zone or grid received on air.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::{Error, Result};

const BUNDLED: &str = include_str!("../vendor/cty/cty.dat");

#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub entity: String,
    pub primary_prefix: String,
    pub continent: String,
    pub cq_zone: u8,
    pub itu_zone: u8,
    /// Degrees north; a representative point for the entity or call area.
    pub latitude: f64,
    /// Degrees east.
    pub longitude: f64,
    /// Local time minus UTC, hours.
    pub utc_offset_hours: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct Overrides {
    cq: Option<u8>,
    itu: Option<u8>,
    position: Option<(f64, f64)>,
    continent: Option<[u8; 2]>,
    offset: Option<f64>,
}

struct Entity {
    location: Location,
    /// On the DARC WAE / CQ list only, not an ARRL DXCC entity.
    cq_only: bool,
}

/// Which country list applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Dxcc,
    /// CQ contests: adds the WAE entities such as Sicily and European Turkey.
    CqWae,
}

type Table = HashMap<String, (usize, Overrides)>;

pub struct CountryFile {
    entities: Vec<Entity>,
    /// Index 0 is the DXCC list, 1 the CQ list.
    exact: [Table; 2],
    prefix: [Table; 2],
    pub version: Option<String>,
}

fn alias(raw: &str) -> (String, Overrides) {
    let mut o = Overrides::default();
    let end = raw.find(['(', '[', '<', '{', '~']).unwrap_or(raw.len());
    let mut rest = &raw[end..];
    while let Some(open) = rest.chars().next() {
        let close = match open {
            '(' => ')',
            '[' => ']',
            '<' => '>',
            '{' => '}',
            _ => '~',
        };
        let Some(at) = rest[1..].find(close) else { break };
        let inner = &rest[1..=at];
        match open {
            '(' => o.cq = inner.parse().ok(),
            '[' => o.itu = inner.parse().ok(),
            '<' => {
                o.position =
                    inner.split_once('/').and_then(|(a, b)| Some((a.parse().ok()?, -b.parse::<f64>().ok()?)));
            }
            '{' => o.continent = inner.as_bytes().try_into().ok(),
            _ => o.offset = inner.parse::<f64>().ok().map(|v| -v),
        }
        rest = &rest[at + 2..];
    }
    (raw[..end].to_ascii_uppercase(), o)
}

impl CountryFile {
    /// The file shipped with this build.
    pub fn bundled() -> &'static CountryFile {
        static FILE: OnceLock<CountryFile> = OnceLock::new();
        FILE.get_or_init(|| CountryFile::parse(BUNDLED).expect("the bundled cty.dat parses"))
    }

    /// Reads a newer cty.dat the operator supplies.
    pub fn parse(text: &str) -> Result<CountryFile> {
        let mut file = CountryFile {
            entities: Vec::new(),
            exact: Default::default(),
            prefix: Default::default(),
            version: None,
        };
        for block in text.split(';') {
            let block = block.trim();
            if block.is_empty() {
                continue;
            }
            let bad = || Error::Invalid(format!("Not a cty.dat record: {:.40}", block));
            let fields: Vec<&str> = block.splitn(9, ':').map(str::trim).collect();
            if fields.len() != 9 {
                return Err(bad());
            }
            let number = |i: usize| fields[i].parse::<f64>().map_err(|_| bad());
            let cq_only = fields[7].starts_with('*');
            let index = file.entities.len();
            file.entities.push(Entity {
                location: Location {
                    entity: fields[0].to_string(),
                    primary_prefix: fields[7].trim_start_matches('*').to_string(),
                    continent: fields[3].to_string(),
                    cq_zone: fields[1].parse().map_err(|_| bad())?,
                    itu_zone: fields[2].parse().map_err(|_| bad())?,
                    latitude: number(4)?,
                    longitude: -number(5)?,
                    utc_offset_hours: -number(6)?,
                },
                cq_only,
            });
            for raw in fields[8].split(',').map(str::trim).filter(|a| !a.is_empty()) {
                let (table, raw) = match raw.strip_prefix('=') {
                    Some(call) => (&mut file.exact, call),
                    None => (&mut file.prefix, raw),
                };
                let (key, overrides) = alias(raw);
                if let Some(version) =
                    key.strip_prefix("VER").filter(|v| v.len() == 8 && v.parse::<u32>().is_ok())
                {
                    file.version = Some(version.to_string());
                    continue;
                }
                table[1].insert(key.clone(), (index, overrides));
                if !cq_only {
                    table[0].insert(key, (index, overrides));
                }
            }
        }
        if file.entities.is_empty() {
            return Err(Error::Invalid("The country file is empty.".into()));
        }
        Ok(file)
    }

    pub fn entity_count(&self, list: List) -> usize {
        self.entities.iter().filter(|e| list == List::CqWae || !e.cq_only).count()
    }

    fn resolve(&self, &(index, o): &(usize, Overrides)) -> Location {
        let mut l = self.entities[index].location.clone();
        l.cq_zone = o.cq.unwrap_or(l.cq_zone);
        l.itu_zone = o.itu.unwrap_or(l.itu_zone);
        if let Some((lat, lon)) = o.position {
            (l.latitude, l.longitude) = (lat, lon);
        }
        if let Some(c) = o.continent {
            l.continent = String::from_utf8_lossy(&c).into_owned();
        }
        l.utc_offset_hours = o.offset.unwrap_or(l.utc_offset_hours);
        l
    }

    fn longest_prefix(&self, call: &str, list: usize) -> Option<Location> {
        (1..=call.len())
            .rev()
            .find_map(|n| self.prefix[list].get(call.get(..n)?))
            .map(|hit| self.resolve(hit))
    }

    /// `None` when the call is unknown or the station is at sea or in the air.
    pub fn lookup(&self, call: &str, list: List) -> Option<Location> {
        let call = call.trim().to_ascii_uppercase();
        let which = usize::from(list == List::CqWae);
        if call.is_empty() || !call.chars().all(|c| c.is_ascii_alphanumeric() || c == '/') {
            return None;
        }
        if let Some(hit) = self.exact[which].get(&call) {
            return Some(self.resolve(hit));
        }
        let mut parts: Vec<&str> = call.split('/').filter(|p| !p.is_empty()).collect();
        if parts.iter().skip(1).any(|p| matches!(*p, "MM" | "AM")) {
            return None;
        }
        while parts.len() > 1
            && matches!(parts.last(), Some(&("P" | "M" | "A" | "B" | "QRP" | "QRPP" | "LH")))
        {
            parts.pop();
        }
        let target = match parts[..] {
            [] => return None,
            [one] => one.to_string(),
            // A lone digit moves the call to another call area.
            [base, area] if area.len() == 1 && area.as_bytes()[0].is_ascii_digit() => {
                match base.rfind(|c: char| c.is_ascii_digit()) {
                    Some(at) => format!("{}{area}{}", &base[..at], &base[at + 1..]),
                    None => base.to_string(),
                }
            }
            // The shorter part is the location prefix; prefix-first on a tie.
            [a, b, ..] => if b.len() < a.len() { b } else { a }.to_string(),
        };
        self.longest_prefix(&target, which)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_prefixes_overrides_and_portables() {
        let f = CountryFile::bundled();
        assert_eq!(f.version.as_deref(), Some("20261130"));
        assert!(f.entity_count(List::Dxcc) >= 330, "{}", f.entity_count(List::Dxcc));
        let home = f.lookup("n0call", List::Dxcc).unwrap();
        assert_eq!((home.entity.as_str(), home.continent.as_str(), home.cq_zone), ("United States", "NA", 5));
        assert!(home.longitude < 0.0);
        let entity = |c: &str| f.lookup(c, List::Dxcc).map(|l| l.entity);
        assert_eq!(entity("JA1ABC").as_deref(), Some("Japan"));
        assert_eq!(entity("EA8/N0CALL").as_deref(), Some("Canary Islands"));
        assert_eq!(entity("N0CALL/VE3").as_deref(), Some("Canada"));
        assert_eq!(entity("G4XYZ/P").as_deref(), Some("England"));
        assert_eq!(entity("N0CALL/MM"), None);
        assert_eq!(entity(""), None);
        assert_eq!(entity("IT9XYZ").as_deref(), Some("Italy"));
        assert_eq!(f.lookup("IT9XYZ", List::CqWae).unwrap().entity, "Sicily");
        // A per-call override, and a call-area digit that changes the entity.
        assert_eq!(f.lookup("AD1C", List::Dxcc).map(|l| (l.cq_zone, l.itu_zone)), Some((4, 7)));
        assert_eq!(entity("UA3AB").as_deref(), Some("European Russia"));
        assert_eq!(entity("UA3AB/9").as_deref(), Some("Asiatic Russia"));
        let (key, o) = alias("=VA2VVV(2)[4]<1.5/2.5>{EU}~3~");
        assert_eq!(key, "=VA2VVV");
        assert_eq!((o.cq, o.itu, o.position, o.offset), (Some(2), Some(4), Some((1.5, -2.5)), Some(-3.0)));
        assert!(CountryFile::parse("nonsense;").is_err());
    }
}
