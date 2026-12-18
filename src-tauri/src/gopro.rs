//! GoPro GPS import: turn the GPS track inside a GoPro video into a saved
//! activity. The parsing lives in `render_core::gopro`; this side writes the
//! result into the uploads dir as a GPX, so the picker, the parse cache and
//! every later render treat it like any other activity file, and the 4 GiB
//! video is never copied.

use render_core::gopro;

/// Read the GPS track from the video at `path`, save it as a GPX in the
/// uploads dir and return the saved filename; the frontend then loads it
/// through the normal saved-activity path. Importing the same video again
/// reuses the file instead of adding a copy.
#[tauri::command]
pub async fn backend_import_gopro_video(path: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || import(&path, &crate::uploads_dir()))
        .await
        .map_err(|e| format!("GoPro import task failed: {e}"))?
}

fn import(path: &str, dir: &std::path::Path) -> Result<String, String> {
    let src = std::path::Path::new(path);
    if !src.exists() {
        return Err(format!("Video not found: {path}"));
    }
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("GoPro video");
    let gps = gopro::read_gps_file(path)?;
    let points = gopro::track_points(&gps)?;
    let gpx = gopro::to_gpx(&points, stem);

    let name = crate::intervals::clean_filename(&format!("{stem} GPS"), "GoPro GPS");
    let filename = crate::intervals::choose_filename(dir, &name, "gpx", gpx.as_bytes());
    let dest = dir.join(&filename);
    std::fs::write(&dest, &gpx).map_err(|e| format!("Failed to save the GPS track: {e}"))?;
    // Same guard as the Intervals.icu import: never leave an entry in the
    // picker that the activity reader then refuses.
    if let Err(e) = render_core::activity::Activity::from_file(&dest.to_string_lossy()) {
        std::fs::remove_file(&dest).ok();
        return Err(format!(
            "The GPS track from this video couldn't be read: {e}"
        ));
    }
    log::info!(
        "GoPro GPS import: {} points from {} saved as {filename}",
        points.len(),
        src.display()
    );
    Ok(filename)
}

/// UTC of the video's first frame from the GoPro's GPS clock, or `None` for
/// videos without a GPS-locked telemetry track. The video probe reports this
/// as the recording time: a GoPro writes its container `creation_time` from
/// the camera clock, usually local time stamped as UTC, while the GPS clock is
/// true UTC. It is also the anchor the imported track is timed from, so a
/// track read from a video lines up with that video exactly.
pub fn gps_start_utc_ms(path: &str) -> Option<i64> {
    let ext = std::path::Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "mp4" | "mov" | "360") {
        return None;
    }
    gopro::read_gps_file(path).ok()?.start_utc_ms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_non_gopro_files_fail_cleanly() {
        let dir = std::env::temp_dir().join(format!("cyclemetry-gopro-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(
            import("/nope/GX010001.MP4", &dir)
                .unwrap_err()
                .contains("not found")
        );
        let fake = dir.join("phone.mp4");
        std::fs::write(&fake, b"\0\0\0\x10ftypisom\0\0\0\0").unwrap();
        let err = import(&fake.to_string_lossy(), &dir).unwrap_err();
        assert!(
            err.contains("isn't an MP4") || err.contains("no GoPro telemetry"),
            "{err}"
        );
        assert!(gps_start_utc_ms(&fake.to_string_lossy()).is_none());
        // Nothing was left behind in the uploads dir.
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "gpx"))
            .collect();
        assert!(left.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
