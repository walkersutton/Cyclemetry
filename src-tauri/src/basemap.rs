//! OpenStreetMap basemaps for course plots with a `basemap` block.
//!
//! The renderer asks for the streets, water and parks inside a lon/lat box;
//! this fetches them once from the public Overpass API and keeps the raw
//! response on disk, so a ride's map is downloaded the first time it is
//! previewed and read from the cache for every later preview and render.
//! Overpass asks clients to identify themselves and keep request volume low;
//! one request per new map box (and none while a failed one cools down)
//! stays well inside that.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use render_core::basemap::{Basemap, BasemapSource, Detail, GeoBox, overpass_query};

const ENDPOINT: &str = "https://overpass-api.de/api/interpreter";
/// How long to wait before asking again after a failed download (offline,
/// rate-limited), so editing the template doesn't hammer the server.
const RETRY_AFTER: Duration = Duration::from_secs(120);
const TIMEOUT: Duration = Duration::from_secs(120);

enum Entry {
    Ready(Arc<Basemap>),
    Failed(Instant),
}

pub struct OverpassSource {
    dir: PathBuf,
    /// Also serializes downloads, so a burst of preview rebuilds for the same
    /// ride waits on one request instead of starting several.
    mem: Mutex<HashMap<String, Entry>>,
}

impl OverpassSource {
    pub fn new(dir: PathBuf) -> Self {
        OverpassSource {
            dir,
            mem: Mutex::new(HashMap::new()),
        }
    }

    fn cache_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.json"))
    }

    /// POST the query from a thread of its own: render code calls this from
    /// inside Tauri's async runtime, where blocking on a nested runtime
    /// would panic.
    fn download(query: String) -> Result<String, String> {
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("runtime: {e}"))?;
            rt.block_on(async move {
                let client = reqwest::Client::builder()
                    .user_agent(concat!(
                        "Cyclemetry/",
                        env!("CARGO_PKG_VERSION"),
                        " (+https://github.com/walkersutton/cyclemetry)"
                    ))
                    .timeout(TIMEOUT)
                    .build()
                    .map_err(|e| format!("client: {e}"))?;
                let resp = client
                    .post(ENDPOINT)
                    .form(&[("data", query)])
                    .send()
                    .await
                    .map_err(|e| format!("request: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("Overpass answered {}", resp.status()));
                }
                resp.text().await.map_err(|e| format!("body: {e}"))
            })
        })
        .join()
        .map_err(|_| "basemap download thread panicked".to_string())?
    }

    fn load(&self, bbox: &GeoBox, detail: Detail, key: &str) -> Result<Basemap, String> {
        let path = self.cache_path(key);
        if let Ok(json) = std::fs::read_to_string(&path) {
            if let Ok(map) = Basemap::from_overpass_json(&json, bbox) {
                return Ok(map);
            }
            // Corrupt or truncated cache file: fetch it again.
            std::fs::remove_file(&path).ok();
        }
        let json = Self::download(overpass_query(bbox, detail))?;
        let map = Basemap::from_overpass_json(&json, bbox)?;
        std::fs::create_dir_all(&self.dir).ok();
        let tmp = path.with_extension("json.part");
        if std::fs::write(&tmp, &json).is_ok() {
            std::fs::rename(&tmp, &path).ok();
        }
        Ok(map)
    }
}

impl BasemapSource for OverpassSource {
    fn basemap(&self, bbox: &GeoBox, detail: Detail) -> Option<Arc<Basemap>> {
        let key = format!("{}_{}", bbox.key(), detail.as_str());
        let mut mem = self.mem.lock().unwrap_or_else(|e| e.into_inner());
        match mem.get(&key) {
            Some(Entry::Ready(map)) => return Some(map.clone()),
            Some(Entry::Failed(at)) if at.elapsed() < RETRY_AFTER => return None,
            _ => {}
        }
        match self.load(bbox, detail, &key) {
            Ok(map) => {
                let map = Arc::new(map);
                mem.insert(key, Entry::Ready(map.clone()));
                Some(map)
            }
            Err(e) => {
                eprintln!("Basemap unavailable for {key}: {e}");
                mem.insert(key, Entry::Failed(Instant::now()));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_cached_map_without_downloading() {
        let dir = std::env::temp_dir().join(format!("cyclemetry-basemap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bbox = GeoBox {
            south: 1.0,
            west: 1.0,
            north: 2.0,
            east: 2.0,
        };
        let key = format!("{}_{}", bbox.key(), Detail::Region.as_str());
        std::fs::write(
            dir.join(format!("{key}.json")),
            r#"{"elements":[{"type":"way","tags":{"highway":"primary"},
                "geometry":[{"lat":1.2,"lon":1.2},{"lat":1.8,"lon":1.8}]}]}"#,
        )
        .unwrap();
        let source = OverpassSource::new(dir.clone());
        let map = source.basemap(&bbox, Detail::Region).expect("cached map");
        assert_eq!(map.features.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
