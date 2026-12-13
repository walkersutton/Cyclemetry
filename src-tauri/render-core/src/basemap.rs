//! OpenStreetMap basemap for course plots: streets, water and parks drawn
//! under the route, like a game minimap.
//!
//! The renderer stays offline and platform-agnostic: it only knows how to
//! build the Overpass query for a box, parse Overpass JSON into features, and
//! draw them. Fetching (and caching) is the host's job — the desktop app
//! registers a [`BasemapSource`] at startup. With no source registered (the
//! wasm build, tests) a basemap plot simply draws without streets.
//!
//! Map data © OpenStreetMap contributors, available under the Open Database
//! License (ODbL). The chart draws that attribution on every basemap.

use std::sync::{Arc, OnceLock};

/// Attribution the ODbL asks for wherever OSM data is shown.
pub const ATTRIBUTION: &str = "© OpenStreetMap contributors";

/// A lon/lat box (degrees).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoBox {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

/// Grid the box is snapped out to, so small template edits (a few pixels of
/// margin) land on the same fetch and cache entry. ~100 m.
const SNAP_DEG: f64 = 0.001;

impl GeoBox {
    pub fn is_valid(&self) -> bool {
        self.north > self.south
            && self.east > self.west
            && self.south >= -90.0
            && self.north <= 90.0
            && self.west >= -180.0
            && self.east <= 180.0
    }

    /// Expand outward to the [`SNAP_DEG`] grid.
    pub fn snapped(&self) -> GeoBox {
        let down = |v: f64| (v / SNAP_DEG).floor() * SNAP_DEG;
        let up = |v: f64| (v / SNAP_DEG).ceil() * SNAP_DEG;
        GeoBox {
            south: down(self.south).max(-90.0),
            west: down(self.west).max(-180.0),
            north: up(self.north).min(90.0),
            east: up(self.east).min(180.0),
        }
    }

    /// Approximate corner-to-corner distance in kilometres.
    pub fn diagonal_km(&self) -> f64 {
        let mid = ((self.south + self.north) / 2.0).to_radians();
        let dx = (self.east - self.west) * mid.cos() * 111.32;
        let dy = (self.north - self.south) * 110.57;
        (dx * dx + dy * dy).sqrt()
    }

    fn area_km2(&self) -> f64 {
        let mid = ((self.south + self.north) / 2.0).to_radians();
        (self.east - self.west) * mid.cos() * 111.32 * (self.north - self.south) * 110.57
    }

    /// Stable key for caches, e.g. `25.770_-80.140_25.790_-80.120`.
    pub fn key(&self) -> String {
        format!(
            "{:.3}_{:.3}_{:.3}_{:.3}",
            self.south, self.west, self.north, self.east
        )
    }

    fn contains(&self, p: (f64, f64)) -> bool {
        p.0 >= self.west && p.0 <= self.east && p.1 >= self.south && p.1 <= self.north
    }
}

/// How much of the street network to ask for. A whole-ride map of a century
/// would otherwise pull every residential street in three counties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Detail {
    /// Follow-camera maps of ordinary rides: every street plus buildings.
    Block,
    /// Up to ~12 km across: every street, bike paths, parks, rivers.
    Street,
    /// Up to ~45 km: through roads (down to unclassified), parks, rivers.
    City,
    /// Up to ~150 km: secondary roads and up, lakes and sea.
    Region,
    /// Larger: primary roads and up, lakes and sea.
    Country,
}

impl Detail {
    pub fn for_box(b: &GeoBox) -> Detail {
        match b.diagonal_km() {
            d if d <= 12.0 => Detail::Street,
            d if d <= 45.0 => Detail::City,
            d if d <= 150.0 => Detail::Region,
            _ => Detail::Country,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Detail::Block => "block",
            Detail::Street => "street",
            Detail::City => "city",
            Detail::Region => "region",
            Detail::Country => "country",
        }
    }
}

/// Corridor grid. Coarse enough that a request says roughly where a ride
/// went rather than tracing it, and that a small template edit asks for the
/// same area again. ~1 km.
const TILE_DEG: f64 = 0.01;

/// What map to get: everything in a box, or only what lies near a route.
#[derive(Debug, Clone, PartialEq)]
pub struct BasemapRequest {
    /// The whole area. The sea is always built for all of it.
    pub bbox: GeoBox,
    /// Boxes to get streets, parks and so on for. Empty = all of `bbox`.
    pub corridor: Vec<GeoBox>,
    pub detail: Detail,
}

impl BasemapRequest {
    /// Everything inside `visible` (snapped outward).
    pub fn area(visible: &GeoBox) -> BasemapRequest {
        let bbox = visible.snapped();
        BasemapRequest {
            bbox,
            corridor: Vec::new(),
            detail: Detail::for_box(&bbox),
        }
    }

    /// Everything within `radius_m` of a (lon, lat) route. A follow camera
    /// shows street-level detail along the whole ride, and the box around a
    /// long ride holds far too many streets to fetch them all.
    pub fn along(route: &[(f64, f64)], radius_m: f64) -> BasemapRequest {
        // Round up so nudging the camera doesn't ask for a new map.
        let radius = (radius_m / 250.0).ceil() * 250.0;
        let mut tiles = std::collections::BTreeSet::new();
        let tile = |deg: f64| (deg / TILE_DEG).floor() as i64;
        for &(lon, lat) in route {
            let dy = radius / 110_574.0;
            let dx = radius / (111_320.0 * lat.to_radians().cos().max(0.01));
            for ty in tile(lat - dy)..=tile(lat + dy) {
                for tx in tile(lon - dx)..=tile(lon + dx) {
                    tiles.insert((ty, tx));
                }
            }
        }
        let corridor = merge_tiles(&tiles);
        let hull = |f: fn(&GeoBox) -> f64, pick: fn(f64, f64) -> f64, start: f64| {
            corridor.iter().map(f).fold(start, pick)
        };
        let bbox = GeoBox {
            south: hull(|b| b.south, f64::min, f64::INFINITY),
            west: hull(|b| b.west, f64::min, f64::INFINITY),
            north: hull(|b| b.north, f64::max, f64::NEG_INFINITY),
            east: hull(|b| b.east, f64::max, f64::NEG_INFINITY),
        };
        let km2: f64 = corridor.iter().map(GeoBox::area_km2).sum();
        BasemapRequest {
            bbox,
            corridor,
            detail: match km2 {
                a if a <= 200.0 => Detail::Block,
                a if a <= 800.0 => Detail::Street,
                a if a <= 3000.0 => Detail::City,
                _ => Detail::Region,
            },
        }
    }

    /// Stable name for caches.
    pub fn key(&self) -> String {
        if self.corridor.is_empty() {
            return format!("{}_{}", self.bbox.key(), self.detail.as_str());
        }
        // FNV-1a: the name has to stay the same across app versions.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self.corridor.iter().flat_map(|b| b.key().into_bytes()) {
            hash = (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
        }
        format!("{}_{hash:016x}_{}", self.bbox.key(), self.detail.as_str())
    }

    /// Overpass QL for everything the map draws.
    pub fn overpass_query(&self) -> String {
        let detail = self.detail;
        let roads = match detail {
            Detail::Block | Detail::Street => {
                "motorway|trunk|primary|secondary|tertiary|motorway_link|trunk_link|primary_link|\
                 secondary_link|tertiary_link|unclassified|residential|living_street|pedestrian|\
                 cycleway|path"
            }
            Detail::City => {
                "motorway|trunk|primary|secondary|tertiary|motorway_link|trunk_link|primary_link|\
                 secondary_link|tertiary_link|unclassified"
            }
            Detail::Region => "motorway|trunk|primary|secondary|motorway_link|trunk_link",
            Detail::Country => "motorway|trunk|primary",
        };
        let coords =
            |b: &GeoBox| format!("{:.5},{:.5},{:.5},{:.5}", b.south, b.west, b.north, b.east);
        let mut q = format!(
            "[out:json][timeout:90][bbox:{}];\n(\n  way[\"natural\"=\"coastline\"];\n",
            coords(&self.bbox)
        );
        let boxes: Vec<String> = if self.corridor.is_empty() {
            vec![String::new()]
        } else {
            self.corridor
                .iter()
                .map(|b| format!("({})", coords(b)))
                .collect()
        };
        let parks = "park|garden|golf_course|nature_reserve|recreation_ground";
        for b in &boxes {
            q.push_str(&format!("  way[\"highway\"~\"^({roads})$\"]{b};\n"));
            q.push_str(&format!("  wr[\"natural\"=\"water\"]{b};\n"));
            q.push_str(&format!("  wr[\"waterway\"=\"riverbank\"]{b};\n"));
            q.push_str(&format!("  way[\"landuse\"~\"^(reservoir|basin)$\"]{b};\n"));
            if matches!(detail, Detail::Block | Detail::Street | Detail::City) {
                q.push_str(&format!("  way[\"waterway\"~\"^(river|canal)$\"]{b};\n"));
                q.push_str(&format!("  wr[\"leisure\"~\"^({parks})$\"]{b};\n"));
                q.push_str(&format!(
                    "  way[\"landuse\"~\"^(forest|grass|recreation_ground|cemetery|village_green)$\"]{b};\n"
                ));
                q.push_str(&format!("  way[\"natural\"=\"wood\"]{b};\n"));
            }
            if detail == Detail::Block {
                q.push_str(&format!("  way[\"building\"]{b};\n"));
            }
        }
        q.push_str(");\nout geom;\n");
        q
    }
}

/// Cover a set of (row, column) tiles with as few boxes as is easy: runs
/// along each row, then stacked rows with the same run.
fn merge_tiles(tiles: &std::collections::BTreeSet<(i64, i64)>) -> Vec<GeoBox> {
    // (first row, last row, first column, last column)
    let mut runs: Vec<[i64; 4]> = Vec::new();
    for &(ty, tx) in tiles {
        match runs.last_mut() {
            Some(r) if r[0] == ty && r[3] + 1 == tx => r[3] = tx,
            _ => runs.push([ty, ty, tx, tx]),
        }
    }
    let mut merged: Vec<[i64; 4]> = Vec::new();
    for run in runs {
        match merged
            .iter_mut()
            .find(|m| m[1] + 1 == run[0] && m[2] == run[2] && m[3] == run[3])
        {
            Some(m) => m[1] = run[1],
            None => merged.push(run),
        }
    }
    merged
        .into_iter()
        .map(|[y0, y1, x0, x1]| GeoBox {
            south: y0 as f64 * TILE_DEG,
            west: x0 as f64 * TILE_DEG,
            north: (y1 + 1) as f64 * TILE_DEG,
            east: (x1 + 1) as f64 * TILE_DEG,
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeatureKind {
    /// Open sea, built from coastline ways.
    Sea,
    /// Lakes, reservoirs, river areas.
    Water,
    /// Parks, woods, golf courses, cemeteries.
    Park,
    /// Rivers and canals drawn as lines.
    River,
    /// Motorways and trunk roads.
    Highway,
    /// Primary, secondary and tertiary roads.
    MajorRoad,
    /// Every other street.
    MinorRoad,
    /// Bike paths and paths.
    Path,
    /// Building footprints. Only follow-camera maps draw them.
    Building,
}

impl FeatureKind {
    pub fn is_area(&self) -> bool {
        matches!(
            self,
            FeatureKind::Sea | FeatureKind::Water | FeatureKind::Park | FeatureKind::Building
        )
    }
}

/// One drawable thing. Areas are filled even-odd over all their rings (so a
/// lake's islands are holes); lines stroke each ring as a polyline.
#[derive(Debug, Clone)]
pub struct Feature {
    pub kind: FeatureKind,
    /// (lon, lat) vertices.
    pub rings: Vec<Vec<(f64, f64)>>,
}

#[derive(Debug, Clone, Default)]
pub struct Basemap {
    pub features: Vec<Feature>,
}

type Pt = (f64, f64);

fn classify(tags: &serde_json::Map<String, serde_json::Value>) -> Option<FeatureKind> {
    let tag = |k: &str| tags.get(k).and_then(|v| v.as_str());
    if let Some(h) = tag("highway") {
        let base = h.trim_end_matches("_link");
        return Some(match base {
            "motorway" | "trunk" => FeatureKind::Highway,
            "primary" | "secondary" | "tertiary" => FeatureKind::MajorRoad,
            "cycleway" | "path" => FeatureKind::Path,
            _ => FeatureKind::MinorRoad,
        });
    }
    if tag("natural") == Some("water")
        || tag("waterway") == Some("riverbank")
        || matches!(tag("landuse"), Some("reservoir" | "basin"))
    {
        return Some(FeatureKind::Water);
    }
    if matches!(tag("waterway"), Some("river" | "canal")) {
        return Some(FeatureKind::River);
    }
    if matches!(
        tag("leisure"),
        Some("park" | "garden" | "golf_course" | "nature_reserve" | "recreation_ground")
    ) || matches!(
        tag("landuse"),
        Some("forest" | "grass" | "recreation_ground" | "cemetery" | "village_green")
    ) || tag("natural") == Some("wood")
    {
        return Some(FeatureKind::Park);
    }
    if tag("building").is_some_and(|b| b != "no") {
        return Some(FeatureKind::Building);
    }
    None
}

fn geometry(v: &serde_json::Value) -> Vec<Pt> {
    v.get("geometry")
        .and_then(|g| g.as_array())
        .map(|pts| {
            pts.iter()
                .filter_map(|p| Some((p.get("lon")?.as_f64()?, p.get("lat")?.as_f64()?)))
                .collect()
        })
        .unwrap_or_default()
}

fn is_closed(line: &[Pt]) -> bool {
    line.len() >= 4 && line.first() == line.last()
}

/// Join line pieces that share end points into longer chains. Coastlines keep
/// their direction (it says which side is water); multipolygon members may be
/// stored either way round, so those may be reversed to fit.
fn stitch(mut pieces: Vec<Vec<Pt>>, allow_reverse: bool) -> (Vec<Vec<Pt>>, Vec<Vec<Pt>>) {
    pieces.retain(|p| p.len() >= 2);
    let mut closed = Vec::new();
    let mut open = Vec::new();
    while let Some(mut chain) = pieces.pop() {
        loop {
            if is_closed(&chain) {
                break;
            }
            let end = *chain.last().unwrap();
            let start = chain[0];
            let found = pieces.iter().position(|p| {
                p[0] == end
                    || (allow_reverse && *p.last().unwrap() == end)
                    || *p.last().unwrap() == start
                    || (allow_reverse && p[0] == start)
            });
            let Some(i) = found else { break };
            let mut next = pieces.swap_remove(i);
            if next[0] == end {
                chain.extend_from_slice(&next[1..]);
            } else if allow_reverse && *next.last().unwrap() == end {
                next.reverse();
                chain.extend_from_slice(&next[1..]);
            } else if *next.last().unwrap() == start {
                next.extend_from_slice(&chain[1..]);
                chain = next;
            } else {
                next.reverse();
                next.extend_from_slice(&chain[1..]);
                chain = next;
            }
        }
        if is_closed(&chain) {
            closed.push(chain);
        } else {
            open.push(chain);
        }
    }
    (closed, open)
}

impl Basemap {
    /// Parse an Overpass `out geom` JSON response. `bbox` is the box it was
    /// fetched for; the sea is built inside it from the coastline.
    pub fn from_overpass_json(json: &str, bbox: &GeoBox) -> Result<Basemap, String> {
        let root: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("basemap JSON: {e}"))?;
        // A query that ran out of time still answers 200, with whatever it had
        // so far and the reason in `remark`.
        if let Some(remark) = root.get("remark").and_then(|r| r.as_str())
            && remark.contains("error")
        {
            return Err(format!("basemap incomplete: {remark}"));
        }
        let elements = root
            .get("elements")
            .and_then(|e| e.as_array())
            .ok_or("basemap JSON has no elements")?;
        let empty = serde_json::Map::new();
        let mut features = Vec::new();
        let mut coast = Vec::new();
        for el in elements {
            let tags = el.get("tags").and_then(|t| t.as_object()).unwrap_or(&empty);
            match el.get("type").and_then(|t| t.as_str()) {
                Some("way") => {
                    let pts = geometry(el);
                    if pts.len() < 2 {
                        continue;
                    }
                    if tags.get("natural").and_then(|v| v.as_str()) == Some("coastline") {
                        coast.push(pts);
                        continue;
                    }
                    let Some(kind) = classify(tags) else { continue };
                    if kind.is_area() && !is_closed(&pts) {
                        continue;
                    }
                    features.push(Feature {
                        kind,
                        rings: vec![pts],
                    });
                }
                Some("relation") => {
                    let Some(kind) = classify(tags).filter(|k| k.is_area()) else {
                        continue;
                    };
                    let members: Vec<Vec<Pt>> = el
                        .get("members")
                        .and_then(|m| m.as_array())
                        .map(|ms| {
                            ms.iter()
                                .filter(|m| m.get("type").and_then(|t| t.as_str()) == Some("way"))
                                .map(geometry)
                                .collect()
                        })
                        .unwrap_or_default();
                    let (rings, _) = stitch(members, true);
                    if !rings.is_empty() {
                        features.push(Feature { kind, rings });
                    }
                }
                _ => {}
            }
        }
        let sea = sea_rings(coast, bbox);
        if !sea.is_empty() {
            features.insert(
                0,
                Feature {
                    kind: FeatureKind::Sea,
                    rings: sea,
                },
            );
        }
        Ok(Basemap { features })
    }
}

// ─── Sea from coastline ────────────────────────────────────────────────────
//
// OSM draws coastlines with land on the left and water on the right. Inside
// the box, each coastline piece runs from one edge to another; walking it and
// then following the box edge clockwise (the water side) until the next
// piece starts traces the sea. Islands wholly inside the box stay as their
// own rings, which the even-odd fill turns into holes.

/// Position of a boundary point along the box perimeter, clockwise from the
/// north-west corner (north edge eastward, east edge southward, ...).
fn perimeter_t(b: &GeoBox, p: Pt) -> f64 {
    let w = b.east - b.west;
    let h = b.north - b.south;
    let d_n = (b.north - p.1).abs();
    let d_e = (b.east - p.0).abs();
    let d_s = (p.1 - b.south).abs();
    let d_w = (p.0 - b.west).abs();
    let m = d_n.min(d_e).min(d_s).min(d_w);
    if m == d_n {
        p.0 - b.west
    } else if m == d_e {
        w + (b.north - p.1)
    } else if m == d_s {
        w + h + (b.east - p.0)
    } else {
        2.0 * w + h + (p.1 - b.south)
    }
}

/// Clip segment a→b to the box (Liang–Barsky). Returns the clipped ends.
fn clip_segment(b: &GeoBox, a: Pt, c: Pt) -> Option<(Pt, Pt)> {
    let (dx, dy) = (c.0 - a.0, c.1 - a.1);
    let mut t0: f64 = 0.0;
    let mut t1: f64 = 1.0;
    for (p, q) in [
        (-dx, a.0 - b.west),
        (dx, b.east - a.0),
        (-dy, a.1 - b.south),
        (dy, b.north - a.1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return None;
                }
                t1 = t1.min(r);
            }
        }
    }
    Some((
        (a.0 + t0 * dx, a.1 + t0 * dy),
        (a.0 + t1 * dx, a.1 + t1 * dy),
    ))
}

/// A coastline piece inside the box that enters and leaves through its edges.
struct Piece {
    pts: Vec<Pt>,
    entry: f64,
    exit: f64,
}

/// Cut a chain into the runs that lie inside the box. Only runs that both
/// enter and leave through the edge are kept.
fn clip_chain(b: &GeoBox, chain: &[Pt]) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut cur: Option<Vec<Pt>> = None;
    let mut cur_entered = false;
    for w in chain.windows(2) {
        let (a, c) = (w[0], w[1]);
        let Some((ca, cc)) = clip_segment(b, a, c) else {
            continue;
        };
        let a_in = b.contains(a);
        let c_in = b.contains(c);
        if cur.is_none() {
            cur_entered = !a_in;
            cur = Some(vec![ca]);
        }
        let run = cur.as_mut().unwrap();
        run.push(cc);
        if !c_in {
            let pts = cur.take().unwrap();
            if cur_entered && pts.len() >= 2 {
                out.push(Piece {
                    entry: perimeter_t(b, pts[0]),
                    exit: perimeter_t(b, *pts.last().unwrap()),
                    pts,
                });
            }
        }
    }
    out
}

fn sea_rings(coast: Vec<Vec<Pt>>, b: &GeoBox) -> Vec<Vec<Pt>> {
    if coast.is_empty() {
        return Vec::new();
    }
    let (closed, open) = stitch(coast, false);
    let mut islands = Vec::new();
    let mut pieces = Vec::new();
    for ring in closed {
        if ring.iter().all(|&p| b.contains(p)) {
            islands.push(ring);
        } else if let Some(start) = ring.iter().position(|&p| !b.contains(p)) {
            // Start the walk outside the box so no run is split at the seam.
            let mut rot: Vec<Pt> = ring[start..ring.len() - 1].to_vec();
            rot.extend_from_slice(&ring[..=start]);
            pieces.extend(clip_chain(b, &rot));
        }
    }
    for chain in &open {
        pieces.extend(clip_chain(b, chain));
    }

    let w = b.east - b.west;
    let h = b.north - b.south;
    let perim = 2.0 * (w + h);
    let corners = [
        (0.0, (b.west, b.north)),
        (w, (b.east, b.north)),
        (w + h, (b.east, b.south)),
        (2.0 * w + h, (b.west, b.south)),
    ];
    let ahead = |from: f64, to: f64| (to - from).rem_euclid(perim);

    let mut rings = Vec::new();
    let mut used = vec![false; pieces.len()];
    for first in 0..pieces.len() {
        if used[first] {
            continue;
        }
        let mut ring: Vec<Pt> = Vec::new();
        let mut cur = first;
        loop {
            used[cur] = true;
            ring.extend_from_slice(&pieces[cur].pts);
            let t = pieces[cur].exit;
            // Next piece clockwise along the edge from where this one leaves.
            let next = (0..pieces.len())
                .filter(|&j| j == first || !used[j])
                .min_by(|&a, &c| {
                    ahead(t, pieces[a].entry)
                        .partial_cmp(&ahead(t, pieces[c].entry))
                        .unwrap()
                });
            let Some(next) = next else { break };
            let dist = ahead(t, pieces[next].entry);
            let mut passed: Vec<(f64, Pt)> = corners
                .iter()
                .map(|&(ct, p)| (ahead(t, ct), p))
                .filter(|&(d, _)| d > 0.0 && d < dist)
                .collect();
            passed.sort_by(|a, c| a.0.partial_cmp(&c.0).unwrap());
            ring.extend(passed.into_iter().map(|(_, p)| p));
            if next == first {
                break;
            }
            cur = next;
        }
        if ring.len() >= 3 {
            ring.push(ring[0]);
            rings.push(ring);
        }
    }
    if rings.is_empty() && !islands.is_empty() {
        // Only islands in view: everything else is sea.
        rings.push(vec![
            (b.west, b.north),
            (b.east, b.north),
            (b.east, b.south),
            (b.west, b.south),
            (b.west, b.north),
        ]);
    }
    rings.extend(islands);
    rings
}

// ─── Host-provided source ──────────────────────────────────────────────────

/// Supplies basemap data for a box. Implemented by the host (the desktop app
/// fetches from the Overpass API and caches on disk). May block.
pub trait BasemapSource: Send + Sync {
    fn basemap(&self, request: &BasemapRequest) -> Option<Arc<Basemap>>;
}

static SOURCE: OnceLock<Box<dyn BasemapSource>> = OnceLock::new();

/// Register the host's basemap source. Only the first call takes effect.
pub fn set_basemap_source(source: Box<dyn BasemapSource>) {
    let _ = SOURCE.set(source);
}

/// The requested map, or `None` when no source is registered or the data
/// can't be had (offline, server busy).
pub fn basemap_for(request: &BasemapRequest) -> Option<Arc<Basemap>> {
    if !request.bbox.is_valid() {
        return None;
    }
    SOURCE.get()?.basemap(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx() -> GeoBox {
        GeoBox {
            south: 0.0,
            west: 0.0,
            north: 10.0,
            east: 10.0,
        }
    }

    fn ring_area(r: &[Pt]) -> f64 {
        r.windows(2)
            .map(|w| w[0].0 * w[1].1 - w[1].0 * w[0].1)
            .sum::<f64>()
            / 2.0
    }

    #[test]
    fn coastline_running_south_puts_sea_to_the_west() {
        // Heading south with water on the right: the west half is sea.
        let coast = vec![vec![(5.0, 12.0), (5.0, -2.0)]];
        let sea = sea_rings(coast, &bx());
        assert_eq!(sea.len(), 1);
        let area = ring_area(&sea[0]).abs();
        assert!((area - 50.0).abs() < 1e-9, "area {area}");
        assert!(sea[0].iter().all(|p| p.0 <= 5.0 + 1e-9), "{:?}", sea[0]);
    }

    #[test]
    fn coastline_running_north_puts_sea_to_the_east() {
        let coast = vec![vec![(5.0, -2.0), (5.0, 12.0)]];
        let sea = sea_rings(coast, &bx());
        assert_eq!(sea.len(), 1);
        assert!(sea[0].iter().all(|p| p.0 >= 5.0 - 1e-9), "{:?}", sea[0]);
        assert!((ring_area(&sea[0]).abs() - 50.0).abs() < 1e-9);
    }

    #[test]
    fn split_coastline_ways_are_joined_before_clipping() {
        let coast = vec![vec![(3.0, 5.0), (3.0, -2.0)], vec![(3.0, 12.0), (3.0, 5.0)]];
        let sea = sea_rings(coast, &bx());
        assert_eq!(sea.len(), 1);
        assert!((ring_area(&sea[0]).abs() - 30.0).abs() < 1e-9);
    }

    #[test]
    fn lone_island_makes_the_rest_of_the_box_sea() {
        // Counter-clockwise island (land on the left).
        let island = vec![(4.0, 4.0), (6.0, 4.0), (6.0, 6.0), (4.0, 6.0), (4.0, 4.0)];
        let sea = sea_rings(vec![island], &bx());
        assert_eq!(sea.len(), 2, "box plus the island hole");
        assert!((ring_area(&sea[0]).abs() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn no_coastline_means_no_sea() {
        assert!(sea_rings(Vec::new(), &bx()).is_empty());
    }

    #[test]
    fn parses_overpass_ways_and_multipolygons() {
        let json = r#"{"elements":[
          {"type":"way","tags":{"highway":"residential"},
           "geometry":[{"lat":1,"lon":1},{"lat":2,"lon":2}]},
          {"type":"way","tags":{"highway":"primary_link"},
           "geometry":[{"lat":1,"lon":1},{"lat":3,"lon":2}]},
          {"type":"way","tags":{"leisure":"park"},
           "geometry":[{"lat":1,"lon":1},{"lat":1,"lon":2},{"lat":2,"lon":2},{"lat":1,"lon":1}]},
          {"type":"way","tags":{"natural":"water"},
           "geometry":[{"lat":1,"lon":1},{"lat":1,"lon":2}]},
          {"type":"relation","tags":{"type":"multipolygon","natural":"water"},"members":[
            {"type":"way","role":"outer","geometry":[{"lat":5,"lon":5},{"lat":5,"lon":7},{"lat":7,"lon":7}]},
            {"type":"way","role":"outer","geometry":[{"lat":5,"lon":5},{"lat":7,"lon":5},{"lat":7,"lon":7}]}
          ]}
        ]}"#;
        let map = Basemap::from_overpass_json(json, &bx()).unwrap();
        let kinds: Vec<_> = map.features.iter().map(|f| f.kind).collect();
        assert_eq!(
            kinds,
            vec![
                FeatureKind::MinorRoad,
                FeatureKind::MajorRoad,
                FeatureKind::Park,
                // The unclosed water way is dropped; the relation's two
                // halves (one stored backwards) join into one ring.
                FeatureKind::Water,
            ]
        );
        let lake = &map.features[3];
        assert_eq!(lake.rings.len(), 1);
        assert!(is_closed(&lake.rings[0]));
    }

    #[test]
    fn detail_shrinks_as_the_box_grows() {
        let small = GeoBox {
            south: 47.60,
            west: -122.35,
            north: 47.65,
            east: -122.30,
        };
        assert_eq!(Detail::for_box(&small), Detail::Street);
        let big = GeoBox {
            south: 47.0,
            west: -123.0,
            north: 48.0,
            east: -122.0,
        };
        assert_eq!(Detail::for_box(&big), Detail::Region);
        let query = |b: &GeoBox| BasemapRequest::area(b).overpass_query();
        assert!(query(&small).contains("residential"));
        assert!(!query(&big).contains("residential"));
    }

    #[test]
    fn corridor_covers_the_route_but_not_the_box_around_it() {
        // A long diagonal: the box around it is mostly nowhere near it.
        let route: Vec<_> = (0..=400)
            .map(|i| (-72.5 + i as f64 * 0.001, 41.0 + i as f64 * 0.001))
            .collect();
        let req = BasemapRequest::along(&route, 600.0);
        assert!(
            route
                .iter()
                .all(|&p| req.corridor.iter().any(|b| b.contains(p)))
        );
        let covered: f64 = req.corridor.iter().map(GeoBox::area_km2).sum();
        assert!(covered < req.bbox.area_km2() / 5.0, "{covered}");
        assert_eq!(req.detail, Detail::Block);
        let q = req.overpass_query();
        assert_eq!(q.matches("[\"building\"]").count(), req.corridor.len());
        assert_eq!(q.matches("coastline").count(), 1);
        // A slightly different camera asks for the same map.
        assert_eq!(req.key(), BasemapRequest::along(&route, 640.0).key());
        assert_ne!(req.key(), BasemapRequest::along(&route[..200], 600.0).key());
    }

    #[test]
    fn timed_out_query_is_an_error_not_a_partial_map() {
        let json = r#"{"elements":[],"remark":"runtime error: Query timed out"}"#;
        assert!(Basemap::from_overpass_json(json, &bx()).is_err());
    }

    #[test]
    fn snapping_only_grows_the_box() {
        let b = GeoBox {
            south: 25.7712,
            west: -80.1404,
            north: 25.7899,
            east: -80.1201,
        };
        let s = b.snapped();
        assert!(s.south <= b.south && s.west <= b.west && s.north >= b.north && s.east >= b.east);
        assert_eq!(s.key(), "25.771_-80.141_25.790_-80.120");
    }
}
