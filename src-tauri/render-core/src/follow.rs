//! Follow camera for course plots: a tilted, heading-up map that moves with
//! the rider, like a game minimap.
//!
//! A flat course plot is one picture of the whole route. Here the rider stays
//! put near the bottom of the panel, the map turns so "ahead" is always up,
//! and the ground tips away toward the top edge. Every frame is drawn fresh
//! from vector paths through one perspective matrix.
//!
//! Ground units are pixels at the rider's position, so stroke widths in the
//! template mean what they say there and shrink with distance.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use skia_safe::{
    Canvas, Color, Matrix, Paint, PaintCap, PaintJoin, PaintStyle, Path, PathBuilder, PathFillType,
    Point, RRect, Rect, Typeface,
};

use crate::basemap::{ATTRIBUTION, Basemap, BasemapRequest, FeatureKind};
use crate::color::to_skia_color;
use crate::template::{BasemapConfig, FollowConfig, PlotConfig};

const M_PER_DEG_LAT: f64 = 110_574.0;
const M_PER_DEG_LON: f64 = 111_320.0;

/// Camera distance in panel heights. With the default 45° pitch, things at
/// the top edge come out at about 60% of their size at the rider.
const CAMERA_HEIGHTS: f64 = 2.0;

/// Half-length (metres) of the stretch of road the heading is read from.
/// Long enough to hide GPS wobble, short enough to turn with the rider.
const HEADING_WINDOW_M: f64 = 30.0;

/// The tilted view: ground (right, forward) relative to the rider → panel.
#[derive(Debug, Clone, Copy)]
struct Camera {
    w: f32,
    h: f32,
    /// Rider position in the panel.
    cx: f32,
    cy: f32,
    /// Vertical squash at the rider.
    squash: f64,
    /// How fast things shrink per ground pixel forward.
    persp: f64,
    px_per_m: f64,
}

impl Camera {
    fn new(cfg: &FollowConfig, w: f32, h: f32) -> Camera {
        let pitch = (cfg.pitch.unwrap_or(45.0) as f64)
            .clamp(0.0, 60.0)
            .to_radians();
        let anchor = cfg.anchor_y.unwrap_or(0.78).clamp(0.5, 0.95);
        let ahead_m = cfg.ahead.unwrap_or(400.0).clamp(50.0, 5000.0);
        let squash = pitch.cos();
        let persp = pitch.sin() / (CAMERA_HEIGHTS * h as f64);
        let cy = h * anchor;
        Camera {
            w,
            h,
            cx: w / 2.0,
            cy,
            squash,
            persp,
            px_per_m: cy as f64 / (squash - cy as f64 * persp) / ahead_m,
        }
    }

    /// Forward ground pixels that land on panel row `y`.
    fn forward_at(&self, y: f32) -> f64 {
        let up = (self.cy - y) as f64;
        up / (self.squash - up * self.persp)
    }

    /// Farthest ground point the panel can show, in ground pixels.
    fn reach(&self) -> f64 {
        [0.0, self.h]
            .into_iter()
            .map(|y| {
                let f = self.forward_at(y);
                let r = self.w as f64 / 2.0 * (1.0 + f * self.persp);
                r.hypot(f)
            })
            .fold(0.0, f64::max)
    }

    /// Ground paths (x east, y north, ground px) → panel, for a rider at
    /// `rider` facing `heading` (radians clockwise from north).
    fn matrix(&self, rider: (f64, f64), heading: f64) -> Matrix {
        let (s, c) = heading.sin_cos();
        // right = c·x − s·y − r0,  forward = s·x + c·y − f0
        let r0 = c * rider.0 - s * rider.1;
        let f0 = s * rider.0 + c * rider.1;
        let (cx, cy, k, q) = (self.cx as f64, self.cy as f64, self.persp, self.squash);
        let p = [k * s, k * c, 1.0 - k * f0];
        Matrix::new_all(
            (cx * p[0] + c) as f32,
            (cx * p[1] - s) as f32,
            (cx * p[2] - r0) as f32,
            (cy * p[0] - q * s) as f32,
            (cy * p[1] - q * c) as f32,
            (cy * p[2] + q * f0) as f32,
            p[0] as f32,
            p[1] as f32,
            p[2] as f32,
        )
    }

    /// Where a badge for the ground offset `d` (east, north, ground px) goes:
    /// on the spot when it is in view, else on the panel edge in its
    /// direction. Perspective keeps directions from the rider, so a badge
    /// slides onto the edge without a jump.
    fn badge_at(&self, d: (f64, f64), heading: f64) -> Point {
        let (s, c) = heading.sin_cos();
        let right = c * d.0 - s * d.1;
        let forward = s * d.0 + c * d.1;
        let w = 1.0 + forward * self.persp;
        let (dx, dy) = (right as f32, (-forward * self.squash) as f32);
        if dx == 0.0 && dy == 0.0 {
            return Point::new(self.cx, self.cy);
        }
        // Scale that brings the ray from the rider to the panel edge.
        let tx = match dx {
            v if v > 0.0 => (self.w - self.cx) / v,
            v if v < 0.0 => -self.cx / v,
            _ => f32::INFINITY,
        };
        let ty = match dy {
            v if v > 0.0 => (self.h - self.cy) / v,
            v if v < 0.0 => -self.cy / v,
            _ => f32::INFINITY,
        };
        let edge = tx.min(ty);
        let t = if w > 0.05 {
            edge.min((1.0 / w) as f32)
        } else {
            edge
        };
        Point::new(self.cx + dx * t, self.cy + dy * t)
    }
}

/// Map paths around one grid cell, in ground px relative to the cell center.
/// A cell's box reaches past the cell by the whole view, so a frame only ever
/// needs the one cell its rider is in and no seams can show.
#[derive(Clone)]
struct Layer {
    paths: Vec<Path>,
    color: Color,
    /// Shift on the panel, in pixels. Buildings stack copies to look solid.
    lift: f32,
}

/// Skia paths can move between threads but not be read from several at once.
/// Cloning one only bumps a reference count, so frames copy them out.
type Cell = OnceLock<Mutex<Vec<Layer>>>;

struct Streets {
    map: Arc<Basemap>,
    style: BasemapConfig,
    cells: HashMap<(i32, i32), Cell>,
}

pub struct FollowView {
    cfg: FollowConfig,
    basemap: Option<BasemapConfig>,
    camera: Camera,
    /// Cell edge in ground px; also how far a cell's paths extend past it.
    reach: f64,
    /// lon/lat the ground plane is centered on, and its lon shrink.
    origin: (f64, f64),
    cos_lat: f64,
    /// Route vertices in ground px, with their distance in metres.
    route: Vec<(f64, f64)>,
    route_distance: Vec<f64>,
    streets: Option<Streets>,
    credit_typeface: Option<Typeface>,
    route_color: Color,
    route_width: f32,
    x: f32,
    y: f32,
}

impl FollowView {
    /// `route` is the line to draw as (lon, lat); `whole_route` is the full
    /// ride, which the map is fetched for so trimming never refetches.
    pub fn build(
        config: &PlotConfig,
        cfg: &FollowConfig,
        route: &[(f64, f64)],
        route_distance: &[f64],
        whole_route: &[(f64, f64)],
        frame_distance: &[f64],
        fonts_dir: &str,
    ) -> Option<FollowView> {
        let n = route.len().min(route_distance.len());
        if n < 2 || config.width == 0 || config.height == 0 {
            return None;
        }
        let camera = Camera::new(cfg, config.width as f32, config.height as f32);
        let reach = camera.reach();
        let whole = if whole_route.is_empty() {
            route
        } else {
            whole_route
        };
        let fold = |f: fn(&(f64, f64)) -> f64| {
            whole
                .iter()
                .map(f)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                })
        };
        let (west, east) = fold(|p| p.0);
        let (south, north) = fold(|p| p.1);
        let origin = ((west + east) / 2.0, (south + north) / 2.0);
        let mut view = FollowView {
            cfg: cfg.clone(),
            basemap: config.basemap.as_deref().cloned(),
            camera,
            reach,
            origin,
            cos_lat: origin.1.to_radians().cos().max(0.01),
            route: Vec::new(),
            route_distance: route_distance[..n].to_vec(),
            streets: None,
            credit_typeface: None,
            route_color: to_skia_color(&config.line_color(), config.opacity),
            route_width: config.line_width(),
            x: config.x as f32,
            y: config.y as f32,
        };
        view.route = route[..n].iter().map(|&p| view.ground(p)).collect();

        if let Some(style) = &view.basemap {
            view.credit_typeface = crate::frame::load_typeface(
                style.attribution_font.as_deref().unwrap_or("Arial.ttf"),
                fonts_dir,
            );
            let request = BasemapRequest::along(whole, reach / camera.px_per_m);
            if let Some(map) = crate::basemap::basemap_for(&request) {
                let mut cells = HashMap::new();
                let mut last = f64::NAN;
                for &d in frame_distance {
                    if d != last {
                        cells.entry(view.cell_of(view.position(d))).or_default();
                        last = d;
                    }
                }
                view.streets = Some(Streets {
                    map,
                    style: style.clone(),
                    cells,
                });
            }
        }
        Some(view)
    }

    /// The template asks for streets but the map couldn't be had.
    pub fn is_missing_map(&self) -> bool {
        self.basemap.is_some() && self.streets.is_none()
    }

    fn ground(&self, (lon, lat): (f64, f64)) -> (f64, f64) {
        (
            (lon - self.origin.0) * self.cos_lat * M_PER_DEG_LON * self.camera.px_per_m,
            (lat - self.origin.1) * M_PER_DEG_LAT * self.camera.px_per_m,
        )
    }

    fn position(&self, distance: f64) -> (f64, f64) {
        let last = self.route.len() - 1;
        let d = distance.clamp(self.route_distance[0], self.route_distance[last]);
        let i = self
            .route_distance
            .partition_point(|&v| v < d)
            .clamp(1, last);
        let (d0, d1) = (self.route_distance[i - 1], self.route_distance[i]);
        let t = if d1 > d0 { (d - d0) / (d1 - d0) } else { 0.0 };
        let (a, b) = (self.route[i - 1], self.route[i]);
        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
    }

    /// Direction of travel, radians clockwise from north. Depends only on the
    /// distance ridden, so it can't spin while the rider is stopped.
    fn heading(&self, distance: f64) -> f64 {
        for window in [1.0, 3.0, 10.0].map(|k| k * HEADING_WINDOW_M) {
            let (mut e, mut n) = (0.0, 0.0);
            // Averaging chords of growing length weights the road nearest the
            // rider most, so corners ease in and out.
            for step in 1..=4 {
                let half = window * step as f64 / 4.0;
                let a = self.position(distance - half);
                let b = self.position(distance + half);
                let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-6);
                let weight = (len / (half * self.camera.px_per_m)).min(1.0);
                e += (b.0 - a.0) / len * weight;
                n += (b.1 - a.1) / len * weight;
            }
            if e.hypot(n) > 0.2 {
                return e.atan2(n);
            }
        }
        0.0
    }

    fn cell_of(&self, p: (f64, f64)) -> (i32, i32) {
        (
            (p.0 / self.reach).floor() as i32,
            (p.1 / self.reach).floor() as i32,
        )
    }

    fn cell_center(&self, cell: (i32, i32)) -> (f64, f64) {
        (
            (cell.0 as f64 + 0.5) * self.reach,
            (cell.1 as f64 + 0.5) * self.reach,
        )
    }

    pub fn draw(&self, canvas: &Canvas, distance: f64) {
        let rider = self.position(distance);
        let heading = self.heading(distance);
        let cam = &self.camera;
        let panel = Rect::from_wh(cam.w, cam.h);
        let radius = self
            .basemap
            .as_ref()
            .and_then(|b| b.radius)
            .unwrap_or(0.0)
            .max(0.0);
        let rounded = RRect::new_rect_xy(panel, radius, radius);

        canvas.save();
        canvas.translate((self.x, self.y));
        canvas.save();
        canvas.clip_rrect(rounded, skia_safe::ClipOp::Intersect, true);
        if let Some(style) = &self.basemap {
            self.draw_map(canvas, panel, style, rider, heading);
        }
        self.draw_route(canvas, distance, rider, heading);
        if let Some(style) = &self.basemap {
            self.draw_credit(canvas, style, radius);
        }
        canvas.restore();

        if let Some(style) = &self.basemap
            && let (Some(color), Some(width)) = (&style.border_color, style.border_width)
        {
            let mut p = fill(to_skia_color(color, None));
            p.set_style(PaintStyle::Stroke);
            p.set_stroke_width(width);
            canvas.draw_rrect(rounded, &p);
        }
        self.draw_badges(canvas, rider, heading);
        canvas.restore();
    }

    fn draw_map(
        &self,
        canvas: &Canvas,
        panel: Rect,
        style: &BasemapConfig,
        rider: (f64, f64),
        heading: f64,
    ) {
        // One layer for the whole map, so overlapping roads don't show
        // through each other when the panel is see-through.
        canvas.save_layer_alpha_f(panel, style.opacity.unwrap_or(1.0).clamp(0.0, 1.0));
        if let Some(land) = &style.land {
            canvas.draw_rect(panel, &fill(to_skia_color(land, None)));
        }
        if let Some(streets) = &self.streets {
            let cell = self.cell_of(rider);
            let center = self.cell_center(cell);
            let build = || self.build_cell(streets, center);
            let layers = match streets.cells.get(&cell) {
                Some(slot) => slot
                    .get_or_init(|| Mutex::new(build()))
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
                None => build(),
            };
            let m = self
                .camera
                .matrix((rider.0 - center.0, rider.1 - center.1), heading);
            for layer in &layers {
                canvas.save();
                canvas.translate((0.0, -layer.lift));
                canvas.concat(&m);
                let paint = fill(layer.color);
                for path in &layer.paths {
                    canvas.draw_path(path, &paint);
                }
                canvas.restore();
            }
        }
        canvas.restore();
    }

    /// The road ahead, from the rider until it first leaves the view. Stopping
    /// there keeps later laps and the way back from cluttering the map.
    fn draw_route(&self, canvas: &Canvas, distance: f64, rider: (f64, f64), heading: f64) {
        let mut pb = PathBuilder::new();
        pb.move_to((0.0, 0.0));
        let first = self.route_distance.partition_point(|&v| v <= distance);
        for p in &self.route[first.min(self.route.len())..] {
            let (e, n) = (p.0 - rider.0, p.1 - rider.1);
            pb.line_to((e as f32, n as f32));
            if e.hypot(n) > self.reach {
                break;
            }
        }
        let Some(path) = outline(&pb.snapshot(), self.route_width) else {
            return;
        };
        canvas.save();
        canvas.concat(&self.camera.matrix((0.0, 0.0), heading));
        canvas.draw_path(&path, &fill(self.route_color));
        canvas.restore();
    }

    fn draw_credit(&self, canvas: &Canvas, style: &BasemapConfig, radius: f32) {
        let Some(tf) = &self.credit_typeface else {
            return;
        };
        let size = style.attribution_size.unwrap_or(16.0).max(6.0);
        let font = skia_safe::Font::new(tf.clone(), size);
        let text_w = font.measure_str(ATTRIBUTION, None).0;
        let pad = size * 0.6 + radius * 0.3;
        let color = style.attribution_color.as_deref().unwrap_or("#ffffffb3");
        canvas.draw_str(
            ATTRIBUTION,
            (self.camera.w - pad - text_w, self.camera.h - pad),
            &font,
            &fill(to_skia_color(color, None)),
        );
    }

    // ─── Map paths ─────────────────────────────────────────────────────────

    fn build_cell(&self, streets: &Streets, center: (f64, f64)) -> Vec<Layer> {
        let style = &streets.style;
        let half = self.reach * 1.5;
        let mut areas: HashMap<FeatureKind, Vec<Path>> = HashMap::new();
        let mut lines: HashMap<FeatureKind, PathBuilder> = HashMap::new();
        let mut buildings = PathBuilder::new();

        for feature in &streets.map.features {
            let rings: Vec<Vec<(f64, f64)>> = feature
                .rings
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|&p| {
                            let g = self.ground(p);
                            (g.0 - center.0, g.1 - center.1)
                        })
                        .collect()
                })
                .collect();
            match feature.kind {
                FeatureKind::Building => {
                    for ring in rings.iter().filter(|r| touches(r, half)) {
                        add_polyline(&mut buildings, ring);
                    }
                }
                kind if kind.is_area() => {
                    let mut pb = PathBuilder::new();
                    pb.set_fill_type(PathFillType::EvenOdd);
                    for ring in &rings {
                        add_polyline(&mut pb, &clip_ring(ring, half));
                    }
                    let path = pb.snapshot();
                    if !path.is_empty() {
                        areas.entry(kind).or_default().push(path);
                    }
                }
                kind => {
                    let pb = lines.entry(kind).or_default();
                    for line in &rings {
                        add_line_near(pb, line, half);
                    }
                }
            }
        }

        let color = |hex: Option<&str>| hex.map(|h| to_skia_color(h, None));
        let road = style.road.as_deref().unwrap_or("#5d6275");
        let major = style.major_road.as_deref().unwrap_or(road);
        let highway = style.highway.as_deref().unwrap_or(major);
        let water = style.water.as_deref().unwrap_or("#2b5c8a");
        let park = style.park.as_deref().unwrap_or("#2f4a3a");
        let w = style.road_width.unwrap_or(8.0).max(0.5);

        let mut out = Vec::new();
        let mut push = |paths: Vec<Path>, hex: Option<&str>, lift: f32| {
            if let Some(color) = color(hex)
                && !paths.is_empty()
            {
                for p in &paths {
                    p.bounds(); // computed here, before threads share it
                }
                out.push(Layer { paths, color, lift });
            }
        };
        let mut area = |kind| areas.remove(&kind).unwrap_or_default();
        // Parks first: marine reserves cover open water and must not paint it.
        push(area(FeatureKind::Park), Some(park), 0.0);
        push(area(FeatureKind::Sea), Some(water), 0.0);
        push(area(FeatureKind::Water), Some(water), 0.0);

        let strokes = |kind: FeatureKind, width: f32| -> Vec<Path> {
            lines
                .get(&kind)
                .and_then(|pb| outline(&pb.snapshot(), width))
                .into_iter()
                .collect()
        };
        push(strokes(FeatureKind::River, w * 1.4), Some(water), 0.0);
        let roads = [
            (FeatureKind::Path, road, w * 0.35),
            (FeatureKind::MinorRoad, road, w),
            (FeatureKind::MajorRoad, major, w * 1.6),
            (FeatureKind::Highway, highway, w * 2.2),
        ];
        // All edges before all fills, so junctions open into each other.
        let edge = style.road_edge_width.unwrap_or(0.0).max(0.0);
        if edge > 0.0 {
            for (kind, _, width) in &roads[1..] {
                push(
                    strokes(*kind, width + edge * 2.0),
                    style.road_edge.as_deref(),
                    0.0,
                );
            }
        }
        for (kind, hex, width) in roads {
            push(strokes(kind, width), Some(hex), 0.0);
        }

        let block = vec![buildings.snapshot()];
        if !block[0].is_empty() {
            let side = style.building_side.as_deref().or(style.building.as_deref());
            let height = style.building_height.unwrap_or(0.0).max(0.0);
            if height > 0.0 {
                push(block.clone(), side, 0.0);
                push(block.clone(), side, height / 2.0);
            }
            push(block, style.building.as_deref(), height);
        }
        out
    }

    // ─── Badges ────────────────────────────────────────────────────────────

    fn draw_badges(&self, canvas: &Canvas, rider: (f64, f64), heading: f64) {
        let size = self.cfg.badge_size.unwrap_or(44.0).max(4.0);
        let dark = to_skia_color(self.cfg.badge_color.as_deref().unwrap_or("#1b1b1d"), None);
        let light = to_skia_color(
            self.cfg.badge_icon_color.as_deref().unwrap_or("#ffffff"),
            None,
        );

        if self.cfg.north.unwrap_or(true) {
            let far = self.reach * 100.0;
            let at = self.camera.badge_at((0.0, far), heading);
            let r = size * 0.42;
            canvas.draw_circle(at, r, &fill(dark));
            // Drawn rather than typeset, so it needs no font.
            let (hw, hh) = (r * 0.34, r * 0.46);
            let mut pb = PathBuilder::new();
            pb.move_to((at.x - hw, at.y + hh));
            pb.line_to((at.x - hw, at.y - hh));
            pb.line_to((at.x + hw, at.y + hh));
            pb.line_to((at.x + hw, at.y - hh));
            let mut p = fill(light);
            p.set_style(PaintStyle::Stroke);
            p.set_stroke_width(r * 0.26);
            p.set_stroke_join(PaintJoin::Bevel);
            canvas.draw_path(&pb.snapshot(), &p);
        }

        if let Some(color) = &self.cfg.destination_color {
            let end = self.route[self.route.len() - 1];
            let at = self
                .camera
                .badge_at((end.0 - rider.0, end.1 - rider.1), heading);
            self.draw_destination(canvas, at, size * 1.25, to_skia_color(color, None), dark);
        }

        // Rider: a navigation arrow. The map turns, so it always points up.
        let (x, y, r) = (self.camera.cx, self.camera.cy, size / 2.0);
        canvas.draw_circle((x, y), r, &fill(dark));
        let mut pb = PathBuilder::new();
        pb.move_to((x, y - r * 0.62));
        pb.line_to((x + r * 0.5, y + r * 0.48));
        pb.line_to((x, y + r * 0.22));
        pb.line_to((x - r * 0.5, y + r * 0.48));
        pb.close();
        canvas.draw_path(&pb.snapshot(), &fill(light));
    }

    /// Finish badge: a checkered flag on a disc inside a broken target ring.
    fn draw_destination(&self, canvas: &Canvas, at: Point, size: f32, color: Color, dark: Color) {
        let r = size / 2.0;
        let mut ring = fill(self.route_color);
        ring.set_style(PaintStyle::Stroke);
        ring.set_stroke_width(size * 0.11);
        let outer = r * 1.42;
        let oval = Rect::from_xywh(at.x - outer, at.y - outer, outer * 2.0, outer * 2.0);
        for quarter in 0..4 {
            let mid = quarter as f32 * 90.0;
            canvas.draw_arc(oval, mid - 27.0, 54.0, false, &ring);
        }

        canvas.draw_circle(at, r, &fill(color));
        let mut rim = fill(dark);
        rim.set_style(PaintStyle::Stroke);
        rim.set_stroke_width(size * 0.07);
        canvas.draw_circle(at, r, &rim);

        let unit = r * 0.27;
        let (left, top) = (at.x - unit * 1.6, at.y - unit * 2.1);
        let ink = fill(dark);
        canvas.draw_rect(
            Rect::from_xywh(left - unit * 0.45, top, unit * 0.45, unit * 4.2),
            &ink,
        );
        for row in 0..3 {
            for col in 0..4 {
                let paint = if (row + col) % 2 == 0 {
                    ink.clone()
                } else {
                    fill(Color::WHITE)
                };
                let cell = Rect::from_xywh(
                    left + col as f32 * unit * 0.9,
                    top + row as f32 * unit * 0.9,
                    unit * 0.9,
                    unit * 0.9,
                );
                canvas.draw_rect(cell, &paint);
            }
        }
    }
}

/// How far badges on the panel edge stick out past it.
pub fn badge_overhang(cfg: &FollowConfig) -> f32 {
    cfg.badge_size.unwrap_or(44.0).max(4.0)
}

fn fill(color: Color) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_color(color);
    p
}

/// Turn a line into the filled shape of its stroke, so the perspective
/// narrows it with distance.
fn outline(line: &Path, width: f32) -> Option<Path> {
    let mut p = fill(Color::BLACK);
    p.set_style(PaintStyle::Stroke);
    p.set_stroke_width(width);
    p.set_stroke_cap(PaintCap::Round);
    p.set_stroke_join(PaintJoin::Round);
    let mut out = Path::default();
    let ok = skia_safe::path_utils::fill_path_with_paint(line, &p, &mut out, None, None);
    (ok && !out.is_empty()).then_some(out)
}

fn add_polyline(pb: &mut PathBuilder, pts: &[(f64, f64)]) {
    for (i, p) in pts.iter().enumerate() {
        let p = (p.0 as f32, p.1 as f32);
        if i == 0 {
            pb.move_to(p);
        } else {
            pb.line_to(p);
        }
    }
}

fn touches(pts: &[(f64, f64)], half: f64) -> bool {
    let outside = |f: &dyn Fn(&(f64, f64)) -> bool| pts.iter().all(f);
    !(pts.is_empty()
        || outside(&|p| p.0 < -half)
        || outside(&|p| p.0 > half)
        || outside(&|p| p.1 < -half)
        || outside(&|p| p.1 > half))
}

/// Add only the stretches of a line that come near the ±`half` box.
fn add_line_near(pb: &mut PathBuilder, line: &[(f64, f64)], half: f64) {
    let mut drawing = false;
    for seg in line.windows(2) {
        if touches(seg, half) {
            if !drawing {
                pb.move_to((seg[0].0 as f32, seg[0].1 as f32));
            }
            pb.line_to((seg[1].0 as f32, seg[1].1 as f32));
        }
        drawing = touches(seg, half);
    }
}

/// Clip a closed ring to the ±`half` box (Sutherland–Hodgman). Edges it adds
/// run along the box, which lies outside anything a frame shows.
fn clip_ring(ring: &[(f64, f64)], half: f64) -> Vec<(f64, f64)> {
    if !touches(ring, half) {
        return Vec::new();
    }
    let mut pts = ring.to_vec();
    for (axis, sign) in [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0)] {
        // Positive inside, zero on the edge.
        let inside = |p: &(f64, f64)| half - sign * if axis == 0 { p.0 } else { p.1 };
        let mut next = Vec::with_capacity(pts.len() + 4);
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let (da, db) = (inside(&a), inside(&b));
            if da >= 0.0 {
                next.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                next.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        pts = next;
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Camera {
        Camera::new(&FollowConfig::default(), 800.0, 450.0)
    }

    #[test]
    fn the_road_ahead_runs_from_the_rider_to_the_top_edge() {
        let cam = camera();
        for heading in [0.0, 1.0, 3.0, -2.0f64] {
            let m = cam.matrix((70.0, -30.0), heading);
            let at_rider = m.map_point((70.0, -30.0));
            assert!((at_rider - Point::new(cam.cx, cam.cy)).length() < 0.05);
            // 400 m (the default) straight ahead lands on the top edge.
            let f = 400.0 * cam.px_per_m;
            let ahead = (70.0 + f * heading.sin(), -30.0 + f * heading.cos());
            let top = m.map_point((ahead.0 as f32, ahead.1 as f32));
            assert!((top - Point::new(cam.cx, 0.0)).length() < 0.2, "{top:?}");
        }
    }

    #[test]
    fn heading_north_keeps_east_on_the_right() {
        let m = camera().matrix((0.0, 0.0), 0.0);
        assert!(m.map_point((50.0, 0.0)).x > camera().cx);
    }

    #[test]
    fn badges_sit_on_the_spot_in_view_and_on_the_edge_out_of_view() {
        let cam = camera();
        let m = cam.matrix((0.0, 0.0), 0.4);
        let near = cam.badge_at((30.0, 80.0), 0.4);
        assert!((near - m.map_point((30.0, 80.0))).length() < 0.05);
        // North while riding south: the bottom edge, straight below.
        let north = cam.badge_at((0.0, 1e6), std::f64::consts::PI);
        assert!((north - Point::new(cam.cx, cam.h)).length() < 0.05);
        let left = cam.badge_at((-1e6, 0.0), 0.0);
        assert!((left - Point::new(0.0, cam.cy)).length() < 0.05);
    }

    #[test]
    fn rings_are_cut_at_the_box() {
        let big = [(-9.0, -9.0), (9.0, -9.0), (9.0, 0.0), (-9.0, 0.0)];
        let cut = clip_ring(&big, 5.0);
        assert!(cut.iter().all(|p| p.0.abs() <= 5.0 && p.1.abs() <= 5.0));
        let area = (0..cut.len())
            .map(|i| {
                let (a, b) = (cut[i], cut[(i + 1) % cut.len()]);
                a.0 * b.1 - b.0 * a.1
            })
            .sum::<f64>()
            / 2.0;
        assert!((area.abs() - 50.0).abs() < 1e-9, "{area}");
        assert!(clip_ring(&[(6.0, 6.0), (8.0, 6.0), (8.0, 8.0)], 5.0).is_empty());
    }
}
