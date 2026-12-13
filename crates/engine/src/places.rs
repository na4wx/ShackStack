//! Map data and satellite passes for the station's location.

use crate::Station;
use shackstack_domain::geo;
use shackstack_domain::protocol::{MapData, MapPoint, Reply, Satellite, StationError};

const ELEMENTS: &str = "satellite.elements";

impl Station {
    pub(crate) fn map(&self, practice: bool) -> Result<MapData, StationError> {
        let home = geo::grid_center(&self.profile.grid);
        let mut points: Vec<MapPoint> = Vec::new();
        let mut without_grid = 0;
        for c in self.log(practice).list("")? {
            let Some((lat, lon)) = geo::grid_center(&c.contact.grid) else {
                without_grid += 1;
                continue;
            };
            if points.iter().any(|p| p.call == c.contact.call && p.grid == c.contact.grid) {
                continue;
            }
            let short = home.map(|h| geo::distance_bearing(h, (lat, lon)));
            let long = short.map(geo::long_path);
            points.push(MapPoint {
                call: c.contact.call,
                grid: c.contact.grid,
                lat,
                lon,
                km: short.map(|s| s.0),
                bearing_deg: short.map(|s| s.1),
                long_km: long.map(|s| s.0),
                long_bearing_deg: long.map(|s| s.1),
                path: home.map_or_else(Vec::new, |h| geo::path(h, (lat, lon), 64)),
            });
            if points.len() >= 2000 {
                break;
            }
        }
        Ok(MapData {
            heard: self.heard.clone(),
            home,
            points,
            subsolar: geo::subsolar(self.utc()),
            without_grid,
        })
    }

    pub(crate) fn set_elements(&mut self, text: &str) -> Result<Reply, StationError> {
        let bad = |e: String| StationError::new("satellite", e);
        if text.len() > 20_000 {
            return Err(bad("Too many element sets; paste only the satellites you work.".into()));
        }
        shackstack_orbit::parse(text).map_err(bad)?;
        self.kv().save_draft(ELEMENTS, text)?;
        Ok(Reply::Ok)
    }

    pub(crate) fn satellites(&self, hours: f64) -> Result<Vec<Satellite>, StationError> {
        let bad = |e: &str| StationError::new("satellite", e);
        let home =
            geo::grid_center(&self.profile.grid).ok_or_else(|| bad("Set your grid in a station profile."))?;
        let text = self.kv().load_draft(ELEMENTS)?.unwrap_or_default();
        let orbits = shackstack_orbit::parse(&text).map_err(|e| bad(&e))?;
        let now = self.utc();
        Ok(orbits.iter().take(20).map(|o| o.summary(now, home, hours.clamp(1.0, 72.0))).collect())
    }
}
