//! Power and heart-rate training zones.
//!
//! A rider's zones come from their FTP and threshold (or max) heart rate, set
//! in the app's Settings or read from their Intervals.icu account. Like rider
//! weight they are per-rider, not per-template: the editor injects them into
//! `scene.rider_zones` at render time, and they are never serialized back into
//! a saved or shared template.
//!
//! Elements opt in with `color_by_zone` (meters, gauges) or
//! `color_by.zones` (plots), and then take the color of the zone the value is
//! in instead of their authored colors.

use serde::{Deserialize, Serialize};

use crate::activity::{ATTR_HEARTRATE, ATTR_POWER, ATTR_POWER_TO_WEIGHT};

/// Upper bounds (exclusive, % of FTP) of the classic Coggan power zones:
/// Z1 recovery … Z6 anaerobic; anything above the last is Z7 neuromuscular.
/// These are also Intervals.icu's defaults.
pub const DEFAULT_POWER_ZONES_PCT: &[f64] = &[55.0, 75.0, 90.0, 105.0, 120.0, 150.0];

/// Upper bounds (exclusive, % of threshold heart rate) of Intervals.icu's
/// default seven cycling heart-rate zones (Friel): recovery, aerobic, tempo,
/// sub-threshold, super-threshold, aerobic capacity, anaerobic.
pub const DEFAULT_HR_ZONES_PCT_OF_THRESHOLD: &[f64] = &[81.0, 90.0, 94.0, 100.0, 103.0, 107.0];

/// Upper bounds (exclusive, % of max heart rate) of the common five-zone
/// model, used when only a max heart rate is known.
pub const DEFAULT_HR_ZONES_PCT_OF_MAX: &[f64] = &[60.0, 70.0, 80.0, 90.0];

/// Zone colors, lowest zone first: gray, blue, green, yellow, orange, red,
/// purple — the order riders know from Intervals.icu, TrainingPeaks and Zwift.
pub const ZONE_COLORS_7: &[&str] = &[
    "#9ca3af", "#3b82f6", "#22c55e", "#eab308", "#f97316", "#ef4444", "#a855f7",
];

/// Five-zone palette (gray, blue, green, orange, red), so a five-zone model
/// still ends on red instead of stopping at orange.
pub const ZONE_COLORS_5: &[&str] = &["#9ca3af", "#3b82f6", "#22c55e", "#f97316", "#ef4444"];

/// Which kind of zones a metric is read against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneKind {
    Power,
    HeartRate,
}

/// The zone kind for a metric, or `None` when zones don't apply to it.
pub fn zone_kind(metric: &str) -> Option<ZoneKind> {
    match metric {
        ATTR_POWER
        | ATTR_POWER_TO_WEIGHT
        | crate::activity::SUM_AVG_POWER
        | crate::activity::SUM_MAX_POWER => Some(ZoneKind::Power),
        ATTR_HEARTRATE
        | crate::activity::SUM_AVG_HEARTRATE
        | crate::activity::SUM_MAX_HEARTRATE => Some(ZoneKind::HeartRate),
        _ => None,
    }
}

/// The rider's zone settings. Every field is optional; a zone kind is only
/// usable when its anchor (FTP, or threshold/max heart rate) or its explicit
/// bounds are set.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct RiderZones {
    /// Functional threshold power in watts.
    pub ftp: Option<f64>,
    /// Lactate threshold heart rate in bpm.
    pub threshold_hr: Option<f64>,
    /// Max heart rate in bpm (used when no threshold heart rate is set).
    pub max_hr: Option<f64>,
    /// Explicit power zone upper bounds in % of FTP, lowest first (as
    /// Intervals.icu stores them). The last zone is open-ended, so a final
    /// bound is optional. Absent = [`DEFAULT_POWER_ZONES_PCT`].
    pub power_zones: Option<Vec<f64>>,
    /// Explicit heart-rate zone upper bounds in bpm, lowest first (as
    /// Intervals.icu stores them; its last entry is the max heart rate).
    /// Absent = derived from `threshold_hr` or `max_hr`.
    pub hr_zones: Option<Vec<f64>>,
    /// Optional zone colors, lowest zone first. Absent = the built-in palette.
    pub colors: Option<Vec<String>>,
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite() && *v > 0.0)
}

/// Clean a bounds list: finite, positive and strictly increasing.
fn clean_bounds(bounds: &[f64]) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::with_capacity(bounds.len());
    for &b in bounds {
        if b.is_finite() && b > 0.0 && out.last().is_none_or(|&last| b > last) {
            out.push(b);
        }
    }
    out
}

impl RiderZones {
    /// Upper bounds in the metric's own unit (W or bpm), lowest zone first,
    /// with the top zone open-ended (`f64::INFINITY`). Empty when this kind
    /// of zone can't be worked out from what's set.
    pub fn bounds(&self, kind: ZoneKind) -> Vec<f64> {
        let mut bounds = match kind {
            ZoneKind::Power => {
                let Some(ftp) = positive(self.ftp) else {
                    return Vec::new();
                };
                let pct = self
                    .power_zones
                    .as_deref()
                    .map(clean_bounds)
                    .filter(|b| !b.is_empty())
                    .unwrap_or_else(|| DEFAULT_POWER_ZONES_PCT.to_vec());
                // Intervals.icu closes its top zone with a large sentinel
                // (e.g. 999 %); that zone is open-ended either way.
                pct.iter()
                    .filter(|&&p| p < 500.0)
                    .map(|p| ftp * p / 100.0)
                    .collect::<Vec<_>>()
            }
            ZoneKind::HeartRate => {
                if let Some(explicit) = self
                    .hr_zones
                    .as_deref()
                    .map(clean_bounds)
                    .filter(|b| b.len() >= 2)
                {
                    // The last explicit bound is the max heart rate: the top
                    // zone runs up to it and anything above still counts as
                    // the top zone.
                    let mut b = explicit;
                    b.pop();
                    b
                } else if let Some(lthr) = positive(self.threshold_hr) {
                    DEFAULT_HR_ZONES_PCT_OF_THRESHOLD
                        .iter()
                        .map(|p| lthr * p / 100.0)
                        .collect()
                } else if let Some(max) = positive(self.max_hr) {
                    DEFAULT_HR_ZONES_PCT_OF_MAX
                        .iter()
                        .map(|p| max * p / 100.0)
                        .collect()
                } else {
                    return Vec::new();
                }
            }
        };
        bounds.push(f64::INFINITY);
        bounds
    }

    /// Color for zone `i` of `n`.
    fn color(&self, i: usize, n: usize) -> String {
        if let Some(colors) = self.colors.as_ref().filter(|c| !c.is_empty()) {
            return colors[i.min(colors.len() - 1)].clone();
        }
        let palette = if n <= 5 { ZONE_COLORS_5 } else { ZONE_COLORS_7 };
        palette[i.min(palette.len() - 1)].to_string()
    }

    /// Zones as `(upper bound, color)` pairs in the metric's display unit —
    /// the same shape as plot color bands. `rider_weight_kg` turns power
    /// zones into W/kg for the `power_to_weight` metric. Empty when zones
    /// don't apply to the metric or aren't set.
    pub fn bands_for(&self, metric: &str, rider_weight_kg: Option<f32>) -> Vec<(f64, String)> {
        let Some(kind) = zone_kind(metric) else {
            return Vec::new();
        };
        let divisor = if metric == ATTR_POWER_TO_WEIGHT {
            match rider_weight_kg {
                Some(w) if w > 0.0 => w as f64,
                _ => return Vec::new(),
            }
        } else {
            1.0
        };
        let bounds = self.bounds(kind);
        let n = bounds.len();
        bounds
            .into_iter()
            .enumerate()
            .map(|(i, b)| (b / divisor, self.color(i, n)))
            .collect()
    }
}

/// Color of the band `v` falls in: the first band whose upper bound exceeds
/// `v`, clamping to the last band (also the NaN fallback).
pub fn band_color(bands: &[(f64, String)], v: f64) -> Option<&str> {
    let i = bands
        .iter()
        .position(|(max, _)| v < *max)
        .unwrap_or(bands.len().checked_sub(1)?);
    bands.get(i).map(|(_, c)| c.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zones(json: serde_json::Value) -> RiderZones {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn power_zones_from_ftp() {
        let z = zones(serde_json::json!({ "ftp": 260 }));
        let b = z.bands_for("power", None);
        assert_eq!(b.len(), 7);
        assert_eq!(b[0].0, 143.0);
        assert_eq!(b[3].0, 273.0);
        assert!(b[6].0.is_infinite());
        assert_eq!(band_color(&b, 100.0), Some("#9ca3af"));
        assert_eq!(band_color(&b, 250.0), Some("#eab308"));
        assert_eq!(band_color(&b, 1200.0), Some("#a855f7"));
    }

    #[test]
    fn power_zones_follow_intervals_bounds_and_drop_sentinel() {
        let z = zones(serde_json::json!({
            "ftp": 200, "power_zones": [55, 75, 90, 105, 120, 150, 999]
        }));
        let b = z.bands_for("power", None);
        assert_eq!(b.len(), 7);
        assert_eq!(b[5].0, 300.0);
        assert!(b[6].0.is_infinite());
    }

    #[test]
    fn w_per_kg_scales_power_zones_and_needs_weight() {
        let z = zones(serde_json::json!({ "ftp": 300 }));
        assert!(z.bands_for("power_to_weight", None).is_empty());
        let b = z.bands_for("power_to_weight", Some(75.0));
        assert!((b[3].0 - 4.2).abs() < 1e-9);
    }

    #[test]
    fn hr_zones_prefer_explicit_then_threshold_then_max() {
        let explicit = zones(serde_json::json!({
            "threshold_hr": 182,
            "hr_zones": [146, 162, 170, 181, 186, 191, 200]
        }));
        let b = explicit.bands_for("heartrate", None);
        assert_eq!(b.len(), 7);
        assert_eq!(b[0].0, 146.0);
        assert_eq!(b[5].0, 191.0);
        assert!(b[6].0.is_infinite());
        // Above max still reads as the top zone.
        assert_eq!(band_color(&b, 205.0), Some("#a855f7"));

        let lthr = zones(serde_json::json!({ "threshold_hr": 180 }));
        let b = lthr.bands_for("heartrate", None);
        assert_eq!(b.len(), 7);
        assert!((b[0].0 - 145.8).abs() < 1e-9);

        let max = zones(serde_json::json!({ "max_hr": 200 }));
        let b = max.bands_for("heartrate", None);
        assert_eq!(b.len(), 5);
        assert_eq!(b[0].0, 120.0);
        assert_eq!(band_color(&b, 195.0), Some("#ef4444"));
    }

    #[test]
    fn nothing_set_or_wrong_metric_gives_no_bands() {
        let z = RiderZones::default();
        assert!(z.bands_for("power", None).is_empty());
        assert!(z.bands_for("heartrate", None).is_empty());
        let z = zones(serde_json::json!({ "ftp": 250, "threshold_hr": 170 }));
        assert!(z.bands_for("speed", None).is_empty());
    }

    #[test]
    fn custom_colors_clamp_to_last() {
        let z = zones(serde_json::json!({ "ftp": 250, "colors": ["#000000", "#111111"] }));
        let b = z.bands_for("power", None);
        assert_eq!(b[0].1, "#000000");
        assert_eq!(b[6].1, "#111111");
    }
}
