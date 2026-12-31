//! "Report a problem" details for a failed render.
//!
//! Keeps the most recent log lines in memory (fed by a `tauri_plugin_log`
//! target, so it works in dev and release alike) and gathers the system,
//! graphics card and FFmpeg details that render bug reports always need.
//! Nothing here sends anything: the report is opened as a prefilled GitHub
//! issue in the rider's browser, and only goes anywhere if they submit it.

use std::collections::VecDeque;
use std::process::Command;
use std::sync::Mutex;

/// How many log lines the in-memory buffer keeps.
const LOG_CAPACITY: usize = 300;
/// Longest single log line kept; FFmpeg can print very long lines.
const MAX_LINE_CHARS: usize = 400;
/// Most log lines put in one report.
const MAX_REPORT_LINES: usize = 40;
/// Longest error message put in a report.
const MAX_ERROR_CHARS: usize = 1500;
/// Budget for the URL-encoded issue body. GitHub rejects new-issue URLs much
/// past 8 KB, so older log lines are dropped until the body fits.
pub const MAX_ENCODED_BODY: usize = 6500;

/// Marks the first log line of a render (see `native_render` in lib.rs).
const RENDER_START_MARKER: &str = "native_render: requested";
/// Marks the line that names the chosen encoder (see `render_video`).
const ENCODER_MARKER: &str = "render_video: spawning FFmpeg";

static RECENT_LOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Log sink: called by the logger for every record at Info or above.
pub fn record_log_line(record: &log::Record) {
    let line = truncate_chars(&record.args().to_string(), MAX_LINE_CHARS);
    let mut buf = RECENT_LOG.lock().unwrap_or_else(|e| e.into_inner());
    if buf.len() >= LOG_CAPACITY {
        buf.pop_front();
    }
    buf.push_back(line);
}

fn recent_log() -> Vec<String> {
    RECENT_LOG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}

/// What the editor knows about the render that failed.
#[derive(Debug, Default, serde::Deserialize)]
pub struct RenderReportContext {
    pub export_format: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub template: Option<String>,
    pub duration_seconds: Option<f64>,
    pub has_video: Option<bool>,
}

/// System details gathered when the rider presses the button.
#[derive(Debug, Default)]
pub struct SystemInfo {
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub cpu_threads: Option<usize>,
    pub gpus: Vec<String>,
    pub ffmpeg: String,
}

pub fn gather_system_info() -> SystemInfo {
    SystemInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: os_description(),
        arch: std::env::consts::ARCH.to_string(),
        cpu_threads: std::thread::available_parallelism().ok().map(|n| n.get()),
        gpus: graphics_cards(),
        ffmpeg: ffmpeg_version(),
    }
}

/// Issue title and body for a failed render, built from the error, the
/// editor's context, the system details and the last render's log lines.
pub fn build_report(
    error: &str,
    ctx: &RenderReportContext,
    sys: &SystemInfo,
    log: &[String],
    home: Option<&str>,
) -> (String, String) {
    let error = scrub_home(&truncate_chars(error.trim(), MAX_ERROR_CHARS), home);
    let summary: String =
        truncate_chars(&error.split_whitespace().collect::<Vec<_>>().join(" "), 80);
    let title = format!("Render failed: {summary}");

    let render_lines = last_render_lines(log);
    let encoder = chosen_encoder(&render_lines).unwrap_or_else(|| "none chosen".to_string());
    let mut lines: Vec<String> = render_lines
        .iter()
        .rev()
        .take(MAX_REPORT_LINES)
        .rev()
        .map(|l| scrub_home(l, home))
        .collect();

    let size = match (ctx.width, ctx.height) {
        (Some(w), Some(h)) => format!("{w}x{h}"),
        _ => "unknown".to_string(),
    };
    let fps = ctx.fps.map_or("unknown".to_string(), |f| format!("{f}"));
    let length = ctx
        .duration_seconds
        .map_or("unknown".to_string(), |s| format!("{s:.1} s"));
    let gpus = if sys.gpus.is_empty() {
        "unknown".to_string()
    } else {
        sys.gpus.join("; ")
    };
    let threads = sys
        .cpu_threads
        .map_or("unknown".to_string(), |n| n.to_string());

    let head = [
        "A video export failed in Cyclemetry.".to_string(),
        String::new(),
        "_Filled in by the app's Report a problem button. Nothing has been sent yet: \
         look it over, remove anything you'd rather not share, then submit._"
            .to_string(),
        String::new(),
        "### Error".to_string(),
        "```text".to_string(),
        error.clone(),
        "```".to_string(),
        String::new(),
        "### Export".to_string(),
        format!(
            "- Format: {}",
            ctx.export_format.as_deref().unwrap_or("unknown")
        ),
        format!("- Size: {size} @ {fps} fps"),
        format!("- Length: {length}"),
        format!(
            "- With video: {}",
            match ctx.has_video {
                Some(true) => "yes",
                Some(false) => "no",
                None => "unknown",
            }
        ),
        format!(
            "- Template: {}",
            ctx.template
                .as_deref()
                .unwrap_or("unsaved/current template")
        ),
        format!("- Encoder: {encoder}"),
        String::new(),
        "### System".to_string(),
        format!("- Cyclemetry: {}", sys.app_version),
        format!("- OS: {} ({})", sys.os, sys.arch),
        format!("- CPU threads: {threads}"),
        format!("- Graphics: {gpus}"),
        format!("- FFmpeg: {}", scrub_home(&sys.ffmpeg, home)),
        String::new(),
    ]
    .join("\n");
    let tail = [
        String::new(),
        "### What I was doing".to_string(),
        "Describe what you were exporting and anything you changed right before it failed."
            .to_string(),
    ]
    .join("\n");

    // Drop the oldest log lines until the encoded body fits in a URL.
    loop {
        let body = assemble(&head, &lines, &tail);
        if url_encoded_len(&body) <= MAX_ENCODED_BODY || lines.is_empty() {
            return (title, body);
        }
        lines.remove(0);
    }
}

fn assemble(head: &str, lines: &[String], tail: &str) -> String {
    let log_block = if lines.is_empty() {
        "_No log lines were recorded for this render._".to_string()
    } else {
        // A stray ``` in a log line would end the code block early.
        let safe: Vec<String> = lines.iter().map(|l| l.replace("```", "'''")).collect();
        format!("```text\n{}\n```", safe.join("\n"))
    };
    format!("{head}\n### Last log lines\n{log_block}\n{tail}")
}

/// The log lines of the most recent render: everything from its start marker
/// on, or the whole buffer if the start has already scrolled out.
fn last_render_lines(log: &[String]) -> Vec<String> {
    let start = log
        .iter()
        .rposition(|l| l.contains(RENDER_START_MARKER))
        .unwrap_or(0);
    log[start..].to_vec()
}

/// The encoder named on the last render's "spawning FFmpeg … with X (mode)"
/// line, if FFmpeg got that far.
fn chosen_encoder(lines: &[String]) -> Option<String> {
    let line = lines.iter().rev().find(|l| l.contains(ENCODER_MARKER))?;
    let (_, after) = line.rsplit_once(" with ")?;
    let enc = after.trim();
    (!enc.is_empty()).then(|| enc.to_string())
}

/// Replaces the home directory with `~` so usernames stay out of reports.
fn scrub_home(text: &str, home: Option<&str>) -> String {
    match home {
        Some(h) if h.len() > 1 => {
            let out = text.replace(h, "~");
            // Windows paths can show up with either slash.
            if h.contains('\\') {
                out.replace(&h.replace('\\', "/"), "~")
            } else {
                out
            }
        }
        _ => text.to_string(),
    }
}

pub fn home_dir() -> Option<String> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var(var).ok().filter(|h| !h.is_empty())
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Length of `s` once percent-encoded the way lib.rs's
/// `url_encode_component` does it.
fn url_encoded_len(s: &str) -> usize {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => 1,
            _ => 3,
        })
        .sum()
}

// ─── System probes ────────────────────────────────────────────────────────────

/// Runs a short probe command and returns its stdout, or None if it failed.
fn probe(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up from the GUI app (CREATE_NO_WINDOW).
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn os_description() -> String {
    #[cfg(target_os = "macos")]
    {
        match probe("sw_vers", &["-productVersion"]) {
            Some(v) => format!("macOS {v}"),
            None => "macOS".to_string(),
        }
    }
    #[cfg(target_os = "windows")]
    {
        // "Microsoft Windows [Version 10.0.22631.4602]"
        probe("cmd", &["/C", "ver"]).unwrap_or_else(|| "Windows".to_string())
    }
    #[cfg(target_os = "linux")]
    {
        let distro = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                    .map(|v| v.trim_matches('"').to_string())
            })
            .unwrap_or_else(|| "Linux".to_string());
        match probe("uname", &["-r"]) {
            Some(k) => format!("{distro}, kernel {k}"),
            None => distro,
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        std::env::consts::OS.to_string()
    }
}

fn graphics_cards() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        probe("system_profiler", &["SPDisplaysDataType"])
            .map(|s| parse_macos_gpus(&s))
            .unwrap_or_default()
    }
    #[cfg(target_os = "windows")]
    {
        probe(
            "powershell",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_VideoController).Name",
            ],
        )
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
    }
    #[cfg(target_os = "linux")]
    {
        probe("lspci", &[])
            .map(|s| parse_lspci_gpus(&s))
            .unwrap_or_default()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Vec::new()
    }
}

/// "Chipset Model: Apple M2 Pro" lines from `system_profiler SPDisplaysDataType`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_macos_gpus(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| l.trim().strip_prefix("Chipset Model:"))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .collect()
}

/// Display controllers from `lspci`, without the bus address and class.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_lspci_gpus(out: &str) -> Vec<String> {
    const CLASSES: [&str; 3] = [
        "VGA compatible controller: ",
        "3D controller: ",
        "Display controller: ",
    ];
    out.lines()
        .filter_map(|l| {
            CLASSES
                .iter()
                .find_map(|c| l.split_once(c).map(|(_, name)| name.trim().to_string()))
        })
        .collect()
}

/// First line of `ffmpeg -version`, without the copyright notice.
fn ffmpeg_version() -> String {
    let bin = crate::render::scene::resolve_ffmpeg();
    let out = crate::render::scene::ffmpeg_command(&bin)
        .arg("-version")
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .next()
            .map(|l| l.split(" Copyright").next().unwrap_or(l).trim().to_string())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| "unknown".to_string()),
        Ok(_) => format!("{bin} (did not run)"),
        Err(e) => format!("{bin} (could not start: {e})"),
    }
}

/// Everything the "Report a problem" button needs, from the live log buffer.
pub fn render_failure_report(error: &str, ctx: &RenderReportContext) -> (String, String) {
    let sys = gather_system_info();
    let home = home_dir();
    build_report(error, ctx, &sys, &recent_log(), home.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sys() -> SystemInfo {
        SystemInfo {
            app_version: "0.4.3".into(),
            os: "Windows 11".into(),
            arch: "x86_64".into(),
            cpu_threads: Some(16),
            gpus: vec!["NVIDIA GeForce RTX 3060".into()],
            ffmpeg: "ffmpeg version 7.1".into(),
        }
    }

    #[test]
    fn keeps_only_the_last_render() {
        let log = vec![
            "old line".to_string(),
            "native_render: requested gpx=a.fit".to_string(),
            "render_video: spawning FFmpeg from x with libx264 (software)".to_string(),
            "native_render: requested gpx=b.fit".to_string(),
            "render_video: spawning FFmpeg from x with libopenh264 (software fallback)".to_string(),
            "Native render error: FFmpeg exited".to_string(),
        ];
        let lines = last_render_lines(&log);
        assert_eq!(lines.len(), 3);
        assert_eq!(
            chosen_encoder(&lines).as_deref(),
            Some("libopenh264 (software fallback)")
        );
    }

    #[test]
    fn no_encoder_when_ffmpeg_never_spawned() {
        let log = vec![
            "native_render: requested gpx=a.fit".to_string(),
            "Native render error: no encoder".to_string(),
        ];
        assert_eq!(chosen_encoder(&last_render_lines(&log)), None);
    }

    #[test]
    fn report_has_details_and_scrubs_home() {
        let log = vec![
            "native_render: requested gpx=/home/rider/rides/a.fit".to_string(),
            "render_video: spawning FFmpeg from /home/rider/ffmpeg with h264_nvenc (hardware)"
                .to_string(),
        ];
        let ctx = RenderReportContext {
            export_format: Some("stitched".into()),
            width: Some(1920),
            height: Some(1080),
            fps: Some(30.0),
            template: Some("Classic".into()),
            duration_seconds: Some(42.0),
            has_video: Some(true),
        };
        let (title, body) = build_report(
            "Failed writing /home/rider/Movies/out.mp4\n\nbroken pipe",
            &ctx,
            &sys(),
            &log,
            Some("/home/rider"),
        );
        assert_eq!(
            title,
            "Render failed: Failed writing ~/Movies/out.mp4 broken pipe"
        );
        assert!(body.contains("- Encoder: h264_nvenc (hardware)"));
        assert!(body.contains("- Graphics: NVIDIA GeForce RTX 3060"));
        assert!(body.contains("- Size: 1920x1080 @ 30 fps"));
        assert!(body.contains("~/rides/a.fit"));
        assert!(!body.contains("/home/rider"));
    }

    #[test]
    fn long_logs_are_trimmed_to_fit_a_url() {
        let mut log = vec!["native_render: requested gpx=a.fit".to_string()];
        for i in 0..200 {
            log.push(format!("ffmpeg: frame {i} {}", "x".repeat(300)));
        }
        let (_, body) = build_report("boom", &RenderReportContext::default(), &sys(), &log, None);
        assert!(url_encoded_len(&body) <= MAX_ENCODED_BODY);
        // The newest line survives; the oldest go first.
        assert!(body.contains("frame 199"));
        assert!(!body.contains("frame 150 "));
    }

    #[test]
    fn windows_home_with_either_slash() {
        let out = scrub_home(
            r"C:\Users\Rider\Videos\a.mp4 and C:/Users/Rider/x",
            Some(r"C:\Users\Rider"),
        );
        assert_eq!(out, r"~\Videos\a.mp4 and ~/x");
    }

    #[test]
    fn parses_gpu_lists() {
        let mac = "Graphics/Displays:\n\n    Apple M2 Pro:\n\n      Chipset Model: Apple M2 Pro\n      Type: GPU\n";
        assert_eq!(parse_macos_gpus(mac), vec!["Apple M2 Pro"]);
        let lspci = "00:02.0 VGA compatible controller: Intel Corporation UHD Graphics 630\n\
                     01:00.0 3D controller: NVIDIA Corporation TU117M\n\
                     00:1f.3 Audio device: Intel Corporation Cannon Lake";
        assert_eq!(
            parse_lspci_gpus(lspci),
            vec![
                "Intel Corporation UHD Graphics 630",
                "NVIDIA Corporation TU117M"
            ]
        );
    }
}
