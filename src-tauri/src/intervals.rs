//! Intervals.icu activity import.
//!
//! Intervals.icu gives every athlete a free personal API key (Settings →
//! Developer Settings) that works with HTTP basic auth (`API_KEY:<key>`), so
//! unlike Strava there is no OAuth app, client secret or subscription to
//! maintain. The key is stored in the app data dir on the user's machine and
//! only ever sent to intervals.icu.
//!
//! `intervals_activities` lists recent activities a page at a time and
//! `intervals_import_activity` downloads the activity's original recorded file
//! (FIT, GPX or TCX, usually gzip-compressed) into the uploads dir, so an
//! imported ride behaves exactly like one opened from disk.
//!
//! Activities that Intervals.icu synced from Strava can't be downloaded: Strava's
//! API terms stop Intervals.icu from sharing them. The list marks those as
//! unavailable instead of failing at import.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::PathBuf;

const DEFAULT_BASE_URL: &str = "https://intervals.icu/api/v1";
const PER_PAGE: usize = 10;
/// Intervals.icu can't page by offset, only by date range + limit, so page N
/// asks for the newest N×PER_PAGE activities and keeps the last PER_PAGE.
/// Cap it so a runaway "older" click can't ask for thousands.
const MAX_PAGE: u32 = 50;

/// Debug builds can point at a mock server for local testing:
/// `CYCLEMETRY_INTERVALS_BASE=http://127.0.0.1:8787/api/v1 pnpm dev`.
fn base_url() -> String {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("CYCLEMETRY_INTERVALS_BASE") {
        let url = url.trim().trim_end_matches('/').to_string();
        if !url.is_empty() {
            return url;
        }
    }
    DEFAULT_BASE_URL.to_string()
}

// ─── Key persistence ──────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone)]
struct StoredKey {
    api_key: String,
    /// Athlete display name, for the "connected as …" UI.
    athlete: Option<String>,
}

fn key_file() -> PathBuf {
    crate::app_data_base().join("intervals-icu.json")
}

fn load_key() -> Option<StoredKey> {
    let bytes = std::fs::read(key_file()).ok()?;
    let stored: StoredKey = serde_json::from_slice(&bytes).ok()?;
    (!stored.api_key.trim().is_empty()).then_some(stored)
}

fn save_key(stored: &StoredKey) -> Result<(), String> {
    let path = key_file();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    let json = serde_json::to_vec_pretty(stored).map_err(|e| e.to_string())?;
    std::fs::write(&path, json)
        .map_err(|e| format!("Failed to store Intervals.icu API key: {e}"))?;
    // Owner-only on unix: the key grants read/write access to the athlete's
    // Intervals.icu account.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[derive(Serialize)]
pub struct IntervalsStatus {
    connected: bool,
    athlete: Option<String>,
}

fn status_from(stored: Option<&StoredKey>) -> IntervalsStatus {
    IntervalsStatus {
        connected: stored.is_some(),
        athlete: stored.and_then(|s| s.athlete.clone()),
    }
}

#[tauri::command]
pub fn intervals_status() -> IntervalsStatus {
    status_from(load_key().as_ref())
}

#[tauri::command]
pub fn intervals_disconnect() -> Result<(), String> {
    match std::fs::remove_file(key_file()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Failed to remove Intervals.icu API key: {e}")),
    }
}

// ─── HTTP ─────────────────────────────────────────────────────────────────────

async fn get(path: &str, api_key: &str) -> Result<reqwest::Response, String> {
    crate::http_client()
        .get(format!("{}{path}", base_url()))
        .basic_auth("API_KEY", Some(api_key))
        .send()
        .await
        .map_err(|e| format!("Could not reach Intervals.icu: {e}"))
}

/// Map an error response to a message the picker can show as-is.
async fn api_error(resp: reqwest::Response, what: &str) -> String {
    let status = resp.status().as_u16();
    match status {
        401 | 403 => "Intervals.icu didn't accept the API key. Check it under Settings → \
             Developer Settings on intervals.icu, then connect again."
            .into(),
        429 => "Intervals.icu rate limit reached. Wait a minute and try again.".into(),
        _ => {
            let body = resp.text().await.unwrap_or_default();
            let snippet: String = body.chars().take(300).collect();
            format!("Intervals.icu {what} failed: HTTP {status} {snippet}")
                .trim()
                .to_string()
        }
    }
}

#[derive(Deserialize)]
struct ApiAthlete {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    firstname: Option<String>,
    #[serde(default)]
    lastname: Option<String>,
}

fn athlete_name(a: &ApiAthlete) -> Option<String> {
    if let Some(name) = a.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        return Some(name.to_string());
    }
    let name = format!(
        "{} {}",
        a.firstname.as_deref().unwrap_or(""),
        a.lastname.as_deref().unwrap_or("")
    )
    .trim()
    .to_string();
    (!name.is_empty()).then_some(name)
}

/// Check the key against intervals.icu (athlete `0` means "whoever owns this
/// key") and store it only once it works.
#[tauri::command]
pub async fn intervals_connect(api_key: String) -> Result<IntervalsStatus, String> {
    let api_key = api_key.trim().to_string();
    if api_key.is_empty() {
        return Err("Paste your Intervals.icu API key first.".into());
    }
    let resp = get("/athlete/0", &api_key).await?;
    if !resp.status().is_success() {
        return Err(api_error(resp, "key check").await);
    }
    let athlete: ApiAthlete = resp
        .json()
        .await
        .map_err(|e| format!("Intervals.icu athlete response malformed: {e}"))?;
    let stored = StoredKey {
        api_key,
        athlete: athlete_name(&athlete),
    };
    save_key(&stored)?;
    Ok(status_from(Some(&stored)))
}

// ─── Training zones ───────────────────────────────────────────────────────────

/// One entry of the athlete's `sportSettings`. Intervals.icu returns many more
/// fields; only the zone anchors and bounds are read.
#[derive(Deserialize, Default)]
struct ApiSportSettings {
    #[serde(default)]
    types: Vec<String>,
    #[serde(default)]
    ftp: Option<f64>,
    #[serde(default)]
    lthr: Option<f64>,
    #[serde(default)]
    max_hr: Option<f64>,
    /// Upper bounds in % of FTP, lowest zone first (the last is usually a
    /// sentinel like 999).
    #[serde(default)]
    power_zones: Option<Vec<serde_json::Value>>,
    /// Upper bounds in bpm, lowest zone first (the last is the max HR).
    #[serde(default)]
    hr_zones: Option<Vec<serde_json::Value>>,
}

#[derive(Deserialize)]
struct ApiAthleteSettings {
    #[serde(default, rename = "sportSettings")]
    sport_settings: Vec<ApiSportSettings>,
}

/// The rider's cycling zones as Intervals.icu has them, in the shape the
/// editor stores in its Settings (and the renderer reads as `rider_zones`).
#[derive(Serialize, Debug, PartialEq, Default)]
pub struct IntervalsZones {
    ftp: Option<f64>,
    threshold_hr: Option<f64>,
    max_hr: Option<f64>,
    power_zones: Option<Vec<f64>>,
    hr_zones: Option<Vec<f64>>,
}

fn numbers(values: Option<Vec<serde_json::Value>>) -> Option<Vec<f64>> {
    let out: Vec<f64> = values?
        .iter()
        .filter_map(serde_json::Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .collect();
    (!out.is_empty()).then_some(out)
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite() && *v > 0.0)
}

/// Pick the cycling entry ("Ride", else any bike type, else the first) and
/// keep only what zones need.
fn zones_from(settings: ApiAthleteSettings) -> Option<IntervalsZones> {
    let mut all = settings.sport_settings;
    let pick = all
        .iter()
        .position(|s| s.types.iter().any(|t| t == "Ride"))
        .or_else(|| {
            all.iter()
                .position(|s| s.types.iter().any(|t| t.contains("Ride")))
        })
        .unwrap_or(0);
    if all.is_empty() {
        return None;
    }
    let s = all.swap_remove(pick);
    let zones = IntervalsZones {
        ftp: positive(s.ftp),
        threshold_hr: positive(s.lthr),
        max_hr: positive(s.max_hr),
        power_zones: numbers(s.power_zones),
        hr_zones: numbers(s.hr_zones),
    };
    (zones != IntervalsZones::default()).then_some(zones)
}

/// Read the connected athlete's cycling FTP, heart-rate anchors and zone
/// bounds, for coloring meters, gauges and plots by zone.
#[tauri::command]
pub async fn intervals_zones() -> Result<IntervalsZones, String> {
    let api_key = require_key()?;
    let resp = get("/athlete/0", &api_key).await?;
    if !resp.status().is_success() {
        return Err(api_error(resp, "zone lookup").await);
    }
    let settings: ApiAthleteSettings = resp
        .json()
        .await
        .map_err(|e| format!("Intervals.icu athlete response malformed: {e}"))?;
    zones_from(settings).ok_or_else(|| {
        "Intervals.icu has no FTP or heart-rate zones for cycling yet. Set them under \
         Settings → Cycling on intervals.icu, or enter them here."
            .into()
    })
}

fn require_key() -> Result<String, String> {
    load_key()
        .map(|s| s.api_key)
        .ok_or_else(|| "Not connected to Intervals.icu.".into())
}

// ─── Activity listing ─────────────────────────────────────────────────────────

/// One activity from `GET /athlete/0/activities`. Intervals.icu returns many
/// more fields; only these are read.
#[derive(Deserialize)]
struct ApiActivity {
    /// e.g. "i12345678". Kept as a string; never parsed.
    id: serde_json::Value,
    #[serde(default)]
    name: Option<String>,
    #[serde(default, rename = "type")]
    sport_type: Option<String>,
    /// UTC, e.g. "2026-12-10T14:03:00Z".
    #[serde(default)]
    start_date: Option<String>,
    /// Athlete-local wall time without offset, e.g. "2026-12-10T09:03:00".
    #[serde(default)]
    start_date_local: Option<String>,
    #[serde(default)]
    elapsed_time: Option<f64>,
    #[serde(default)]
    moving_time: Option<f64>,
    #[serde(default)]
    distance: Option<f64>,
    /// "GARMIN_CONNECT", "STRAVA", "UPLOAD", "ZWIFT", …
    #[serde(default)]
    source: Option<String>,
    /// Present on activities whose data Intervals.icu can't share via the API
    /// (Strava-synced ones), explaining why.
    #[serde(default, rename = "_note")]
    note: Option<String>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct IntervalsActivityItem {
    id: String,
    name: String,
    sport_type: Option<String>,
    start_ms: i64,
    /// Athlete-local "YYYY-MM-DD", used for the saved file's name.
    start_day: Option<String>,
    duration_s: Option<f64>,
    distance_m: Option<f64>,
    /// Set when the activity can't be downloaded; the text says why.
    unavailable: Option<String>,
}

fn id_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn parse_start_ms(a: &ApiActivity) -> i64 {
    if let Some(ms) = a
        .start_date
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.timestamp_millis())
    {
        return ms;
    }
    // No UTC time: treat the local wall time as UTC. Only used for display
    // and sorting, so being off by the athlete's offset is harmless.
    a.start_date_local
        .as_deref()
        .and_then(|s| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok())
        .map(|t| t.and_utc().timestamp_millis())
        .unwrap_or(0)
}

const STRAVA_UNAVAILABLE: &str = "Synced from Strava. Strava doesn't let Intervals.icu share \
     these, so export the file from Strava instead, or connect your bike computer to \
     Intervals.icu directly.";

fn to_item(a: ApiActivity) -> IntervalsActivityItem {
    let start_ms = parse_start_ms(&a);
    let start_day = a
        .start_date_local
        .as_deref()
        .or(a.start_date.as_deref())
        .and_then(|s| s.get(..10))
        .map(str::to_string);
    let from_strava = a.source.as_deref() == Some("STRAVA");
    let unavailable = if a.note.is_some() || from_strava {
        Some(if from_strava {
            STRAVA_UNAVAILABLE.to_string()
        } else {
            a.note.clone().unwrap_or_default()
        })
    } else {
        None
    };
    let name = a
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .or_else(|| a.sport_type.clone())
        .unwrap_or_else(|| "Activity".to_string());
    IntervalsActivityItem {
        id: id_string(&a.id),
        name,
        sport_type: a.sport_type,
        start_ms,
        start_day,
        duration_s: a
            .elapsed_time
            .or(a.moving_time)
            .filter(|d| d.is_finite() && *d > 0.0),
        distance_m: a.distance.filter(|d| d.is_finite() && *d > 0.0),
        unavailable,
    }
}

/// Keep page `page` (1-based) out of the newest-first list.
fn page_slice(mut items: Vec<IntervalsActivityItem>, page: u32) -> Vec<IntervalsActivityItem> {
    items.sort_by_key(|a| std::cmp::Reverse(a.start_ms));
    let start = (page.max(1) as usize - 1) * PER_PAGE;
    items.into_iter().skip(start).take(PER_PAGE).collect()
}

#[derive(Serialize)]
pub struct IntervalsPage {
    items: Vec<IntervalsActivityItem>,
    has_more: bool,
}

#[tauri::command]
pub async fn intervals_activities(page: u32) -> Result<IntervalsPage, String> {
    let api_key = require_key()?;
    let page = page.clamp(1, MAX_PAGE);
    let limit = page as usize * PER_PAGE;
    // `newest` is a local date; tomorrow covers every time zone's "today".
    let newest = (chrono::Utc::now() + chrono::TimeDelta::days(1))
        .format("%Y-%m-%d")
        .to_string();
    let path = format!("/athlete/0/activities?oldest=2000-01-01&newest={newest}&limit={limit}");
    let resp = get(&path, &api_key).await?;
    if !resp.status().is_success() {
        return Err(api_error(resp, "activity listing").await);
    }
    let activities: Vec<ApiActivity> = resp
        .json()
        .await
        .map_err(|e| format!("Intervals.icu activities response malformed: {e}"))?;
    let has_more = activities.len() >= limit && page < MAX_PAGE;
    let items = page_slice(activities.into_iter().map(to_item).collect(), page);
    Ok(IntervalsPage { items, has_more })
}

// ─── Import: original file → uploads dir ──────────────────────────────────────

/// Activity ids come back from our own listing, but they end up in a URL path,
/// so refuse anything that isn't a plain token.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Intervals.icu serves downloads gzip-compressed; plain files pass through.
fn maybe_gunzip(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if bytes.len() < 2 || bytes[0] != 0x1f || bytes[1] != 0x8b {
        return Ok(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len() * 4);
    flate2::read::MultiGzDecoder::new(&bytes[..])
        .read_to_end(&mut out)
        .map_err(|e| format!("Could not unpack the downloaded activity: {e}"))?;
    Ok(out)
}

/// Sniff the format from content, since the download URL has no extension.
fn detect_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 12 && &bytes[8..12] == b".FIT" {
        return Some("fit");
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    if head.contains("TrainingCenterDatabase") {
        return Some("tcx");
    }
    if head.contains("<gpx") {
        return Some("gpx");
    }
    None
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim().to_string();
    let out: String = trimmed.chars().take(80).collect();
    if out.is_empty() {
        "intervals-activity".into()
    } else {
        out
    }
}

/// "2026-12-10 Morning Ride.fit", with " 2", " 3"… when a different file
/// already has that name. Re-importing the same activity reuses its file.
fn choose_filename(dir: &std::path::Path, stem: &str, ext: &str, bytes: &[u8]) -> String {
    for n in 1..1000 {
        let filename = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem} {n}.{ext}")
        };
        match std::fs::read(dir.join(&filename)) {
            Ok(existing) if existing == bytes => return filename,
            Ok(_) => continue,
            Err(_) if dir.join(&filename).symlink_metadata().is_ok() => continue,
            Err(_) => return filename,
        }
    }
    format!("{stem} {}.{ext}", chrono::Utc::now().timestamp_millis())
}

async fn download(id: &str, api_key: &str) -> Result<Vec<u8>, String> {
    // The original recording first; `fit-file` is Intervals.icu's own FIT
    // export, built from the streams, for activities with no stored original.
    for (path, what) in [
        (format!("/activity/{id}/file"), "download"),
        (format!("/activity/{id}/fit-file"), "FIT export"),
    ] {
        let resp = get(&path, api_key).await?;
        let status = resp.status().as_u16();
        if status == 404 {
            continue;
        }
        if !resp.status().is_success() {
            return Err(api_error(resp, what).await);
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Intervals.icu download was cut off: {e}"))?;
        if bytes.is_empty() {
            continue;
        }
        return maybe_gunzip(bytes.to_vec());
    }
    Err("Intervals.icu has no recorded file for this activity (manual entries have none).".into())
}

/// Download an activity's file into the uploads dir and return the saved
/// filename; the frontend then loads it through the normal saved-activity path.
#[tauri::command]
pub async fn intervals_import_activity(
    id: String,
    name: String,
    start_day: Option<String>,
) -> Result<String, String> {
    if !valid_id(&id) {
        return Err("Unexpected Intervals.icu activity id.".into());
    }
    let api_key = require_key()?;
    let bytes = download(&id, &api_key).await?;
    let ext = detect_extension(&bytes)
        .ok_or("Intervals.icu sent a file Cyclemetry can't read (expected FIT, GPX or TCX).")?;

    let day = start_day
        .as_deref()
        .filter(|d| d.len() == 10 && d.chars().all(|c| c.is_ascii_digit() || c == '-'));
    let stem = sanitize_filename(&match day {
        Some(d) => format!("{d} {}", name.trim()),
        None => name,
    });
    let dir = crate::uploads_dir();
    let filename = choose_filename(&dir, &stem, ext, &bytes);
    let dest = dir.join(&filename);
    std::fs::write(&dest, &bytes).map_err(|e| format!("Failed to save imported activity: {e}"))?;

    // Fail here, with the file removed, rather than leave an unreadable entry
    // in the picker.
    if let Err(e) = crate::render::activity::Activity::from_file(&dest.to_string_lossy()) {
        std::fs::remove_file(&dest).ok();
        return Err(format!("The downloaded activity couldn't be read: {e}"));
    }
    Ok(filename)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(json: &str) -> ApiActivity {
        serde_json::from_str(json).expect("valid activity json")
    }

    #[test]
    fn maps_a_garmin_activity() {
        let item = to_item(api(r#"{"id":"i1234","name":" Morning Ride ","type":"Ride",
                "start_date":"2026-12-10T14:03:00Z","start_date_local":"2026-12-10T09:03:00",
                "elapsed_time":3600,"moving_time":3400,"distance":30123.4,
                "source":"GARMIN_CONNECT","icu_training_load":55}"#));
        assert_eq!(item.id, "i1234");
        assert_eq!(item.name, "Morning Ride");
        assert_eq!(item.start_day.as_deref(), Some("2026-12-10"));
        assert_eq!(item.start_ms, 1_796_911_380_000);
        assert_eq!(item.duration_s, Some(3600.0));
        assert_eq!(item.distance_m, Some(30123.4));
        assert!(item.unavailable.is_none());
    }

    #[test]
    fn marks_strava_activities_unavailable() {
        let item = to_item(api(
            r#"{"id":"i9","source":"STRAVA","start_date_local":"2026-12-09T07:00:00",
                "_note":"STRAVA activities are not available via the API"}"#,
        ));
        assert_eq!(item.unavailable.as_deref(), Some(STRAVA_UNAVAILABLE));
        assert_eq!(item.name, "Activity");
        assert!(item.start_ms > 0);
    }

    #[test]
    fn numeric_ids_and_missing_fields() {
        let item = to_item(api(r#"{"id":42,"type":"VirtualRide","distance":0}"#));
        assert_eq!(item.id, "42");
        assert_eq!(item.name, "VirtualRide");
        assert_eq!(item.start_ms, 0);
        assert!(item.distance_m.is_none());
    }

    #[test]
    fn pages_newest_first() {
        let items: Vec<_> = (0..25)
            .map(|i| {
                to_item(api(&format!(
                    r#"{{"id":"i{i}","start_date":"2026-01-{:02}T10:00:00Z"}}"#,
                    i + 1
                )))
            })
            .collect();
        let page2 = page_slice(items, 2);
        assert_eq!(page2.len(), 10);
        assert_eq!(page2[0].id, "i14");
        assert_eq!(page2[9].id, "i5");
    }

    #[test]
    fn reads_cycling_zones() {
        let json = r#"{"sportSettings":[
            {"types":["Run"],"ftp":null,"lthr":175,"max_hr":195,"hr_zones":[150,160]},
            {"types":["Ride","VirtualRide"],"ftp":260,"lthr":182,"max_hr":200,
             "power_zones":[55,75,90,105,120,150,999],
             "hr_zones":[146,162,170,181,186,191,200]}
        ]}"#;
        let z = zones_from(serde_json::from_str(json).unwrap()).unwrap();
        assert_eq!(z.ftp, Some(260.0));
        assert_eq!(z.threshold_hr, Some(182.0));
        assert_eq!(z.power_zones.as_ref().unwrap().len(), 7);
        assert_eq!(z.hr_zones.as_ref().unwrap()[0], 146.0);

        let empty = r#"{"sportSettings":[{"types":["Ride"]}]}"#;
        assert!(zones_from(serde_json::from_str(empty).unwrap()).is_none());
        assert!(zones_from(serde_json::from_str("{}").unwrap()).is_none());
    }

    #[test]
    fn rejects_odd_ids() {
        assert!(valid_id("i12345"));
        assert!(!valid_id("../athlete"));
        assert!(!valid_id("i1?x=1"));
        assert!(!valid_id(""));
    }

    #[test]
    fn gunzips_and_sniffs() {
        use std::io::Write;
        let mut fit = vec![14u8, 0x10, 0, 0, 0, 0, 0, 0];
        fit.extend_from_slice(b".FIT");
        fit.extend_from_slice(&[0; 8]);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&fit).unwrap();
        let unpacked = maybe_gunzip(gz.finish().unwrap()).unwrap();
        assert_eq!(unpacked, fit);
        assert_eq!(detect_extension(&unpacked), Some("fit"));
        assert_eq!(maybe_gunzip(fit.clone()).unwrap(), fit);
        assert_eq!(
            detect_extension(b"<?xml version=\"1.0\"?><gpx version=\"1.1\">"),
            Some("gpx")
        );
        assert_eq!(
            detect_extension(b"<?xml version=\"1.0\"?><TrainingCenterDatabase>"),
            Some("tcx")
        );
        assert_eq!(detect_extension(b"{\"error\":1}"), None);
    }

    #[test]
    fn filenames_are_safe_and_unique() {
        assert_eq!(
            sanitize_filename("2026-12-10 Ride: A/B?"),
            "2026-12-10 Ride- A-B-"
        );
        assert_eq!(sanitize_filename(" .. "), "intervals-activity");
        let dir = std::env::temp_dir().join(format!("cm-intervals-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Ride.fit"), b"one").unwrap();
        assert_eq!(choose_filename(&dir, "Ride", "fit", b"one"), "Ride.fit");
        assert_eq!(choose_filename(&dir, "Ride", "fit", b"two"), "Ride 2.fit");
        std::fs::remove_dir_all(&dir).ok();
    }
}
