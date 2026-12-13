use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, Visitor};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Template {
    pub scene: SceneConfig,
    #[serde(default, deserialize_with = "null_seq_as_default")]
    pub elements: Vec<Element>,
}

/// `#[serde(default)]` covers a missing key but NOT an explicit `null`
/// (which errors with "invalid type: null, expected a sequence").
/// Templates are user-editable / community-sourced, so treat an explicit
/// `null` array the same as absent → empty.
fn null_seq_as_default<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

/// Accepts an integer or a finite float (rounded to nearest) for integer
/// fields. Hand-edited and AI-generated templates often write `20.0` or
/// `20.4` where an integer is expected; out-of-range values still error.
struct FlexibleIntVisitor<T>(PhantomData<T>);

impl<'de, T> Visitor<'de> for FlexibleIntVisitor<T>
where
    T: TryFrom<i64> + TryFrom<u64>,
{
    type Value = T;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(
            formatter,
            "an integer or finite number within {} range",
            std::any::type_name::<T>()
        )
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<T, E> {
        T::try_from(v).map_err(|_| E::invalid_value(de::Unexpected::Signed(v), &self))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<T, E> {
        T::try_from(v).map_err(|_| E::invalid_value(de::Unexpected::Unsigned(v), &self))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<T, E> {
        let rounded = v.round();
        // i64 bounds as f64; anything outside (or NaN/inf) can't fit an i32/u32 anyway.
        if !(rounded >= i64::MIN as f64 && rounded < i64::MAX as f64) {
            return Err(E::invalid_value(de::Unexpected::Float(v), &self));
        }
        T::try_from(rounded as i64).map_err(|_| E::invalid_value(de::Unexpected::Float(v), &self))
    }
}

struct Flexible<T>(T);

impl<'de, T> Deserialize<'de> for Flexible<T>
where
    T: TryFrom<i64> + TryFrom<u64>,
{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer
            .deserialize_any(FlexibleIntVisitor(PhantomData))
            .map(Flexible)
    }
}

/// `deserialize_with` for integer fields: see [`FlexibleIntVisitor`].
fn deserialize_flexible<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: TryFrom<i64> + TryFrom<u64>,
{
    Flexible::deserialize(deserializer).map(|f| f.0)
}

/// `deserialize_with` for optional integer fields (pair with `#[serde(default)]`).
fn deserialize_flexible_opt<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: TryFrom<i64> + TryFrom<u64>,
{
    Ok(Option::<Flexible<T>>::deserialize(deserializer)?.map(|f| f.0))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneConfig {
    #[serde(deserialize_with = "deserialize_flexible")]
    pub width: u32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub height: u32,
    #[serde(default = "default_fps", deserialize_with = "deserialize_flexible")]
    pub fps: u32,
    pub font_size: Option<f32>,
    pub font: Option<String>,
    pub overlay_filename: Option<String>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    /// Time-lapse output length in seconds. When set, the whole trimmed ride
    /// window (`start`..`end`) is compressed into this many seconds of video
    /// instead of playing at real time — the basis of the ride-summary flyover.
    /// Absent = real time (output length equals the window). Ignored on
    /// stitched exports, where the footage can't be sped up to match.
    pub target_duration: Option<f64>,
    #[serde(default, deserialize_with = "deserialize_flexible_opt")]
    pub decimal_rounding: Option<i32>,
    pub color: Option<String>,
    pub opacity: Option<f32>,
    /// Stable element ids in back-to-front draw order. Unknown/missing ids are
    /// ignored; elements absent from the list fall back to array order.
    pub layers: Option<Vec<String>>,
    /// Named groups of elements for list organisation and bulk repositioning.
    /// Render pipeline ignores this field entirely.
    #[serde(default)]
    pub groups: Vec<GroupConfig>,
    /// Named color variables. Elements reference them as `"$varname"` in any
    /// color field; a pre-pass resolves them before rendering.
    #[serde(default)]
    pub vars: HashMap<String, String>,
    /// Scene-wide unit system: `"metric"` (default) or `"imperial"`. A pre-pass
    /// (`Template::apply_scene_units`) fills this into any value/meter/gauge
    /// element (and plot point label) that hasn't set an explicit `unit`, so a
    /// single toggle flips every unit-bearing readout. Elements with an explicit
    /// unit override the scene system.
    pub units: Option<String>,
    /// App-wide compound-unit style: when `true`, drop the `/` separator so
    /// compound speed units render compactly (`"km/h"`→`"kmh"`, `"m/s"`→`"ms"`);
    /// units without a separator are unaffected. Injected from the editor's
    /// Settings like `units`; a pre-pass (`Template::apply_compact_units`) fans
    /// it out to value/plot readouts, and unit labels read it directly.
    pub compact_units: Option<bool>,
    /// How much of the ride plots draw when the overlay is trimmed: "overlay"
    /// (default) or "activity". Injected from the editor's timeline switch like
    /// `units`; a pre-pass (`Template::apply_plot_scope`) fills it into every
    /// plot that hasn't set its own `scope`.
    pub plot_scope: Option<String>,
    /// Rider weight in kg, used only to compute the `power_to_weight` (W/kg)
    /// metric at render time. `#[serde(skip)]` is deliberate and load-bearing:
    /// weight is sensitive personal data, so it must never be serialized into a
    /// saved/shared template nor read back from one. It is supplied per render
    /// call from a local-only editor setting and set on the scene after parsing.
    #[serde(skip)]
    pub rider_weight_kg: Option<f32>,
    /// Start/finish line for lap counting (crits). When set, a pre-pass counts
    /// GPS crossings of the gate and the `lap` / `laps_to_go` / `lap_fraction`
    /// metrics become live. One gate per scene — every lap element shares it.
    pub lap_gate: Option<LapGateConfig>,
}

/// Start/finish gate for lap counting, expressed as two moments on the ride
/// timeline (the editor's dual race-playhead bar). The rider is on the line at
/// `start`, so that GPS position becomes the gate point; a lap is counted each
/// time the rider re-enters `radius` metres of it after having left it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LapGateConfig {
    /// Ride time (seconds from activity start) of the race start — the moment
    /// the rider crosses the line for lap 1. Defines the gate position;
    /// crossings before this (warm-up laps) don't count.
    pub start: f64,
    /// Ride time of the race finish (the final crossing). Crossings after this
    /// are cooldown and don't count. Absent = end of activity.
    pub end: Option<f64>,
    /// Detection radius in metres around the gate point (default 25).
    pub radius: Option<f64>,
    /// Total race laps for `laps_to_go` / `lap_fraction`. Absent = auto:
    /// every gate crossing between `start` and `end`.
    #[serde(default, deserialize_with = "deserialize_flexible_opt")]
    pub total_laps: Option<u32>,
}

/// A named collection of element IDs used for list organisation and bulk
/// drag in the editor. Has no effect on rendering.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupConfig {
    pub id: String,
    pub name: String,
    pub element_ids: Vec<String>,
    /// Editor-only: present the group as one widget (a composite) with a
    /// compact panel instead of its individual elements. Rendering ignores it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub composite: bool,
}

/// Pins an element's position to a point on another element's bounding box.
/// A pre-pass (`Template::resolve_anchors`) rewrites the element's `x`/`y`
/// before rendering, so anchored elements track their target automatically.
/// Targets must be box elements (plot/meter/gauge/rect/image) — text bounds
/// vary per frame and can't be anchored to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnchorConfig {
    /// Id of the target element whose box supplies the anchor point.
    pub target: String,
    /// Point on the target box: "center" (default), "top-left", "top",
    /// "top-right", "left", "right", "bottom-left", "bottom", "bottom-right".
    pub point: Option<String>,
    /// For box elements: which point of *this* element lands on the target
    /// point. Default "center". Text elements ignore this — their glyph
    /// placement around the resolved point follows `text_align` /
    /// `vertical_align` instead.
    pub self_point: Option<String>,
    /// Offset in template px applied after the anchor point is resolved.
    pub offset_x: Option<f32>,
    pub offset_y: Option<f32>,
}

/// Fractional position of a named anchor point within a unit box.
fn point_frac(name: &str) -> (f32, f32) {
    match name {
        "top-left" => (0.0, 0.0),
        "top" => (0.5, 0.0),
        "top-right" => (1.0, 0.0),
        "left" => (0.0, 0.5),
        "right" => (1.0, 0.5),
        "bottom-left" => (0.0, 1.0),
        "bottom" => (0.5, 1.0),
        "bottom-right" => (1.0, 1.0),
        _ => (0.5, 0.5), // "center" and anything unrecognised
    }
}

fn default_fps() -> u32 {
    30
}

/// A single overlay element. Internally tagged by `type`; every variant's
/// config carries a stable `id` used for z-order (elements array order) and
/// frontend selection. Adding a new graphic = one new variant + one
/// `OverlayElement` impl (see frame.rs) + one `scale` arm.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Element {
    Label(LabelConfig),
    Value(ValueConfig),
    Plot(PlotConfig),
    Meter(MeterConfig),
    Gauge(GaugeConfig),
    Rect(RectConfig),
    Image(ImageConfig),
}

impl Element {
    pub fn id(&self) -> &str {
        match self {
            Element::Label(c) => &c.id,
            Element::Value(c) => &c.id,
            Element::Plot(c) => &c.id,
            Element::Meter(c) => &c.id,
            Element::Gauge(c) => &c.id,
            Element::Rect(c) => &c.id,
            Element::Image(c) => &c.id,
        }
    }

    /// Scale every spatial field by `factor`. Each variant owns the knowledge
    /// of which of its fields are spatial — non-spatial fields (colors, fonts,
    /// opacity, units, decimal_rounding, fractional margins) are
    /// resolution-independent and left untouched. The editor's composite Size
    /// control mirrors this field list (`SPATIAL` in app/src/lib/composites.js)
    /// — keep the two in sync.
    pub fn scale(&mut self, factor: f64) {
        let f32f = factor as f32;
        match self {
            Element::Label(c) => {
                c.x = (c.x as f64 * factor).round() as i32;
                c.y = (c.y as f64 * factor).round() as i32;
                c.font_size = c.font_size.map(|v| v * f32f);
                c.letter_spacing = c.letter_spacing.map(|v| v * f32f);
                scale_anchor(&mut c.anchor, f32f);
            }
            Element::Value(c) => {
                c.x = (c.x as f64 * factor).round() as i32;
                c.y = (c.y as f64 * factor).round() as i32;
                c.font_size = c.font_size.map(|v| v * f32f);
                c.outline_width = c.outline_width.map(|v| v * f32f);
                scale_anchor(&mut c.anchor, f32f);
            }
            Element::Plot(c) => {
                c.x = (c.x as f64 * factor).round() as i32;
                c.y = (c.y as f64 * factor).round() as i32;
                c.width = (c.width as f64 * factor).round() as u32;
                c.height = (c.height as f64 * factor).round() as u32;
                if let Some(line) = c.line.as_mut() {
                    line.width = line.width.map(|v| v * f32f);
                }
                if let Some(pl) = c.point_label.as_mut() {
                    pl.font_size = pl.font_size.map(|v| v * f32f);
                    pl.x_offset = pl.x_offset.map(|v| v * f32f);
                    pl.y_offset = pl.y_offset.map(|v| v * f32f);
                }
                if let Some(p) = c.point.as_mut() {
                    p.weight = p.weight.map(|v| v * f32f);
                    p.edge_width = p.edge_width.map(|v| v * f32f);
                }
                if let Some(points) = c.points.as_mut() {
                    for p in points {
                        p.weight = p.weight.map(|v| v * f32f);
                        p.edge_width = p.edge_width.map(|v| v * f32f);
                    }
                }
                if let Some(markers) = c.markers.as_mut() {
                    for marker in markers {
                        marker.width = marker.width.map(|v| v * f32f);
                        marker.height = marker.height.map(|v| v * f32f);
                    }
                }
                if let Some(b) = c.basemap.as_mut() {
                    b.road_width = b.road_width.map(|v| v * f32f);
                    b.radius = b.radius.map(|v| v * f32f);
                    b.attribution_size = b.attribution_size.map(|v| v * f32f);
                    b.road_edge_width = b.road_edge_width.map(|v| v * f32f);
                    b.building_height = b.building_height.map(|v| v * f32f);
                    b.border_width = b.border_width.map(|v| v * f32f);
                }
                if let Some(f) = c.follow.as_mut() {
                    f.badge_size = f.badge_size.map(|v| v * f32f);
                }
            }
            Element::Meter(c) => {
                c.x = (c.x as f64 * factor).round() as i32;
                c.y = (c.y as f64 * factor).round() as i32;
                c.width = (c.width as f64 * factor).round() as u32;
                c.height = (c.height as f64 * factor).round() as u32;
                c.radius = c.radius.map(|v| v * f32f);
                c.gap = c.gap.map(|v| v * f32f);
                c.border_width = c.border_width.map(|v| v * f32f);
                c.scale_font_size = c.scale_font_size.map(|v| v * f32f);
                c.scale_offset = c.scale_offset.map(|v| v * f32f);
                c.scale_tick_length = c.scale_tick_length.map(|v| v * f32f);
                c.scale_tick_width = c.scale_tick_width.map(|v| v * f32f);
            }
            Element::Gauge(c) => {
                c.x = (c.x as f64 * factor).round() as i32;
                c.y = (c.y as f64 * factor).round() as i32;
                c.width = (c.width as f64 * factor).round() as u32;
                c.height = (c.height as f64 * factor).round() as u32;
                c.arc_width = c.arc_width.map(|v| v * f32f);
                c.needle_width = c.needle_width.map(|v| v * f32f);
                c.cap_radius = c.cap_radius.map(|v| v * f32f);
                c.background_margin = c.background_margin.map(|v| v * f32f);
            }
            Element::Rect(c) => {
                c.x = (c.x as f64 * factor).round() as i32;
                c.y = (c.y as f64 * factor).round() as i32;
                c.width = (c.width as f64 * factor).round() as u32;
                c.height = (c.height as f64 * factor).round() as u32;
                c.radius = c.radius.map(|v| v * f32f);
                c.border_width = c.border_width.map(|v| v * f32f);
                scale_anchor(&mut c.anchor, f32f);
            }
            Element::Image(c) => {
                c.x = (c.x as f64 * factor).round() as i32;
                c.y = (c.y as f64 * factor).round() as i32;
                c.width = (c.width as f64 * factor).round() as u32;
                c.height = (c.height as f64 * factor).round() as u32;
                scale_anchor(&mut c.anchor, f32f);
            }
        }
    }

    pub fn anchor(&self) -> Option<&AnchorConfig> {
        match self {
            Element::Label(c) => c.anchor.as_ref(),
            Element::Value(c) => c.anchor.as_ref(),
            Element::Rect(c) => c.anchor.as_ref(),
            Element::Image(c) => c.anchor.as_ref(),
            _ => None,
        }
    }

    /// Static bounding box usable as an anchor target, or `None` for text
    /// elements whose bounds vary per frame.
    fn anchor_box(&self) -> Option<(f32, f32, f32, f32)> {
        match self {
            Element::Plot(c) => Some((c.x as f32, c.y as f32, c.width as f32, c.height as f32)),
            Element::Meter(c) => Some((c.x as f32, c.y as f32, c.width as f32, c.height as f32)),
            Element::Gauge(c) => Some((c.x as f32, c.y as f32, c.width as f32, c.height as f32)),
            Element::Rect(c) => Some((c.x as f32, c.y as f32, c.width as f32, c.height as f32)),
            Element::Image(c) => Some((c.x as f32, c.y as f32, c.width as f32, c.height as f32)),
            _ => None,
        }
    }

    /// Place this element so its anchor reference lands on point `(px, py)`.
    /// Text elements treat the point as their (x, y) origin — `text_align` /
    /// `vertical_align` position the glyphs around it. Box elements offset by
    /// `self_point` (default center) against their own size.
    fn place_at(&mut self, px: f32, py: f32, self_point: Option<&str>) {
        let (x, y) = match self {
            Element::Label(_) | Element::Value(_) => (px, py),
            _ => {
                let (_, _, w, h) = self.anchor_box().unwrap_or((0.0, 0.0, 0.0, 0.0));
                let (fx, fy) = point_frac(self_point.unwrap_or("center"));
                (px - w * fx, py - h * fy)
            }
        };
        let (x, y) = (x.round() as i32, y.round() as i32);
        match self {
            Element::Label(c) => (c.x, c.y) = (x, y),
            Element::Value(c) => (c.x, c.y) = (x, y),
            Element::Rect(c) => (c.x, c.y) = (x, y),
            Element::Image(c) => (c.x, c.y) = (x, y),
            _ => {}
        }
    }
}

fn scale_anchor(anchor: &mut Option<AnchorConfig>, factor: f32) {
    if let Some(a) = anchor {
        a.offset_x = a.offset_x.map(|v| v * factor);
        a.offset_y = a.offset_y.map(|v| v * factor);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelConfig {
    pub id: String,
    /// Defaults to empty so a `unit_of` label can omit static text —
    /// `apply_unit_labels` fills it from the active unit system at load.
    #[serde(default)]
    pub text: String,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub x: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub y: i32,
    pub font_size: Option<f32>,
    /// Additional tracking between characters in px. Default 0.
    pub letter_spacing: Option<f32>,
    pub font: Option<String>,
    pub italic: Option<bool>,
    pub color: Option<String>,
    pub opacity: Option<f32>,
    #[serde(default, deserialize_with = "deserialize_flexible_opt")]
    pub decimal_rounding: Option<i32>,
    /// Horizontal alignment relative to x. "left" (default) | "center" | "right".
    pub text_align: Option<String>,
    /// Vertical alignment relative to y. "baseline" (default) | "top" |
    /// "middle" | "bottom". "middle" centers on cap height, which optically
    /// centers digits and stays stable as the text changes per frame.
    pub vertical_align: Option<String>,
    /// When set to a metric attribute (`"speed"`, `"distance"`, `"elevation"`,
    /// `"temperature"`), the label renders that metric's unit label under the
    /// active unit system (e.g. "mph"→"km/h" when the scene flips to metric)
    /// instead of `text`. `Template::apply_unit_labels` overwrites `text` from
    /// this at load, so a standalone "mph"/"mi" caption tracks the settings
    /// toggle rather than being frozen static text.
    pub unit_of: Option<String>,
    /// Explicit unit override for a `unit_of` label. Left unset, the label
    /// follows `scene.units` (filled by `apply_scene_units`), matching the Auto
    /// behaviour of value/meter/gauge elements.
    pub unit: Option<String>,
    pub anchor: Option<AnchorConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValueConfig {
    pub id: String,
    pub value: String,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub x: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub y: i32,
    pub font_size: Option<f32>,
    pub font: Option<String>,
    pub italic: Option<bool>,
    pub color: Option<String>,
    pub opacity: Option<f32>,
    /// Outline around the glyphs, so light text stays readable on any footage.
    /// `outline_width` is how far it extends past the letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_width: Option<f32>,
    pub unit: Option<String>,
    /// Compound-unit style for an "auto" suffix, filled from `scene.compact_units`
    /// by `apply_compact_units` (see [`SceneConfig::compact_units`]).
    pub compact_units: Option<bool>,
    /// Manual suffix text, used when `suffix_mode` is "custom" (or absent, for
    /// back-compat with templates authored before `suffix_mode` existed).
    pub suffix: Option<String>,
    /// How to derive the value's trailing suffix: "none", "auto" (unit-derived,
    /// tracks the unit picker — e.g. " km"/" mi", " W", " bpm"), or "custom"
    /// (use `suffix` verbatim). When absent, falls back to custom-if-`suffix`-
    /// present-else-none so existing templates render unchanged.
    pub suffix_mode: Option<String>,
    /// Render digits at a uniform (tabular) advance so a value that changes each
    /// frame — a running counter, a clock — doesn't reflow: every digit occupies
    /// the width of the widest digit, so the number and any trailing suffix stay
    /// put. Non-digit glyphs keep their natural width. Default false (proportional
    /// figures), so existing templates are unchanged.
    pub tabular_figures: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_flexible_opt")]
    pub decimal_rounding: Option<i32>,
    pub hours_offset: Option<f32>,
    pub time_format: Option<String>,
    /// IANA timezone name (e.g. "America/Los_Angeles"). When present, the
    /// frontend computes `hours_offset` from this name + the activity's start
    /// time so DST is handled automatically. Rust rendering uses `hours_offset`.
    pub time_timezone: Option<String>,
    /// Use 12-hour clock for "hh:mm:ss" / "hh:mm" formats. Default false (24-hour).
    pub time_12h: Option<bool>,
    /// Show AM/PM suffix when `time_12h` is true. Default false.
    pub time_ampm: Option<bool>,
    /// For `value: "distance"` — which reference point to measure from/to.
    /// Options: "overlay_start" (default), "activity_start", "overlay_end", "activity_end",
    /// "until_custom" (distance until a custom point), "since_custom" (distance since a custom point).
    pub distance_reference: Option<String>,
    /// For `distance_reference: "until_custom"` or `"since_custom"` — the reference distance in the
    /// element's display unit (km, mi, or m per `unit`). Converted to metres at render time.
    pub distance_target: Option<f64>,
    /// For `value: "time"` — which reference point to measure from/to.
    /// Options: "overlay_start" (default), "activity_start", "overlay_end", "activity_end",
    /// "until_custom", "since_custom", "time_of_day" (wall-clock time, requires GPS timestamps).
    pub time_reference: Option<String>,
    /// For `time_reference: "until_custom"` or `"since_custom"` — the reference time in seconds.
    pub time_target: Option<f64>,
    /// For summary metrics (`total_distance`, `elevation_gain`, `avg_speed`, …):
    /// which window to aggregate over. "activity" (default, whole ride) or
    /// "overlay" (the trimmed segment being rendered). Ignored by live metrics.
    pub summary_scope: Option<String>,
    /// Horizontal alignment relative to x. "left" (default) | "center" | "right".
    pub text_align: Option<String>,
    /// Vertical alignment relative to y. "baseline" (default) | "top" |
    /// "middle" | "bottom". "middle" centers on cap height, which optically
    /// centers digits and stays stable as the text changes per frame.
    pub vertical_align: Option<String>,
    pub anchor: Option<AnchorConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotConfig {
    pub id: String,
    pub value: String,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub x: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub y: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub width: u32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub height: u32,
    pub dpi: Option<f32>,
    pub color: Option<String>,
    pub opacity: Option<f32>,
    pub line: Option<LineConfig>,
    pub fill: Option<FillConfig>,
    /// Color plot segments by a second attribute (e.g. gradient) using
    /// ordered value bands — Tour-de-France-style climb profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_by: Option<ColorByConfig>,
    pub margin: Option<f64>,
    /// Single position marker for the current-value dot (preferred schema).
    pub point: Option<PointConfig>,
    /// Legacy: a list of markers — only the first entry is used. Kept for
    /// backward-compat with user templates authored before the schema change;
    /// new saves always write `point` instead. See `effective_point()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<PointConfig>>,
    pub markers: Option<Vec<CourseMarkerConfig>>,
    pub point_label: Option<PointLabelConfig>,
    pub rotation: Option<f32>,
    /// X-axis basis for non-course scalar plots: "time" (default; evenly spaced
    /// samples) or "distance" (horizontal position = distance travelled).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<String>,
    /// How much of the ride the plot draws: "overlay" (just the trimmed window
    /// being rendered) or "activity" (the whole ride, with the position marker
    /// moving through the trimmed part of it). Absent = `scene.plot_scope`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Course plots only: draw real streets, water and parks from
    /// OpenStreetMap under the route, like a game minimap. Needs the host to
    /// supply map data (the desktop app fetches and caches it); without it
    /// the plot draws as if this were absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basemap: Option<Box<BasemapConfig>>,
    /// Course plots only: instead of the whole route from above, show the road
    /// just ahead on a tilted map that moves and turns with the rider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<Box<FollowConfig>>,
}

/// Follow camera of a course plot (see `follow.rs`). `line` styles the route
/// ahead; `point`, `markers`, `margin` and `color_by` belong to the flat map
/// and are ignored.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FollowConfig {
    /// Metres of road between the rider and the top edge. Default 400.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<f64>,
    /// Tilt in degrees, 0 (straight down) to 60. Default 45.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f32>,
    /// Rider's height in the panel, 0.5 (middle) to 0.95. Default 0.78.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_y: Option<f32>,
    /// Diameter of the rider badge; the others scale from it. Default 44.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_icon_color: Option<String>,
    /// Show an "N" badge on the edge toward north. Default true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub north: Option<bool>,
    /// Color of the finish badge, which waits on the edge until the end of
    /// the route comes into view. Absent = no badge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_color: Option<String>,
}

/// Look of an OpenStreetMap basemap under a course plot. Colors are hex
/// (`#rrggbbaa` allowed); widths are authored pixels and scale with the
/// template. The map always fills the whole plot box; the route still fits
/// inside the plot's margin.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BasemapConfig {
    /// Fill behind everything (land). Absent = transparent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land: Option<String>,
    /// Sea, lakes and rivers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<String>,
    /// Parks, woods, golf courses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub park: Option<String>,
    /// Ordinary streets and bike paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub road: Option<String>,
    /// Primary/secondary/tertiary roads. Absent = `road`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub major_road: Option<String>,
    /// Motorways and trunk roads. Absent = `major_road`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highway: Option<String>,
    /// Width of an ordinary street; major roads draw 1.6x, highways 2.2x,
    /// paths 0.6x.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub road_width: Option<f32>,
    /// Outline color of roads, drawn `road_edge_width` wide on each side.
    /// Like the building and opacity settings, only used with `follow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub road_edge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub road_edge_width: Option<f32>,
    /// Building roofs. Absent = no buildings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building: Option<String>,
    /// Building walls, shown when `building_height` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building_side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building_height: Option<f32>,
    /// Opacity of the map, 0 to 1. The route and badges stay solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f32>,
    /// Round the map's corners (clips the map, not the route).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// "© OpenStreetMap contributors" text size. The ODbL asks for the credit
    /// wherever the map is shown, so it can be shrunk but not turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution_font: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineConfig {
    pub width: Option<f32>,
    pub color: Option<String>,
    /// Opacity for the portion of the course line before the current position.
    pub past_opacity: Option<f32>,
    /// Opacity for the portion of the course line after the current position.
    pub future_opacity: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FillConfig {
    pub opacity: Option<f32>,
    pub color: Option<String>,
}

/// Built-in gradient bands (percent): descent, then TdF-style climb
/// categories. Used when a gradient `color_by` has no explicit bands.
pub const DEFAULT_GRADIENT_BANDS: &[(f64, &str)] = &[
    (0.0, "#3b82f6"),
    (4.0, "#22c55e"),
    (7.0, "#eab308"),
    (10.0, "#f97316"),
    (14.0, "#dc2626"),
    (f64::INFINITY, "#7f1d1d"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColorByConfig {
    /// Attribute driving the color (default "gradient").
    pub value: Option<String>,
    /// Unit token for band thresholds (e.g. "mph" to author speed bands in
    /// mph). Absent = the attribute's metric display unit (km/h, °C, m).
    pub unit: Option<String>,
    /// What gets band-colored: "fill" (under-curve), "line", or "both".
    /// Default "fill". Course plots always color the route line only.
    pub mode: Option<String>,
    /// Ordered color bands; a value falls in the first band whose `max`
    /// exceeds it. Absent/empty falls back to the built-in gradient bands
    /// (non-gradient attributes require explicit bands).
    pub bands: Option<Vec<ColorBand>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColorBand {
    /// Upper bound (exclusive) in display units. Absent = catch-all top band.
    pub max: Option<f64>,
    pub color: String,
}

impl ColorByConfig {
    pub fn attr(&self) -> &str {
        self.value
            .as_deref()
            .unwrap_or(crate::activity::ATTR_GRADIENT)
    }

    /// Whether the under-curve fill is band-colored. Never for course plots,
    /// which have no fill.
    pub fn color_fill(&self, is_course: bool) -> bool {
        !is_course && !matches!(self.mode.as_deref(), Some("line"))
    }

    /// Whether the line is band-colored. Always for course plots (the route
    /// line is the only paintable surface), else when mode is "line"/"both".
    pub fn color_line(&self, is_course: bool) -> bool {
        is_course || matches!(self.mode.as_deref(), Some("line") | Some("both"))
    }

    /// Bands as (upper bound, color) sorted ascending. Values above the last
    /// bound clamp to it. Empty when no bands apply (disables the feature).
    pub fn resolved_bands(&self) -> Vec<(f64, String)> {
        match &self.bands {
            Some(bands) if !bands.is_empty() => {
                let mut out: Vec<(f64, String)> = bands
                    .iter()
                    .map(|b| (b.max.unwrap_or(f64::INFINITY), b.color.clone()))
                    .collect();
                out.sort_by(|a, b| a.0.total_cmp(&b.0));
                out
            }
            _ if self.attr() == crate::activity::ATTR_GRADIENT => DEFAULT_GRADIENT_BANDS
                .iter()
                .map(|&(max, color)| (max, color.to_string()))
                .collect(),
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PointConfig {
    pub color: Option<String>,
    pub weight: Option<f32>,
    pub opacity: Option<f32>,
    pub edge_color: Option<String>,
    /// Edge stroke width in px. Default 1.
    pub edge_width: Option<f32>,
    pub remove_edge_color: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CourseMarkerConfig {
    pub id: Option<String>,
    pub name: Option<String>,
    /// Marker position in metres from the activity start.
    pub distance: Option<f64>,
    /// Visual style: "checkered" (default), "circle", or "rectangle".
    pub style: Option<String>,
    /// Primary color for circle/rectangle markers. Default red.
    pub color: Option<String>,
    /// Long side of the marker in px. Default 34.
    pub width: Option<f32>,
    /// Short side of the marker in px. Default 10.
    pub height: Option<f32>,
    /// Additional clockwise rotation in degrees after the default perpendicular-to-course angle.
    pub rotation: Option<f32>,
    /// Master opacity (0-1). Default 1.
    pub opacity: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PointLabelConfig {
    pub font_size: Option<f32>,
    pub color: Option<String>,
    pub font: Option<String>,
    pub italic: Option<bool>,
    pub x_offset: Option<f32>,
    pub y_offset: Option<f32>,
    pub units: Option<Vec<String>>,
    /// Compound-unit style, filled from `scene.compact_units` by
    /// `apply_compact_units` (see [`SceneConfig::compact_units`]).
    pub compact_units: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_flexible_opt")]
    pub decimal_rounding: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RangeBound {
    Number(f64),
    Keyword(RangeKeyword),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RangeKeyword {
    Min,
    Max,
}

/// A bar that fills proportionally to the current value of a metric, mapped
/// linearly between `min` and `max` (both in the element's display `unit`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeterConfig {
    pub id: String,
    pub value: String,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub x: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub y: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub width: u32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub height: u32,
    pub min: RangeBound,
    pub max: RangeBound,
    /// Fill growth direction: "up" (default), "down", "left", "right".
    pub direction: Option<String>,
    pub unit: Option<String>,
    /// Fill color (used when `gradient` is unset).
    pub color: Option<String>,
    /// Optional ordered color stops interpolated across the meter's value
    /// range (min→max). When set, each lit portion takes the gradient color
    /// sampled at its position; overrides `color`.
    pub gradient: Option<Vec<String>>,
    /// Optional track (empty portion) color; omitted = no track drawn.
    pub background: Option<String>,
    /// Opacity for the track only (0–1), fully independent of the fill.
    /// Unset = fully opaque (the track color's own alpha applies).
    pub background_opacity: Option<f32>,
    /// Opacity for the filled portion only (0–1). Primary fill-alpha control;
    /// falls back to `opacity` when unset. Independent of `background_opacity`.
    pub fill_opacity: Option<f32>,
    pub opacity: Option<f32>,
    /// Corner radius in px (rounded rect). Default 0 (sharp corners).
    pub radius: Option<f32>,
    /// When >= 1, render as that many discrete segments instead of one
    /// continuous fill. Segments light up proportionally to the value.
    #[serde(default, deserialize_with = "deserialize_flexible_opt")]
    pub segments: Option<u32>,
    /// Gap in px between segments (only used when `segments` is set).
    pub gap: Option<f32>,
    /// Shape of each segment (only used when `segments` is set): "rect"
    /// (default) or "star" — a five-point star centered in its slot, so a
    /// row of segments reads as a star rating that lights up with the value.
    pub segment_shape: Option<String>,
    /// Clockwise rotation in degrees around the element center. Default 0.
    pub rotation: Option<f32>,
    /// When set, draws a border around the entire meter bounding box.
    pub border_color: Option<String>,
    /// Border stroke width in px. Default 2.
    pub border_width: Option<f32>,
    /// Border opacity (0–1). Falls back to `opacity` when unset.
    pub border_opacity: Option<f32>,
    /// When set, draws tick marks + value labels beside the meter.
    /// Empty vec → auto labels at min, mid, max. Non-empty → those exact values.
    pub scale_labels: Option<Vec<f64>>,
    /// Color for scale ticks and labels. Falls back to fill color.
    pub scale_color: Option<String>,
    /// Font size for scale labels in px. Default 20.
    pub scale_font_size: Option<f32>,
    /// Typeface for scale labels. Falls back to the scene font.
    pub scale_font: Option<String>,
    /// Gap between the bar edge and the label text in px. Default 8.
    pub scale_offset: Option<f32>,
    /// How far end ticks (min/max) extend beyond the bar edge in px. Default 6. Set 0 for flush.
    pub scale_tick_length: Option<f32>,
    /// Stroke width of tick lines in px. Default 1.
    pub scale_tick_width: Option<f32>,
    /// Optional suffix appended to every tick label (e.g. "mph").
    pub scale_suffix: Option<String>,
    /// Number of evenly-spaced unlabeled tick marks to draw across the full bar range.
    #[serde(default, deserialize_with = "deserialize_flexible_opt")]
    pub scale_ticks: Option<u32>,
}

/// A circular dial: an arc track plus a needle that points to the current
/// value, mapped linearly between `min` and `max` (in the display `unit`)
/// across an angular sweep. Angles are degrees, 0° = east, clockwise.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GaugeConfig {
    pub id: String,
    pub value: String,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub x: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub y: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub width: u32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub height: u32,
    pub min: RangeBound,
    pub max: RangeBound,
    pub unit: Option<String>,
    /// Needle angle at `min`. Default 135° (lower-left).
    pub start_angle: Option<f32>,
    /// Total sweep from `min` to `max`, clockwise. Default 270°.
    pub sweep_angle: Option<f32>,
    /// Base color used for arc/needle when their specific colors are unset.
    pub color: Option<String>,
    pub arc_color: Option<String>,
    pub arc_width: Option<f32>,
    /// Optional filled arc from `start_angle` to the current value.
    pub progress_color: Option<String>,
    /// Gradient color stops for the progress arc (min→max). Overrides `progress_color` when set.
    pub gradient: Option<Vec<String>>,
    pub needle_color: Option<String>,
    pub needle_width: Option<f32>,
    /// Filled circle drawn at the tip of the progress arc. Omit for no cap.
    pub cap_color: Option<String>,
    /// Radius of the cap dot in pixels. Default = arc_width / 2.
    pub cap_radius: Option<f32>,
    /// Filled circle behind the whole gauge. Requires `background_opacity > 0`.
    pub background_color: Option<String>,
    pub background_opacity: Option<f32>,
    /// Extra radius beyond the gauge bounds for the background circle in px. Default 0.
    pub background_margin: Option<f32>,
    /// When true, the unfilled portion of the arc (current value → max) is not drawn.
    pub hide_track: Option<bool>,
    pub opacity: Option<f32>,
    /// Clockwise rotation in degrees around the element center. Default 0.
    pub rotation: Option<f32>,
}

/// A static rectangle. Supports solid fill, stroke border, rounded corners,
/// and rotation. Fill and border opacities are independently controllable:
/// `fill_opacity` × `opacity` gives effective fill alpha; `opacity` alone
/// gates the border — so setting `fill_opacity: 0` with `opacity: 1` draws
/// an outline-only rectangle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RectConfig {
    pub id: String,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub x: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub y: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub width: u32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub height: u32,
    /// Fill color. Default white.
    pub color: Option<String>,
    /// Master element opacity (0–1). Multiplies fill_opacity for the fill;
    /// applied directly to the border. Default 1.
    pub opacity: Option<f32>,
    /// Fill-specific opacity multiplier (0–1). Effective fill alpha =
    /// fill_opacity × opacity. Default 1 (fill fully visible).
    pub fill_opacity: Option<f32>,
    /// Border stroke color. When unset no border is drawn.
    pub border_color: Option<String>,
    /// Border stroke width in px. Default 2.
    pub border_width: Option<f32>,
    /// Border opacity (0–1). Falls back to `opacity` when unset.
    pub border_opacity: Option<f32>,
    /// Corner radius in px. Default 0 (sharp corners).
    pub radius: Option<f32>,
    /// Clockwise rotation in degrees around the element center. Default 0.
    pub rotation: Option<f32>,
    pub anchor: Option<AnchorConfig>,
}

/// A static image asset (PNG, WebP, or SVG) placed at an absolute position.
/// `file` is resolved against the assets search path at render time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageConfig {
    pub id: String,
    /// Asset filename (e.g. "bolt.svg") resolved via the assets search path,
    /// or an absolute filesystem path.
    pub file: String,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub x: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub y: i32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub width: u32,
    #[serde(deserialize_with = "deserialize_flexible")]
    pub height: u32,
    /// Master opacity (0–1). Default 1.
    pub opacity: Option<f32>,
    /// Clockwise rotation in degrees around the element center. Default 0.
    pub rotation: Option<f32>,
    /// Activity metric to read BPM from (e.g. "heartrate"). When set, the
    /// image pulses at the live metric value. Overridden by `pulse_bpm`.
    pub pulse_metric: Option<String>,
    /// Fixed BPM for the pulse animation. Takes priority over `pulse_metric`.
    pub pulse_bpm: Option<f64>,
    /// Peak scale added on each beat (e.g. 0.2 = 20% larger). Default 0.15.
    pub pulse_amplitude: Option<f32>,
    pub anchor: Option<AnchorConfig>,
}

impl PlotConfig {
    /// Returns the single tracking-point config, preferring `point` over the
    /// legacy `points[0]` so both old and new template schemas work.
    pub fn effective_point(&self) -> Option<&PointConfig> {
        self.point
            .as_ref()
            .or_else(|| self.points.as_ref()?.first())
    }

    pub fn has_position_markers(&self) -> bool {
        self.effective_point().is_some()
    }

    pub fn line_color(&self) -> String {
        self.line
            .as_ref()
            .and_then(|l| l.color.clone())
            .or_else(|| self.color.clone())
            .unwrap_or_else(|| "#ffffff".to_string())
    }

    pub fn is_course(&self) -> bool {
        self.value == crate::activity::ATTR_COURSE
    }

    /// Whether the plot draws the whole ride even when the overlay is trimmed.
    pub fn shows_whole_activity(&self) -> bool {
        self.scope.as_deref() == Some("activity")
    }

    /// Course plots (GPS maps) have no area under a curve, so fill is not applicable.
    pub fn effective_fill(&self) -> Option<&FillConfig> {
        if self.is_course() {
            None
        } else {
            self.fill.as_ref()
        }
    }

    /// Course plots represent geographic coordinates rather than scalar values,
    /// so numerical point value labels are not applicable.
    pub fn effective_point_label(&self) -> Option<&PointLabelConfig> {
        if self.is_course() {
            None
        } else {
            self.point_label.as_ref()
        }
    }

    /// The follow camera, which only means something on a map.
    pub fn effective_follow(&self) -> Option<&FollowConfig> {
        self.follow.as_deref().filter(|_| self.is_course())
    }

    pub fn line_width(&self) -> f32 {
        self.line.as_ref().and_then(|l| l.width).unwrap_or(1.75)
    }

    pub fn fill_opacity(&self) -> Option<f32> {
        self.effective_fill().and_then(|f| f.opacity)
    }

    pub fn fill_color(&self) -> String {
        self.effective_fill()
            .and_then(|f| f.color.clone())
            .or_else(|| self.color.clone())
            .unwrap_or_else(|| "#ffffff".to_string())
    }

    pub fn margin_fraction(&self) -> f64 {
        self.margin.unwrap_or(0.1)
    }

    pub fn line_past_opacity(&self) -> Option<f32> {
        self.line.as_ref().and_then(|l| l.past_opacity)
    }

    pub fn line_future_opacity(&self) -> Option<f32> {
        self.line.as_ref().and_then(|l| l.future_opacity)
    }
}

impl Template {
    #[cfg(test)]
    pub fn from_value(raw: serde_json::Value) -> Result<Self, serde_json::Error> {
        Self::from_value_scaled(raw, None)
    }

    /// Parse a template, optionally retargeting it to a chosen output
    /// resolution. Templates are authored at one resolution; we scale every
    /// spatial field by a single uniform factor derived from **height**
    /// (`target_height / authored_height`) and set the canvas to the exact
    /// target. Non-16:9 targets keep their aspect: the canvas is the target
    /// width/height and elements positioned past the new width simply fall
    /// off-screen (acceptable until aspect-specific template variants exist).
    pub fn from_value_scaled(
        mut raw: serde_json::Value,
        target: Option<(u32, u32)>,
    ) -> Result<Self, serde_json::Error> {
        // Apply scene defaults before deserializing.
        if let Some(scene) = raw.get_mut("scene") {
            if scene.get("fps").is_none() {
                scene["fps"] = serde_json::json!(30);
            }
            if scene.get("font").is_none() {
                scene["font"] = serde_json::json!("Arial.ttf");
            }
        }

        // Resolve scene-level color variables ($varname → hex) throughout the
        // element tree before any field is deserialized.
        let vars: HashMap<String, String> = raw["scene"]["vars"]
            .as_object()
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                    .collect()
            })
            .unwrap_or_default();
        if !vars.is_empty()
            && let Some(items) = raw.get_mut("elements").and_then(|v| v.as_array_mut())
        {
            for item in items.iter_mut() {
                resolve_vars(item, &vars);
            }
        }

        // Inherit scene-level defaults (font, color, opacity, …) into each
        // element that doesn't set them explicitly. Generic — copies any
        // absent scene key into the element object; element configs ignore
        // keys they don't declare.
        let scene_snapshot = raw["scene"].clone();
        if let Some(items) = raw.get_mut("elements").and_then(|v| v.as_array_mut()) {
            for item in items.iter_mut() {
                migrate_custom_calories(item);
                merge_scene_into_item(&scene_snapshot, item);
            }
        }

        let mut template: Template = serde_json::from_value(raw)?;

        if let Some((tw, th)) = target {
            let authored_h = template.scene.height;
            template.scene.width = tw;
            template.scene.height = th;
            if authored_h > 0 {
                // Always retarget (even when factor ≈ 1) so the canvas adopts
                // the chosen width/height; e.g. 3840×2160 → 2160×2160 has
                // factor 1 but still needs the new scene dimensions above.
                let factor = th as f64 / authored_h as f64;
                template.scene.font_size = template.scene.font_size.map(|s| s * factor as f32);
                for el in &mut template.elements {
                    el.scale(factor);
                }
            }
        }

        template.apply_scene_units();
        template.apply_compact_units();
        template.apply_plot_scope();
        template.apply_unit_labels();
        template.resolve_anchors();
        Ok(template)
    }

    /// Fill the scene-wide unit system (`scene.units`) into every unit-bearing
    /// element that hasn't chosen an explicit `unit`, so one toggle flips every
    /// readout. Metric is `resolve`'s default already, so only "imperial" needs
    /// filling. Only metrics with a metric/imperial distinction are touched;
    /// elements with an explicit `unit` keep it (per-element override).
    fn apply_scene_units(&mut self) {
        let system = match self.scene.units.as_deref() {
            Some("imperial") => "imperial",
            _ => return,
        };
        for el in &mut self.elements {
            match el {
                Element::Value(c) => fill_scene_unit(&c.value, &mut c.unit, system),
                Element::Meter(c) => fill_scene_unit(&c.value, &mut c.unit, system),
                Element::Gauge(c) => fill_scene_unit(&c.value, &mut c.unit, system),
                Element::Label(c) => {
                    if let Some(metric) = &c.unit_of {
                        fill_scene_unit(metric, &mut c.unit, system)
                    }
                }
                Element::Plot(c) => {
                    if let Some(pl) = &mut c.point_label
                        && pl.units.is_none()
                        && convertible_metric(&c.value)
                    {
                        pl.units = Some(vec![system.to_string()]);
                    }
                }
                _ => {}
            }
        }
    }

    /// Fill the app-wide compound-unit style (`scene.compact_units`) into every
    /// value readout and plot point label that hasn't set its own, so one toggle
    /// flips "km/h"→"kmh" everywhere. Only "compact" needs filling; the default
    /// (slash form) is `compact_unit`'s default already. Unit *labels* read the
    /// scene flag directly in `apply_unit_labels`, so they aren't stamped here.
    fn apply_compact_units(&mut self) {
        if !self.scene.compact_units.unwrap_or(false) {
            return;
        }
        for el in &mut self.elements {
            match el {
                Element::Value(c) => c.compact_units.get_or_insert(true),
                Element::Plot(c) => match &mut c.point_label {
                    Some(pl) => pl.compact_units.get_or_insert(true),
                    None => continue,
                },
                _ => continue,
            };
        }
    }

    /// Fill the scene-wide plot scope (`scene.plot_scope`) into every plot that
    /// hasn't set its own, so one switch covers the map and all the profiles.
    fn apply_plot_scope(&mut self) {
        let Some(scope) = &self.scene.plot_scope else {
            return;
        };
        for el in &mut self.elements {
            if let Element::Plot(c) = el {
                c.scope.get_or_insert_with(|| scope.clone());
            }
        }
    }

    /// Resolve every unit-representing label (`label.unit_of`) into concrete
    /// display text, so a standalone "mph"/"mi" caption tracks the unit system
    /// instead of being frozen static text. Runs after `apply_scene_units` so
    /// the label's `unit` reflects the scene toggle, and before `resolve_anchors`
    /// so anchored siblings measure against the final text. A metric with no
    /// natural unit label (time, gear) leaves the authored `text` untouched.
    fn apply_unit_labels(&mut self) {
        let compact = self.scene.compact_units.unwrap_or(false);
        for el in &mut self.elements {
            if let Element::Label(c) = el
                && let Some(metric) = &c.unit_of
            {
                let base = crate::activity::unit_base_metric(metric);
                if let Some(label) = crate::units::unit_label(base, c.unit.as_deref(), compact) {
                    c.text = label;
                }
            }
        }
    }

    /// Rewrite the `x`/`y` of every anchored element from its target's box.
    /// Runs after scaling so all coordinates are in output space. Chains
    /// (rect anchored to a rect anchored to a gauge) resolve over multiple
    /// passes; cycles and invalid targets keep their authored position.
    fn resolve_anchors(&mut self) {
        let mut pending: Vec<usize> = (0..self.elements.len())
            .filter(|&i| self.elements[i].anchor().is_some())
            .collect();

        while !pending.is_empty() {
            let mut next = Vec::new();
            for &i in &pending {
                let anchor = self.elements[i].anchor().unwrap().clone();
                let target_idx = self
                    .elements
                    .iter()
                    .position(|e| e.id() == anchor.target && e.id() != self.elements[i].id());
                let Some(j) = target_idx else { continue }; // dangling target
                if pending.contains(&j) || next.contains(&j) {
                    next.push(i); // target not settled yet — retry next pass
                    continue;
                }
                let Some((bx, by, bw, bh)) = self.elements[j].anchor_box() else {
                    continue; // text target unsupported
                };
                let (fx, fy) = point_frac(anchor.point.as_deref().unwrap_or("center"));
                let px = bx + bw * fx + anchor.offset_x.unwrap_or(0.0);
                let py = by + bh * fy + anchor.offset_y.unwrap_or(0.0);
                self.elements[i].place_at(px, py, anchor.self_point.as_deref());
            }
            if next.len() == pending.len() {
                break; // pure cycle — nothing resolvable
            }
            pending = next;
        }
    }

    /// Element indices in back-to-front draw order: explicit `scene.layers`
    /// ids first (deduped, unknown ids skipped), then any remaining elements
    /// in array order.
    pub fn layer_order(&self) -> Vec<usize> {
        let mut out = Vec::with_capacity(self.elements.len());
        let mut seen = vec![false; self.elements.len()];

        if let Some(layers) = &self.scene.layers {
            for id in layers {
                if let Some(idx) = self.elements.iter().position(|e| e.id() == id)
                    && !seen[idx]
                {
                    seen[idx] = true;
                    out.push(idx);
                }
            }
        }
        for (idx, slot) in seen.iter().enumerate() {
            if !slot {
                out.push(idx);
            }
        }
        out
    }
}

/// Recursively replace `"$varname"` strings with their resolved color values.
fn resolve_vars(value: &mut serde_json::Value, vars: &HashMap<String, String>) {
    match value {
        serde_json::Value::String(s) => {
            if let Some(name) = s.strip_prefix('$')
                && let Some(resolved) = vars.get(name)
            {
                *s = resolved.clone();
            }
        }
        serde_json::Value::Object(map) => {
            for v in map.values_mut() {
                resolve_vars(v, vars);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr.iter_mut() {
                resolve_vars(v, vars);
            }
        }
        _ => {}
    }
}

/// Whether a metric (or the base metric of a summary/running metric) has a
/// metric/imperial distinction the scene unit system should drive.
fn convertible_metric(metric: &str) -> bool {
    use crate::activity::unit_base_metric;
    crate::units::has_unit_system(unit_base_metric(metric))
}

/// Set `unit` to the scene system token when the element left it unset and its
/// metric is unit-convertible. `resolve` accepts the "imperial"/"metric" tokens
/// directly, so no per-metric mapping is needed here.
fn fill_scene_unit(metric: &str, unit: &mut Option<String>, system: &str) {
    if unit.is_none() && convertible_metric(metric) {
        *unit = Some(system.to_string());
    }
}

fn migrate_custom_calories(item: &mut serde_json::Value) {
    if let Some(obj) = item.as_object_mut() {
        for key in ["value", "unit_of"] {
            if let Some(v) = obj.get(key).and_then(|val| val.as_str()) {
                if v == "custom:calories" {
                    obj.insert(key.to_string(), serde_json::json!("calories"));
                } else if v == "custom:total_calories" {
                    obj.insert(key.to_string(), serde_json::json!("total_calories"));
                }
            }
        }
        if let Some(color_by) = obj.get_mut("color_by").and_then(|cb| cb.as_object_mut()) {
            if let Some(v) = color_by.get("value").and_then(|val| val.as_str()) {
                if v == "custom:calories" {
                    color_by.insert("value".to_string(), serde_json::json!("calories"));
                } else if v == "custom:total_calories" {
                    color_by.insert("value".to_string(), serde_json::json!("total_calories"));
                }
            }
        }
    }
}

fn merge_scene_into_item(scene: &serde_json::Value, item: &mut serde_json::Value) {
    if let (Some(scene_obj), Some(item_obj)) = (scene.as_object(), item.as_object_mut()) {
        for (k, v) in scene_obj {
            item_obj.entry(k).or_insert_with(|| v.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parses_with_float_dimensions_and_coordinates() {
        let raw = serde_json::json!({
            "scene": { "width": 1920.0, "height": 1080.0, "fps": 30.0, "decimal_rounding": 1.0 },
            "elements": [
                { "type": "label", "id": "label-0", "text": "Speed", "x": 10.0, "y": 20.4, "decimal_rounding": 2.0 },
                { "type": "value", "id": "value-0", "value": "speed", "x": 100.0, "y": 200.7 },
                { "type": "plot", "id": "plot-0", "value": "elevation", "x": 0.0, "y": 500.0, "width": 400.0, "height": 120.0 },
                { "type": "meter", "id": "meter-0", "value": "power", "x": 50.0, "y": 50.0, "width": 30.0, "height": 200.0, "min": 0.0, "max": 400.0 },
                { "type": "rect", "id": "rect-0", "x": 0.0, "y": 0.0, "width": 100.0, "height": 80.0 },
                { "type": "gauge", "id": "gauge-0", "value": "cadence", "x": 12.0, "y": 34.0, "width": 150.0, "height": 150.0, "min": 0.0, "max": 120.0 },
                { "type": "image", "id": "image-0", "file": "logo.png", "x": 5.0, "y": 15.0, "width": 64.0, "height": 64.0 }
            ]
        });
        let t = Template::from_value(raw)
            .expect("template with float coordinates and dimensions must parse");
        assert_eq!(t.scene.width, 1920);
        assert_eq!(t.scene.height, 1080);
        assert_eq!(t.scene.fps, 30);
        assert_eq!(t.scene.decimal_rounding, Some(1));

        match &t.elements[0] {
            Element::Label(c) => {
                assert_eq!(c.x, 10);
                assert_eq!(c.y, 20);
                assert_eq!(c.decimal_rounding, Some(2));
            }
            _ => panic!("expected label"),
        }
        match &t.elements[1] {
            Element::Value(c) => {
                assert_eq!(c.x, 100);
                assert_eq!(c.y, 201);
            }
            _ => panic!("expected value"),
        }
        match &t.elements[2] {
            Element::Plot(c) => {
                assert_eq!(c.x, 0);
                assert_eq!(c.y, 500);
                assert_eq!(c.width, 400);
                assert_eq!(c.height, 120);
            }
            _ => panic!("expected plot"),
        }
        match &t.elements[3] {
            Element::Meter(c) => {
                assert_eq!(c.x, 50);
                assert_eq!(c.y, 50);
                assert_eq!(c.width, 30);
                assert_eq!(c.height, 200);
            }
            _ => panic!("expected meter"),
        }
        match &t.elements[4] {
            Element::Rect(c) => {
                assert_eq!(c.x, 0);
                assert_eq!(c.y, 0);
                assert_eq!(c.width, 100);
                assert_eq!(c.height, 80);
            }
            _ => panic!("expected rect"),
        }
        match &t.elements[5] {
            Element::Gauge(c) => {
                assert_eq!(c.x, 12);
                assert_eq!(c.y, 34);
                assert_eq!(c.width, 150);
                assert_eq!(c.height, 150);
            }
            _ => panic!("expected gauge"),
        }
        match &t.elements[6] {
            Element::Image(c) => {
                assert_eq!(c.x, 5);
                assert_eq!(c.y, 15);
                assert_eq!(c.width, 64);
                assert_eq!(c.height, 64);
            }
            _ => panic!("expected image"),
        }
    }

    /// Scene keys fill in whatever an element leaves unset, including
    /// width/height (so a box element without a size spans the canvas);
    /// anything the element sets explicitly wins.
    #[test]
    fn scene_defaults_fill_unset_element_keys() {
        let raw = serde_json::json!({
            "scene": { "width": 1920, "height": 1080, "color": "#ffffff", "font": "Geist.ttf" },
            "elements": [
                { "type": "rect", "id": "rect-0", "x": 0, "y": 0 },
                { "type": "rect", "id": "rect-1", "x": 0, "y": 0, "width": 100, "color": "#000000" }
            ]
        });
        let t = Template::from_value(raw).expect("template should parse");
        match (&t.elements[0], &t.elements[1]) {
            (Element::Rect(a), Element::Rect(b)) => {
                assert_eq!((a.width, a.height), (1920, 1080));
                assert_eq!(a.color.as_deref(), Some("#ffffff"));
                assert_eq!((b.width, b.height), (100, 1080));
                assert_eq!(b.color.as_deref(), Some("#000000"));
            }
            _ => panic!("expected rects"),
        }
    }

    #[test]
    fn lap_gate_flexible_total_laps_deserializes() {
        let raw = serde_json::json!({
            "start": 10.0,
            "total_laps": 5.0
        });
        let gate: LapGateConfig =
            serde_json::from_value(raw).expect("float total_laps should parse");
        assert_eq!(gate.total_laps, Some(5));
    }

    #[test]
    fn out_of_range_float_fails_deserialization() {
        let raw = serde_json::json!({
            "scene": { "width": 1e15, "height": 1080 }
        });
        let result = Template::from_value(raw);
        assert!(
            result.is_err(),
            "out of range float should fail deserialization"
        );
    }

    /// Floats round before the range check, so float drift just below zero
    /// lands on 0 instead of rejecting the template.
    #[test]
    fn negative_float_rounding_to_zero_is_accepted() {
        let raw = serde_json::json!({
            "scene": { "width": 1920, "height": 1080 },
            "elements": [{ "type": "rect", "id": "rect-0", "x": -0.4, "y": 0, "width": 10, "height": -0.3 }]
        });
        let t = Template::from_value(raw).expect("-0.3 should round to 0");
        match &t.elements[0] {
            Element::Rect(c) => assert_eq!((c.x, c.height), (0, 0)),
            _ => panic!("expected rect"),
        }
        let neg = serde_json::json!({ "scene": { "width": 1920, "height": -1.0 } });
        assert!(
            Template::from_value(neg).is_err(),
            "-1 height must still fail"
        );
    }

    /// A `unit_of` label resolves to concrete unit text at load and follows
    /// the scene unit system: metric default renders "km/h"/"km", and flipping
    /// `scene.units` to imperial renders "mph"/"mi". Static-text labels and an
    /// explicit per-label `unit` are left untouched.
    #[test]
    fn unit_of_labels_track_the_scene_unit_system() {
        let template_json = |units: Option<&str>| {
            let scene = match units {
                Some(u) => serde_json::json!({ "width": 100, "height": 100, "units": u }),
                None => serde_json::json!({ "width": 100, "height": 100 }),
            };
            serde_json::json!({
                "scene": scene,
                "elements": [
                    { "type": "label", "id": "u-speed", "unit_of": "speed", "x": 0, "y": 0 },
                    { "type": "label", "id": "u-dist", "unit_of": "distance", "x": 0, "y": 0 },
                    // summary metric maps to its base (elevation)
                    { "type": "label", "id": "u-gain", "unit_of": "running_elevation_gain", "x": 0, "y": 0 },
                    // explicit unit overrides the scene system
                    { "type": "label", "id": "u-fixed", "unit_of": "speed", "unit": "mph", "x": 0, "y": 0 },
                    // plain static label is never rewritten
                    { "type": "label", "id": "static", "text": "GO", "x": 0, "y": 0 }
                ]
            })
        };
        let text_of = |t: &Template, id: &str| -> String {
            t.elements
                .iter()
                .find_map(|e| match e {
                    Element::Label(c) if c.id == id => Some(c.text.clone()),
                    _ => None,
                })
                .unwrap()
        };

        let metric = Template::from_value(template_json(None)).unwrap();
        assert_eq!(text_of(&metric, "u-speed"), "km/h");
        assert_eq!(text_of(&metric, "u-dist"), "km");
        assert_eq!(text_of(&metric, "u-gain"), "m");
        assert_eq!(text_of(&metric, "u-fixed"), "mph"); // explicit unit wins
        assert_eq!(text_of(&metric, "static"), "GO"); // untouched

        let imperial = Template::from_value(template_json(Some("imperial"))).unwrap();
        assert_eq!(text_of(&imperial, "u-speed"), "mph");
        assert_eq!(text_of(&imperial, "u-dist"), "mi");
        assert_eq!(text_of(&imperial, "u-gain"), "ft");
        assert_eq!(text_of(&imperial, "u-fixed"), "mph");
        assert_eq!(text_of(&imperial, "static"), "GO");
    }

    /// The scene scope reaches every plot; a plot's own scope wins either way.
    #[test]
    fn plot_scope_fills_plots_without_their_own() {
        let scopes = |scene_scope: Option<&str>| -> Vec<bool> {
            let plot = |id: &str, scope: Option<&str>| {
                serde_json::json!({
                    "type": "plot", "id": id, "value": "elevation", "scope": scope,
                    "x": 0, "y": 0, "width": 10, "height": 10
                })
            };
            Template::from_value(serde_json::json!({
                "scene": { "width": 100, "height": 100, "plot_scope": scene_scope },
                "elements": [
                    plot("auto", None),
                    plot("whole", Some("activity")),
                    plot("window", Some("overlay"))
                ]
            }))
            .unwrap()
            .elements
            .iter()
            .filter_map(|e| match e {
                Element::Plot(c) => Some(c.shows_whole_activity()),
                _ => None,
            })
            .collect()
        };
        assert_eq!(scopes(Some("activity")), [true, true, false]);
        assert_eq!(scopes(Some("overlay")), [false, true, false]);
        assert_eq!(scopes(None), [false, true, false]);
    }

    /// `scene.compact_units` drops the "/" from compound speed units across
    /// unit labels and value auto-suffixes; non-compound units are unaffected.
    #[test]
    fn compact_units_flip_compound_speed_units() {
        let raw = serde_json::json!({
            "scene": { "width": 100, "height": 100, "compact_units": true },
            "elements": [
                { "type": "label", "id": "u-speed", "unit_of": "speed", "x": 0, "y": 0 },
                { "type": "label", "id": "u-dist", "unit_of": "distance", "x": 0, "y": 0 },
                { "type": "value", "id": "v-speed", "value": "speed",
                  "suffix_mode": "auto", "x": 0, "y": 0 },
                { "type": "value", "id": "v-dist", "value": "distance",
                  "suffix_mode": "auto", "x": 0, "y": 0 }
            ]
        });
        let t = Template::from_value(raw).unwrap();
        let label = |id: &str| {
            t.elements
                .iter()
                .find_map(|e| match e {
                    Element::Label(c) if c.id == id => Some(c.text.clone()),
                    _ => None,
                })
                .unwrap()
        };
        // Labels: compound speed loses its slash, distance is untouched.
        assert_eq!(label("u-speed"), "kmh");
        assert_eq!(label("u-dist"), "km");
        // Value auto-suffixes: the compact flag is stamped onto the value config
        // so the suffix ("kmh") matches the label.
        let v_speed = t.elements.iter().find_map(|e| match e {
            Element::Value(c) if c.id == "v-speed" => Some(c),
            _ => None,
        });
        assert_eq!(v_speed.unwrap().compact_units, Some(true));
    }

    #[test]
    fn color_by_defaults_to_gradient_bands_sorted() {
        let cb: ColorByConfig = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(cb.attr(), "gradient");
        let bands = cb.resolved_bands();
        assert_eq!(bands.len(), DEFAULT_GRADIENT_BANDS.len());
        assert!(bands.windows(2).all(|w| w[0].0 <= w[1].0));
        assert_eq!(bands.last().unwrap().0, f64::INFINITY);
        // Default mode: fill for profiles, line for course.
        assert!(cb.color_fill(false) && !cb.color_line(false));
        assert!(!cb.color_fill(true) && cb.color_line(true));
    }

    #[test]
    fn color_by_explicit_bands_sort_and_catch_all() {
        let cb: ColorByConfig = serde_json::from_value(serde_json::json!({
            "value": "power",
            "mode": "both",
            "bands": [
                { "color": "#111111" },
                { "max": 300, "color": "#222222" },
                { "max": 150, "color": "#333333" }
            ]
        }))
        .unwrap();
        let bands = cb.resolved_bands();
        assert_eq!(bands[0], (150.0, "#333333".to_string()));
        assert_eq!(bands[1], (300.0, "#222222".to_string()));
        assert_eq!(bands[2].0, f64::INFINITY);
        assert!(cb.color_fill(false) && cb.color_line(false));
    }

    #[test]
    fn color_by_non_gradient_without_bands_disables() {
        let cb: ColorByConfig =
            serde_json::from_value(serde_json::json!({ "value": "power" })).unwrap();
        assert!(cb.resolved_bands().is_empty());
    }

    /// The bundled ride-summary flyover template (shipped as the Strava
    /// template) must always parse through the real deserializer and carry
    /// the time-lapse + running-metric wiring, so a schema change can't
    /// silently break the shipped template.
    #[test]
    fn bundled_flyover_template_parses() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../templates/strava/strava.json"
        );
        let text = std::fs::read_to_string(path).expect("flyover template should exist");
        let raw: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let template = Template::from_value(raw).expect("flyover template should deserialize");

        assert_eq!(template.scene.target_duration, Some(3.0));
        let values: Vec<&str> = template
            .elements
            .iter()
            .filter_map(|e| match e {
                Element::Value(c) => Some(c.value.as_str()),
                _ => None,
            })
            .collect();
        assert!(values.contains(&"running_time"));
        assert!(values.contains(&"running_distance"));
        assert!(values.contains(&"running_elevation_gain"));
        // The course plot draws on progressively (future segment hidden).
        let plot = template.elements.iter().find_map(|e| match e {
            Element::Plot(c) => Some(c),
            _ => None,
        });
        let plot = plot.expect("flyover has a course plot");
        assert_eq!(plot.value, "course");
        assert_eq!(plot.line.as_ref().and_then(|l| l.future_opacity), Some(0.0));
    }

    #[test]
    fn migrates_legacy_custom_calories_to_builtin() {
        let json = serde_json::json!({
            "scene": { "width": 1920, "height": 1080 },
            "elements": [
                { "type": "value", "id": "v1", "x": 10, "y": 20, "value": "custom:calories" },
                { "type": "value", "id": "v2", "x": 10, "y": 40, "value": "custom:total_calories" },
                { "type": "label", "id": "l1", "x": 10, "y": 60, "unit_of": "custom:calories" },
                { "type": "plot", "id": "p1", "x": 0, "y": 0, "width": 100, "height": 100, "value": "custom:calories" },
                { "type": "plot", "id": "p2", "x": 0, "y": 0, "width": 100, "height": 100, "value": "speed", "color_by": { "value": "custom:calories" } }
            ]
        });
        let template = Template::from_value(json).expect("template parses");
        match &template.elements[0] {
            Element::Value(c) => assert_eq!(c.value, "calories"),
            _ => panic!("expected Value"),
        }
        match &template.elements[1] {
            Element::Value(c) => assert_eq!(c.value, "total_calories"),
            _ => panic!("expected Value"),
        }
        match &template.elements[2] {
            Element::Label(c) => assert_eq!(c.unit_of.as_deref(), Some("calories")),
            _ => panic!("expected Label"),
        }
        match &template.elements[3] {
            Element::Plot(c) => assert_eq!(c.value, "calories"),
            _ => panic!("expected Plot"),
        }
        match &template.elements[4] {
            Element::Plot(c) => {
                assert_eq!(
                    c.color_by.as_ref().and_then(|cb| cb.value.as_deref()),
                    Some("calories")
                );
            }
            _ => panic!("expected Plot"),
        }
    }

    #[test]
    fn course_plots_ignore_fill_and_point_label() {
        let raw = serde_json::json!({
            "scene": { "width": 100, "height": 100 },
            "elements": [
                {
                    "type": "plot",
                    "id": "map",
                    "value": "course",
                    "x": 0, "y": 0, "width": 100, "height": 100,
                    "fill": { "opacity": 0.5, "color": "#ff0000" },
                    "point_label": { "font_size": 24, "color": "#ffffff" }
                },
                {
                    "type": "plot",
                    "id": "elevation",
                    "value": "elevation",
                    "x": 0, "y": 0, "width": 100, "height": 100,
                    "fill": { "opacity": 0.5, "color": "#00ff00" },
                    "point_label": { "font_size": 24, "color": "#ffffff" }
                }
            ]
        });
        let t = Template::from_value(raw).unwrap();
        let map_el = t
            .elements
            .iter()
            .find_map(|e| match e {
                Element::Plot(c) if c.id == "map" => Some(c),
                _ => None,
            })
            .unwrap();
        assert!(map_el.fill.is_some());
        assert!(map_el.point_label.is_some());
        assert!(map_el.effective_fill().is_none());
        assert!(map_el.effective_point_label().is_none());

        let elev_el = t
            .elements
            .iter()
            .find_map(|e| match e {
                Element::Plot(c) if c.id == "elevation" => Some(c),
                _ => None,
            })
            .unwrap();
        assert!(elev_el.fill.is_some());
        assert!(elev_el.point_label.is_some());
        assert!(elev_el.effective_fill().is_some());
        assert!(elev_el.effective_point_label().is_some());
    }
}
