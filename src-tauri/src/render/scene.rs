/// Scene orchestration: builds caches, drives the frame loop, pipes to FFmpeg.
///
/// Optimization layout:
///   - One-time: parse GPX, interpolate, smooth, build chart/font caches, pre-render base frame
///   - Per-frame: blit base + chart marker + dynamic text → pipe raw RGBA to FFmpeg stdin
///   - Frame loop: producer thread renders rayon parallel chunks and sends frames through a
///     bounded channel; consumer (main thread) drains to FFmpeg stdin concurrently so render
///     and encode overlap instead of running back-to-back.
use rayon::prelude::*;
use std::collections::HashSet;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::render::activity::Activity;
use crate::render::frame::{SceneCache, render_frame};
use crate::render::template::Template;

/// Export codec/output, chosen by the user at render time.
///
/// ProRes 4444 is the default: visually lossless, hardware-accelerated on
/// macOS, and native in professional NLEs. QuickTime Animation (qtrle) is
/// lossless RGBA and decodes in consumer editors that lack ProRes support
/// (e.g. Adobe Premiere Elements on Windows), at ~1.1–1.9× the file size.
/// Both keep transparency and live in a `.mov` container.
///
/// Stitched is different in kind: it composites the overlay onto the user's
/// ride footage and emits a finished H.264 `.mp4` — no editor needed. It
/// requires a [`StitchOptions`] describing the source video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportFormat {
    #[default]
    ProRes4444,
    QtRle,
    Stitched,
}

impl ExportFormat {
    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "qtrle" => ExportFormat::QtRle,
            "prores" => ExportFormat::ProRes4444,
            "stitched" => ExportFormat::Stitched,
            other => {
                log::warn!("unknown export format '{other}', defaulting to ProRes 4444");
                ExportFormat::ProRes4444
            }
        }
    }
}

/// Source footage for a stitched export.
///
/// The frontend owns timeline alignment (camera wall clock + user offset), so
/// it hands over plain video-relative timing: `video_in` is where, in seconds
/// from the start of the footage file, the overlay's first rendered frame
/// lands. The frontend also clamps the scene window to the footage extent
/// before rendering, so the overlay and the trimmed footage cover the same
/// wall-clock span.
#[derive(Debug, Clone)]
pub struct StitchOptions {
    pub video_path: String,
    pub video_in: f64,
}

pub struct RenderProgress {
    pub frames_rendered: Arc<AtomicU64>,
    pub total_frames: Arc<AtomicU64>,
    pub cancelled: Arc<AtomicBool>,
    /// Set by the low-disk watchdog when the output volume runs low on space.
    /// Frame production stalls while true and resumes automatically once the
    /// user frees enough space — FFmpeg stays alive with the file open, so
    /// nothing already rendered is lost.
    pub paused_low_disk: Arc<AtomicBool>,
}

impl RenderProgress {
    pub fn new() -> Self {
        RenderProgress {
            frames_rendered: Arc::new(AtomicU64::new(0)),
            total_frames: Arc::new(AtomicU64::new(0)),
            cancelled: Arc::new(AtomicBool::new(false)),
            paused_low_disk: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn snapshot(&self) -> (u64, u64) {
        (
            self.frames_rendered.load(Ordering::Relaxed),
            self.total_frames.load(Ordering::Relaxed),
        )
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Full video render pipeline.
///
/// A stitched (MP4) export that fails on a hardware H.264 encoder is run
/// once more on a software encoder, so a GPU encoder that passes the
/// one-frame preflight but breaks partway through a real export (a driver
/// bug, a session limit) costs the rider time instead of the export.
///
/// TODO(Jan 2027): this retry is a safety net for the NVENC / Quick Sync /
/// AMF encoders added on Dec 30, 2026, which nobody could test on real
/// Windows or Linux GPUs before release. If logs and bug reports show no
/// "retrying with a software encoder" lines by the end of January 2027,
/// remove the retry (this wrapper, `should_retry_in_software` and the
/// `skip_hardware` flag) and rename `render_video_attempt` back.
#[allow(clippy::too_many_arguments)]
pub fn render_video(
    gpx_path: &str,
    template: &Template,
    output_path: &str,
    fonts_dir: &str,
    assets_dirs: &[&str],
    export_format: ExportFormat,
    stitch: Option<&StitchOptions>,
    full_frame: bool,
    progress: &RenderProgress,
) -> Result<(), String> {
    let mut used_hardware = false;
    let first = render_video_attempt(
        gpx_path,
        template,
        output_path,
        fonts_dir,
        assets_dirs,
        export_format,
        stitch,
        full_frame,
        progress,
        false,
        &mut used_hardware,
    );
    match first {
        Err(e) if should_retry_in_software(used_hardware, &e, progress) => {
            log::warn!(
                "render_video: hardware H.264 export failed, retrying with a software encoder: {e}"
            );
            progress.frames_rendered.store(0, Ordering::Relaxed);
            render_video_attempt(
                gpx_path,
                template,
                output_path,
                fonts_dir,
                assets_dirs,
                export_format,
                stitch,
                full_frame,
                progress,
                true,
                &mut used_hardware,
            )
        }
        other => other,
    }
}

/// Whether a failed render is worth one more try on a software encoder:
/// only when it ran on a hardware H.264 encoder, and not when the rider
/// cancelled or the disk filled up, which a retry can't fix.
fn should_retry_in_software(used_hardware: bool, error: &str, progress: &RenderProgress) -> bool {
    used_hardware
        && !progress.cancelled.load(Ordering::Relaxed)
        && error != "Render cancelled"
        && !error.starts_with("The disk filled up")
}

/// One run of the render pipeline. With `skip_hardware`, a stitched export
/// uses only software H.264 encoders. `used_hardware` is set once a
/// hardware H.264 encoder has been chosen for a stitched export.
#[allow(clippy::too_many_arguments)]
fn render_video_attempt(
    gpx_path: &str,
    template: &Template,
    output_path: &str,
    fonts_dir: &str,
    assets_dirs: &[&str],
    export_format: ExportFormat,
    stitch: Option<&StitchOptions>,
    // Transparent overlay exports crop to the union of visible elements by
    // default (smaller files + a placement-offset sidecar for the editor).
    // When `full_frame` is set, the overlay is emitted at the full canvas size
    // with transparent dead space instead, so it drops onto footage at 0,0 with
    // no offset. Ignored for stitched exports (the overlay is composited back to
    // full canvas anyway, so the internal crop is pure efficiency).
    full_frame: bool,
    progress: &RenderProgress,
    skip_hardware: bool,
    used_hardware: &mut bool,
) -> Result<(), String> {
    log::info!(
        "render_video: start gpx={gpx_path}, output={output_path}, assets_dirs={assets_dirs:?}"
    );
    let stitch = match (export_format, stitch) {
        (ExportFormat::Stitched, None) => {
            return Err("Stitched export requires a source video".to_string());
        }
        (ExportFormat::Stitched, some) => some,
        _ => None,
    };

    // --- Load and prepare activity data ---
    log::info!("render_video: loading activity");
    let activity = Activity::from_file(gpx_path)?;
    if progress.cancelled.load(Ordering::Relaxed) {
        return Err("Render cancelled".to_string());
    }
    log::info!(
        "render_video: activity loaded ({} samples)",
        activity.data_len()
    );
    // A time-lapse (`target_duration`) speeds the overlay up; the source footage
    // in a stitched export can't be sped up to match, so the two would desync.
    // Ignore compression for stitched and render the overlay at real time.
    let activity =
        if export_format == ExportFormat::Stitched && template.scene.target_duration.is_some() {
            log::warn!("render_video: ignoring target_duration for stitched export");
            let mut scene = template.scene.clone();
            scene.target_duration = None;
            activity.sample_for_scene(&scene, false)?
        } else {
            activity.sample_for_scene(&template.scene, false)?
        };
    if progress.cancelled.load(Ordering::Relaxed) {
        return Err("Render cancelled".to_string());
    }
    log::info!(
        "render_video: activity prepared at {}fps ({} frames)",
        template.scene.fps,
        activity.data_len()
    );

    let total_frames = activity.data_len();
    progress
        .total_frames
        .store(total_frames as u64, Ordering::Relaxed);

    // --- Build caches ---
    log::info!("render_video: building scene cache");
    let cache = SceneCache::build(&activity, template, fonts_dir, assets_dirs)
        .map_err(|e| format!("Cache build failed: {e}"))?;
    if progress.cancelled.load(Ordering::Relaxed) {
        return Err("Render cancelled".to_string());
    }
    log::info!("render_video: scene cache built");

    // --- Crop to the union of all visible elements ---
    // The overlay is mostly transparent; rasterising + piping + encoding the
    // full 4K frame is overhead. compute_crop_rect returns None when cropping
    // wouldn't pay off, in which case we keep the full-frame path.
    // A full-frame transparent export skips cropping entirely so the output
    // matches the canvas dimensions (dead space around the overlay). Stitched
    // always crops internally — the overlay is composited back to full canvas,
    // so cropping is a pure encode/pipe saving with no effect on the result.
    let crop = if full_frame && export_format != ExportFormat::Stitched {
        log::info!("render_video: full-frame export — skipping crop");
        None
    } else {
        log::info!("render_video: computing crop rect");
        crate::render::frame::compute_crop_rect(
            &activity,
            template,
            fonts_dir,
            Some(&progress.cancelled),
        )
    };
    if progress.cancelled.load(Ordering::Relaxed) {
        return Err("Render cancelled".to_string());
    }
    log::info!("render_video: crop rect computed");
    let (w, h) = match &crop {
        Some(c) => {
            log::info!(
                "render_video: cropping to {}x{} at offset ({},{}) — {:.0}% of {}x{} frame",
                c.w,
                c.h,
                c.x,
                c.y,
                100.0 * (c.w as f32 * c.h as f32) / (cache.width as f32 * cache.height as f32),
                cache.width,
                cache.height
            );
            (c.w, c.h)
        }
        // Ensure even dimensions (codec requirement)
        None => ((cache.width + 1) & !1, (cache.height + 1) & !1),
    };

    // Snapshot the full canvas before `cache` is moved into the producer
    // closure; needed for the placement sidecar after the render scope.
    let (full_w, full_h) = (cache.width, cache.height);

    // --- Spawn FFmpeg ---
    let ffmpeg_bin = resolve_ffmpeg();
    // The stitched output is the full canvas, rounded up to even dimensions.
    let export_size = ((full_w + 1) & !1, (full_h + 1) & !1);
    let encoder = select_ffmpeg_encoder(&ffmpeg_bin, export_format, export_size, skip_hardware)?;
    *used_hardware = export_format == ExportFormat::Stitched && encoder.mode == "hardware";
    log::info!(
        "render_video: spawning FFmpeg from {ffmpeg_bin} with {} ({})",
        encoder.codec,
        encoder.mode
    );
    let mut cmd = ffmpeg_command(&ffmpeg_bin);
    cmd.args(["-loglevel", "warning"]);
    if let Some(st) = stitch {
        // Input 0: source footage, trimmed to the export window. `-ss` before
        // `-i` seeks frame-accurately when re-encoding.
        let duration = total_frames as f64 / template.scene.fps as f64;
        cmd.args([
            "-ss",
            &format!("{:.3}", st.video_in.max(0.0)),
            "-t",
            &format!("{duration:.3}"),
            "-i",
            &st.video_path,
        ]);
    }
    cmd.args([
        "-f",
        "rawvideo",
        // Skia renders BGRA8888 natively; feeding bgra means FFmpeg does
        // zero per-frame swscale conversion before the encoder.
        "-pix_fmt",
        "bgra",
        "-s",
        &format!("{w}x{h}"),
        "-r",
        &template.scene.fps.to_string(),
        "-i",
        "-",
    ]);
    if stitch.is_some() {
        // Composite: footage scaled (letterboxed if aspect differs) to the
        // overlay canvas, cropped overlay placed at its canvas offset on top.
        // The overlay pipe runs at scene fps; `overlay` repeats its last frame
        // between updates, so higher-fps footage keeps its native cadence.
        let (cw, ch) = ((full_w + 1) & !1, (full_h + 1) & !1);
        let (ox, oy) = crop.as_ref().map_or((0, 0), |c| (c.x, c.y));
        let filter = format!(
            "[0:v]scale={cw}:{ch}:force_original_aspect_ratio=decrease,\
             pad={cw}:{ch}:-1:-1[bg];[bg][1:v]overlay={ox}:{oy}[out]"
        );
        cmd.args([
            "-filter_complex",
            &filter,
            "-map",
            "[out]",
            "-map",
            "0:a?",
            "-c:a",
            "aac",
            "-shortest",
        ]);
    }
    cmd.args(["-c:v", &encoder.codec])
        .args(encoder_output_args(&encoder.codec));
    if stitch.is_some() {
        cmd.args(stitched_quality_args(
            &encoder.codec,
            full_w,
            full_h,
            template.scene.fps,
        ));
        // faststart moves the moov atom up front so the file streams/scrubs
        // immediately when shared.
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.args(["-y", output_path])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut ffmpeg = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn FFmpeg ({ffmpeg_bin}): {e}"))?;

    let mut stdin = ffmpeg.stdin.take().unwrap();
    log::info!("render_video: FFmpeg spawned (PID {})", ffmpeg.id());

    // Drain stderr in a background thread to prevent pipe-buffer deadlock during
    // finalization: FFmpeg flushes encoder + writes moov atom and may emit >65 KB
    // of progress/stats to stderr. If we only read it after ffmpeg.wait(), the pipe
    // fills, FFmpeg blocks, and wait() deadlocks.
    // Log each stderr line as it arrives so finalization issues are visible in real time.
    // Collecting into Vec<String> lets us surface the last lines on failure.
    let stderr_drainer = ffmpeg.stderr.take().map(|stderr| {
        std::thread::spawn(move || -> Vec<String> {
            use std::io::BufRead;
            let mut lines = Vec::new();
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                log::warn!("ffmpeg: {line}");
                lines.push(line);
            }
            lines
        })
    });

    // --- Pipelined frame loop ---
    // Layout: producer renders rayon chunks → bounded channel → consumer writes to FFmpeg stdin.
    // Consumer runs in its own thread so the main scope thread can act as a cancel watchdog:
    // when cancelled, the watchdog kills FFmpeg, which breaks the stdin pipe and causes the
    // consumer's write_all to return EPIPE immediately — no more stuck write_all on disk I/O.
    let num_threads = rayon::current_num_threads();
    let chunk_size = (num_threads * 2).max(8);
    log::info!(
        "render_video: {total_frames} frames, {num_threads} rayon threads, chunk_size={chunk_size}"
    );

    let pipeline_start = Instant::now();

    // thread::scope guarantees all spawned threads finish before the scope exits,
    // allowing safe borrows of `cache`, `activity`, `template`, and `progress`.
    let scope_result: Result<(Duration, Duration), String> = std::thread::scope(|s| {
        // tx/rx are created INSIDE the scope so the producer can take ownership of tx.
        // With `move ||`, when producer exits it drops tx, which disconnects the channel
        // and lets consumer's rx.recv() return Err — without this, tx would live in the
        // outer function and rx.recv() would block forever after all frames are queued.
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(chunk_size);

        let cancelled = &progress.cancelled;
        let paused = &progress.paused_low_disk;

        let producer = s.spawn(move || -> (bool, Duration) {
            let mut sent = 0usize;
            let mut total_render = Duration::ZERO;
            while sent < total_frames {
                if cancelled.load(Ordering::Relaxed) {
                    return (true, total_render);
                }
                // Low disk space: stall instead of letting FFmpeg hit ENOSPC
                // (which corrupts the container — the moov index only lands at
                // finalization). The watchdog clears the flag once the user
                // frees space and the render picks up exactly where it left off.
                while paused.load(Ordering::Relaxed) {
                    if cancelled.load(Ordering::Relaxed) {
                        return (true, total_render);
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                let chunk_end = (sent + chunk_size).min(total_frames);
                let t0 = Instant::now();
                let frames: Vec<Vec<u8>> = (sent..chunk_end)
                    .into_par_iter()
                    .map(|i| render_frame(i, &cache, &activity, template, crop.as_ref(), None))
                    .collect();
                let render_elapsed = t0.elapsed();
                total_render += render_elapsed;
                log::debug!(
                    "chunk {sent}..{chunk_end}: render={:.0}ms",
                    render_elapsed.as_secs_f64() * 1000.0,
                );
                for frame in frames {
                    if tx.send(frame).is_err() {
                        return (false, total_render); // consumer stopped (error or cancel)
                    }
                    sent += 1;
                }
            }
            (false, total_render)
        });

        // Consumer thread: drain frames from the channel and write to FFmpeg stdin.
        // stdin is moved in so the pipe closes (EOF) when this thread exits.
        //
        // Blocking write_all: the kernel wakes the writer the instant pipe
        // space frees, so feed throughput tracks FFmpeg's encode rate exactly.
        // (The previous O_NONBLOCK + 1ms-sleep poll fed at best one pipe buffer
        // per scheduler quantum — an order-of-magnitude throughput tax that
        // dominated wall time once the frames themselves were cheap.)
        // Cancellation stays prompt: the watchdog below kills FFmpeg on cancel,
        // which breaks the pipe so write_all returns EPIPE immediately; we also
        // check the cancel flag once per frame (≤ one frame of latency).
        let cancelled_consumer = Arc::clone(&progress.cancelled);
        let frames_counter = Arc::clone(&progress.frames_rendered);
        let consumer = s.spawn(move || -> (Option<String>, Duration) {
            use std::io::Write as _;

            let drain_start = Instant::now();
            let mut frame_idx = 0usize;
            let mut consumer_err: Option<String> = None;
            let mut last_write_log = Instant::now();

            while let Ok(data) = rx.recv() {
                if cancelled_consumer.load(Ordering::Relaxed) {
                    break;
                }
                if last_write_log.elapsed() >= Duration::from_secs(5) {
                    log::info!(
                        "consumer: writing frame {frame_idx}/{total_frames} \
                         ({:.0}s elapsed)",
                        drain_start.elapsed().as_secs_f64()
                    );
                    last_write_log = Instant::now();
                }
                if let Err(e) = stdin.write_all(&data) {
                    // EPIPE = FFmpeg exited (cancel watchdog kill, or an encode
                    // error surfaced via stderr); silent for the cancel case.
                    let msg = e.to_string();
                    if !msg.contains("Broken pipe") && !msg.contains("os error 32") {
                        consumer_err = Some(format!("FFmpeg pipe error at frame {frame_idx}: {e}"));
                    }
                    break;
                }
                frame_idx += 1;
                frames_counter.store(frame_idx as u64, Ordering::Relaxed);
            }
            let total_drain = drain_start.elapsed();
            log::info!(
                "consumer: done — {frame_idx} frames in {:.1}s",
                total_drain.as_secs_f64()
            );
            (consumer_err, total_drain)
        });

        // Cancel watchdog: poll the cancel flag every 10ms.
        // When cancelled, kill FFmpeg — this breaks the stdin pipe so the consumer's
        // write_all returns EPIPE immediately instead of blocking until disk I/O drains.
        // Doubles as the disk watchdog: every couple of seconds it checks free
        // space on the output volume and pauses/resumes the producer. The resume
        // threshold sits above the pause threshold so the render doesn't flap
        // while the user is still deleting files.
        let output_volume = std::path::Path::new(output_path)
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let mut last_disk_check = Instant::now();
        loop {
            if cancelled.load(Ordering::Relaxed) {
                log::info!("render_video: cancel detected in watchdog — killing FFmpeg");
                let _ = ffmpeg.kill();
                break;
            }
            if consumer.is_finished() {
                break;
            }
            if last_disk_check.elapsed() >= Duration::from_secs(2) {
                last_disk_check = Instant::now();
                if let Some(free) = available_disk_bytes(&output_volume) {
                    let is_paused = paused.load(Ordering::Relaxed);
                    if !is_paused && free < DISK_PAUSE_BYTES {
                        log::warn!(
                            "render_video: pausing — only {} MB free on output volume \
                             (resumes above {} MB)",
                            free / 1_000_000,
                            DISK_RESUME_BYTES / 1_000_000
                        );
                        paused.store(true, Ordering::Relaxed);
                    } else if is_paused && free >= DISK_RESUME_BYTES {
                        log::info!(
                            "render_video: resuming — {} MB free on output volume",
                            free / 1_000_000
                        );
                        paused.store(false, Ordering::Relaxed);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let (consumer_err, total_drain) = consumer.join().expect("render consumer panicked");
        let (was_cancelled, total_render) = producer.join().expect("render producer panicked");

        if let Some(e) = consumer_err {
            return Err(e);
        }
        if was_cancelled || cancelled.load(Ordering::Relaxed) {
            return Err("Render cancelled".to_string());
        }
        Ok((total_render, total_drain))
    });

    // Frame production is over — whatever happens during finalization, the
    // render is no longer "paused" from the UI's point of view.
    progress.paused_low_disk.store(false, Ordering::Relaxed);
    log::info!("render_video: scope exited — stdin EOF sent, awaiting FFmpeg");

    let (total_render_time, total_drain_time) = match scope_result {
        Ok(t) => t,
        Err(e) => {
            let _ = ffmpeg.kill();
            let _ = ffmpeg.wait();
            // Collect FFmpeg stderr now — it explains why the scope failed (e.g. startup crash).
            let stderr_lines = stderr_drainer
                .and_then(|t| t.join().ok())
                .unwrap_or_default();
            if std::path::Path::new(output_path).exists() {
                let _ = std::fs::remove_file(output_path);
            }
            return if stderr_lines.is_empty() {
                Err(e)
            } else {
                Err(format!("{e}\nFFmpeg: {}", stderr_lines.join("\n")))
            };
        }
    };

    let total_elapsed = pipeline_start.elapsed();
    let fps_actual = total_frames as f64 / total_elapsed.as_secs_f64();
    log::info!(
        "render_video done: {total_frames} frames in {:.1}s @ {fps_actual:.1} fps  \
         | render {:.1}s ({:.1}ms/frame)  \
         | drain(encode) {:.1}s ({:.1}ms/frame)  \
         | overlap savings {:.1}s",
        total_elapsed.as_secs_f64(),
        total_render_time.as_secs_f64(),
        total_render_time.as_secs_f64() * 1000.0 / total_frames as f64,
        total_drain_time.as_secs_f64(),
        total_drain_time.as_secs_f64() * 1000.0 / total_frames as f64,
        (total_render_time + total_drain_time)
            .saturating_sub(total_elapsed)
            .as_secs_f64(),
    );

    // Poll FFmpeg exit while respecting mid-finalization cancel requests.
    // ffmpeg.wait() would block until FFmpeg exits with no cancel escape hatch;
    // try_wait() lets us interleave a cancel check every 50 ms.
    let finalize_start = Instant::now();
    log::info!("render_video: finalization started (FFmpeg mux/write)");
    let mut last_heartbeat = Instant::now();
    let status = loop {
        if progress.cancelled.load(Ordering::Relaxed) {
            log::info!("render_video: cancelled during finalization — killing FFmpeg");
            let _ = ffmpeg.kill();
            let _ = ffmpeg.wait();
            let _ = stderr_drainer.map(|t| t.join());
            if std::path::Path::new(output_path).exists() {
                let _ = std::fs::remove_file(output_path);
            }
            return Err("Render cancelled".to_string());
        }
        if last_heartbeat.elapsed() >= Duration::from_secs(5) {
            log::info!(
                "render_video: still finalizing… {:.1}s elapsed",
                finalize_start.elapsed().as_secs_f64()
            );
            last_heartbeat = Instant::now();
        }
        match ffmpeg
            .try_wait()
            .map_err(|e| format!("FFmpeg wait error: {e}"))?
        {
            Some(status) => break status,
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    log::info!(
        "render_video: finalization done in {:.1}s",
        finalize_start.elapsed().as_secs_f64()
    );

    let ffmpeg_stderr_lines = stderr_drainer
        .and_then(|t| t.join().ok())
        .unwrap_or_default();

    if !status.success() {
        let ffmpeg_stderr = ffmpeg_stderr_lines.join("\n");
        if std::path::Path::new(output_path).exists() {
            let _ = std::fs::remove_file(output_path);
        }
        // The low-disk watchdog pauses well before the volume fills, but
        // another process can still race it to zero. A partial MOV has no
        // index and is unusable, so all we can offer is a clear explanation.
        if ffmpeg_stderr.contains("No space left on device")
            || ffmpeg_stderr.contains("not enough space")
        {
            return Err(
                "The disk filled up while writing the video, so the export could not be saved. \
                 Free up space and export again."
                    .to_string(),
            );
        }
        return Err(if ffmpeg_stderr.is_empty() {
            format!("FFmpeg failed ({})", status)
        } else {
            format!("FFmpeg failed ({}): {ffmpeg_stderr}", status)
        });
    }

    let frames_written = progress.frames_rendered.load(Ordering::Relaxed);
    if frames_written == 0 {
        if std::path::Path::new(output_path).exists() {
            let _ = std::fs::remove_file(output_path);
        }
        return Err(format!(
            "Render produced no output ({total_frames} frames expected). \
             FFmpeg may be missing — install it via Homebrew: brew install ffmpeg"
        ));
    }

    // Cropped output is smaller than the footage canvas — record exactly where
    // it must be positioned so it isn't guessed-at in the editor later.
    // Stitched exports bake the placement in, so no sidecar is needed.
    if let Some(c) = crop {
        if stitch.is_none() {
            write_placement_sidecar(output_path, c, full_w, full_h);
        }
    }

    Ok(())
}

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Pause frame production when the output volume has less free space than
/// this. The margin covers what's already in flight when the pause lands
/// (up to one channel of raw frames, FFmpeg's internal buffering) plus the
/// moov/index write at finalization, with room to spare for other processes.
const DISK_PAUSE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Resume once free space recovers past this. Kept a little above the pause
/// threshold (hysteresis) so the render doesn't flap on/off while the user is
/// still emptying the trash.
const DISK_RESUME_BYTES: u64 = DISK_PAUSE_BYTES + 512 * 1024 * 1024;

/// Free bytes available to this process on the volume containing `path`.
/// `None` when the query fails (nonexistent path, exotic filesystem) — callers
/// treat that as "unknown" and never pause on it.
#[cfg(unix)]
pub(crate) fn available_disk_bytes(path: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut st) } == 0 {
        Some(st.f_bavail as u64 * st.f_frsize as u64)
    } else {
        None
    }
}

#[cfg(windows)]
pub(crate) fn available_disk_bytes(path: &std::path::Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory_name: *const u16,
            free_bytes_available: *mut u64,
            total_bytes: *mut u64,
            total_free_bytes: *mut u64,
        ) -> i32;
    }
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
    (ok != 0).then_some(avail)
}

/// Write a human-readable placement file next to the cropped `.mov`. The crop
/// trims the transparent margin, so the video is smaller than the footage
/// canvas and must be offset when composited. The file travels with the video
/// (it's keyed off the output path) so the offset is available whenever the
/// editor project is opened.
fn write_placement_sidecar(
    output_path: &str,
    crop: crate::render::frame::CropRect,
    full_w: u32,
    full_h: u32,
) {
    let (x, y, w, h) = (crop.x, crop.y, crop.w as i32, crop.h as i32);
    // Final Cut "Transform → Position" is measured from the project centre,
    // +X right and +Y up. Screen Y grows downward, hence the inversion.
    let fcp_x = (x + w / 2) - (full_w as i32 / 2);
    let fcp_y = (full_h as i32 / 2) - (y + h / 2);

    let name = std::path::Path::new(output_path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let body = format!(
        "Cyclemetry overlay placement\n\
         ============================\n\
         Overlay video : {name}\n\
         Overlay size  : {w} x {h} px\n\
         Full canvas   : {full_w} x {full_h} px  (match your footage resolution)\n\
         \n\
         The overlay was cropped to the region that actually contains pixels,\n\
         so it is smaller than the canvas. Position it over your footage as:\n\
         \n\
         Top-left placement (unambiguous):\n\
         \tx = {x} px , y = {y} px   from the top-left of the {full_w} x {full_h} canvas\n\
         \n\
         Final Cut Pro — select the overlay clip, open Transform, set Position\n\
         (assumes the FCP project/timeline is {full_w} x {full_h}):\n\
         \tX = {fcp_x}\n\
         \tY = {fcp_y}\n",
    );

    let sidecar = format!("{output_path}.placement.txt");
    match std::fs::write(&sidecar, body) {
        Ok(()) => log::info!("render_video: wrote placement info to {sidecar}"),
        Err(e) => log::warn!("failed to write placement sidecar {sidecar}: {e}"),
    }
}

pub(crate) fn resolve_ffmpeg() -> String {
    // On Windows the binary is ffmpeg.exe; on Unix it's ffmpeg.
    let bin_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };

    if let Ok(exe) = std::env::current_exe() {
        // Dev: {repo}/resources/ffmpeg[.exe] (skip zero-byte build stub)
        if let Some(root) = exe.ancestors().find(|p| p.join("resources").exists()) {
            let dev = root.join("resources").join(bin_name);
            if std::fs::metadata(&dev)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
            {
                ensure_executable(&dev);
                return dev.to_string_lossy().to_string();
            }
        }
        // Production macOS .app: exe is Contents/MacOS/cyclemetry,
        // Tauri resources land at Contents/Resources/
        if let Some(contents) = exe.parent().and_then(|p| p.parent()) {
            let bundled = contents.join("Resources").join(bin_name);
            if std::fs::metadata(&bundled)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
            {
                ensure_executable(&bundled);
                return bundled.to_string_lossy().to_string();
            }
        }
        // Production Windows: Tauri NSIS bundles resources next to the exe
        // (destination ".") or inside a resources/ subdirectory.  Check both.
        #[cfg(windows)]
        if let Some(exe_dir) = exe.parent() {
            for candidate in &[
                exe_dir.join(bin_name),
                exe_dir.join("resources").join(bin_name),
            ] {
                if std::fs::metadata(candidate)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
                {
                    log::info!("resolve_ffmpeg: found Windows bundled ffmpeg at {candidate:?}");
                    return candidate.to_string_lossy().to_string();
                }
            }
        }
        // Production Linux: depending on the bundle target, resources may sit
        // next to the executable or under a sibling lib/resources directory.
        #[cfg(target_os = "linux")]
        if let Some(exe_dir) = exe.parent() {
            let app_name = std::env::current_exe()
                .ok()
                .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
                .unwrap_or_else(|| "cyclemetry".to_string());
            for candidate in &[
                exe_dir.join(bin_name),
                exe_dir.join("resources").join(bin_name),
                exe_dir
                    .parent()
                    .unwrap_or(exe_dir)
                    .join("lib")
                    .join(&app_name)
                    .join(bin_name),
                exe_dir
                    .parent()
                    .unwrap_or(exe_dir)
                    .join("lib")
                    .join(&app_name)
                    .join("resources")
                    .join(bin_name),
            ] {
                if std::fs::metadata(candidate)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
                {
                    ensure_executable(candidate);
                    log::info!("resolve_ffmpeg: found Linux bundled ffmpeg at {candidate:?}");
                    return candidate.to_string_lossy().to_string();
                }
            }
        }
    }
    // Homebrew on macOS doesn't modify the system PATH visible to .app bundles.
    // Check known install locations before falling back to PATH lookup.
    for candidate in &[
        "/opt/homebrew/bin/ffmpeg", // Apple Silicon Homebrew
        "/usr/local/bin/ffmpeg",    // Intel Homebrew
    ] {
        let p = std::path::Path::new(candidate);
        if std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false) {
            log::info!("resolve_ffmpeg: using Homebrew ffmpeg at {candidate}");
            return candidate.to_string();
        }
    }

    log::warn!("resolve_ffmpeg: no ffmpeg found — falling back to PATH lookup");
    // On Windows, just "ffmpeg" works if it's on PATH (cmd resolves .exe automatically)
    "ffmpeg".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FfmpegEncoder {
    codec: String,
    mode: &'static str,
}

pub(crate) fn ffmpeg_command(ffmpeg_bin: &str) -> Command {
    #[cfg(windows)]
    {
        let mut cmd = Command::new(ffmpeg_bin);
        // Suppress the console window Windows opens for console-subsystem
        // executables when spawned from a GUI process (CREATE_NO_WINDOW).
        cmd.creation_flags(0x08000000);
        cmd
    }
    #[cfg(not(windows))]
    {
        Command::new(ffmpeg_bin)
    }
}

/// Per-codec output arguments appended after `-c:v <codec>`.
///
/// ProRes needs `-profile:v 4444` to select the alpha-carrying profile.
/// qtrle needs an explicit `-pix_fmt argb` — it's the only qtrle pixel format
/// with alpha, and relying on FFmpeg's automatic selection risks a build
/// silently picking `rgb24` and dropping the alpha channel.
/// H.264 (stitched export) gets 4:2:0 — the only universally-decodable
/// H.264 chroma layout (QuickTime and browsers reject 4:2:2 and up).
/// Quick Sync and AMF take it as `nv12` (the same 4:2:0 samples, laid out the
/// way GPU encoders read them); Quick Sync accepts nothing else.
fn encoder_output_args(codec: &str) -> &'static [&'static str] {
    if codec.starts_with("prores") {
        &["-profile:v", "4444"]
    } else if codec == "qtrle" {
        &["-pix_fmt", "argb"]
    } else if codec == "h264_qsv" || codec == "h264_amf" {
        &["-pix_fmt", "nv12"]
    } else if codec.starts_with("h264") || codec == "libx264" {
        &["-pix_fmt", "yuv420p"]
    } else if codec == "libopenh264" {
        // Defaults to constrained baseline; High adds CABAC and the 8x8
        // transform, which matter for an encoder already weaker than x264.
        &["-pix_fmt", "yuv420p", "-profile:v", "high"]
    } else {
        &[]
    }
}

/// Quality arguments for the stitched H.264 encode.
///
/// `h264_videotoolbox` is bitrate-driven and its default is far too low for
/// sports footage — target ~0.12 bits per pixel per frame (≈30 Mbps for
/// 4K30), in the ballpark of action-camera sources. libx264 does better
/// quality-per-bit with CRF, so it gets that instead. `libopenh264` is
/// bitrate-driven too, and writes a single keyframe for the whole file unless
/// given a GOP size, which would make the export painful to scrub. The
/// Windows/Linux GPU encoders (NVENC, Quick Sync, AMF) get the same bitrate
/// target as videotoolbox, plus the same 2-second GOP so their default
/// ~8-second keyframe spacing doesn't make scrubbing sluggish.
fn stitched_quality_args(codec: &str, w: u32, h: u32, fps: u32) -> Vec<String> {
    if codec == "libx264" {
        return ["-crf", "18", "-preset", "veryfast"]
            .map(String::from)
            .to_vec();
    }
    let bits_per_sec = (w as f64 * h as f64 * fps as f64 * 0.12) as u64;
    let mut args = vec!["-b:v".to_string(), bits_per_sec.to_string()];
    if codec == "libopenh264" || matches!(codec, "h264_nvenc" | "h264_qsv" | "h264_amf") {
        args.extend(["-g".to_string(), (fps * 2).max(1).to_string()]);
    }
    args
}

/// H.264 encoders for stitched exports with their mode, in order of preference.
///
/// Hardware first: Apple's VideoToolbox on macOS, then the GPU encoders the
/// Windows/Linux FFmpeg builds ship with — NVIDIA NVENC, Intel Quick Sync,
/// AMD AMF. Each is listed in those builds whether or not the machine has
/// that GPU or a working driver, so the preflight (a real one-frame encode at
/// the export size) is what decides; one that fails is skipped in a fraction
/// of a second and the next is tried.
///
/// The FFmpeg bundled on Windows/Linux is an LGPL build, which can't include
/// the GPL-licensed libx264; `libopenh264` is the software encoder it does
/// ship with, so it must stay in this list as the last resort.
const STITCHED_ENCODERS: [(&str, &str); 6] = [
    ("h264_videotoolbox", "hardware"),
    ("h264_nvenc", "hardware"),
    ("h264_qsv", "hardware"),
    ("h264_amf", "hardware"),
    ("libx264", "software"),
    ("libopenh264", "software"),
];

/// Size of the frame a preflight encodes. Software encoders and ProRes are
/// checked small, since they take any size. Hardware H.264 encoders are
/// checked at the real export size: GPU encoders have size limits (many
/// stop at 4096 pixels wide for H.264) that a small test frame would pass.
fn preflight_size(mode: &str, export_size: (u32, u32)) -> (u32, u32) {
    if mode == "hardware" {
        export_size
    } else {
        PREFLIGHT_DEFAULT_SIZE
    }
}

const PREFLIGHT_DEFAULT_SIZE: (u32, u32) = (640, 360);

/// First stitched encoder that is listed and passes `preflight`. An encoder
/// that fails preflight is skipped rather than ending the search.
/// With `skip_hardware`, only software encoders are considered.
fn select_stitched_encoder(
    encoders: Option<&HashSet<String>>,
    skip_hardware: bool,
    preflight: impl Fn(&str, &'static str) -> Result<(), String>,
) -> Result<FfmpegEncoder, String> {
    let mut failures = Vec::new();
    for (codec, mode) in STITCHED_ENCODERS {
        if skip_hardware && mode == "hardware" {
            continue;
        }
        if !encoder_is_listed(encoders, codec) {
            continue;
        }
        match preflight(codec, mode) {
            Ok(()) => {
                return Ok(FfmpegEncoder {
                    codec: codec.to_string(),
                    mode,
                });
            }
            Err(e) => {
                log::warn!("render_video: {codec} failed preflight, trying next encoder: {e}");
                failures.push(format!("{codec}: {e}"));
            }
        }
    }
    let mut message =
        "FFmpeg does not provide a working H.264 encoder for stitched export.".to_string();
    if !failures.is_empty() {
        message.push_str(&format!(" ({})", failures.join("; ")));
    }
    Err(message)
}

/// Select the encoder for the requested export format that this FFmpeg can
/// actually run.
///
/// ProRes 4444: Windows/Linux GPU encoders generally accelerate
/// H.264/HEVC/AV1, not ProRes 4444 with alpha, so `prores_ks` remains the
/// portable fallback unless FFmpeg gains another working ProRes hardware
/// encoder on those platforms.
///
/// QuickTime Animation (`qtrle`): software-only, built into every FFmpeg.
///
/// Stitched (H.264): see [`STITCHED_ENCODERS`].
///
/// `export_size` is the stitched output's size, used to preflight hardware
/// H.264 encoders at the size they'll really encode. `skip_hardware` limits
/// a stitched export to software H.264 encoders (the retry in
/// [`render_video`]).
fn select_ffmpeg_encoder(
    ffmpeg_bin: &str,
    format: ExportFormat,
    export_size: (u32, u32),
    skip_hardware: bool,
) -> Result<FfmpegEncoder, String> {
    if let Ok(codec) = std::env::var("CYCLEMETRY_FFMPEG_CODEC") {
        let codec = codec.trim();
        if !codec.is_empty() {
            log::warn!("render_video: using encoder override CYCLEMETRY_FFMPEG_CODEC={codec}");
            preflight_ffmpeg_encoder(ffmpeg_bin, codec)
                .map_err(|e| format!("FFmpeg encoder override '{codec}' failed preflight: {e}"))?;
            return Ok(FfmpegEncoder {
                codec: codec.to_string(),
                mode: "override",
            });
        }
    }

    if format == ExportFormat::QtRle {
        preflight_ffmpeg_encoder(ffmpeg_bin, "qtrle")
            .map_err(|e| format!("FFmpeg qtrle preflight failed: {e}"))?;
        return Ok(FfmpegEncoder {
            codec: "qtrle".to_string(),
            mode: "software",
        });
    }

    let encoders = match available_ffmpeg_encoders(ffmpeg_bin) {
        Ok(encoders) => Some(encoders),
        Err(e) => {
            log::warn!("render_video: unable to list FFmpeg encoders: {e}");
            None
        }
    };

    if format == ExportFormat::Stitched {
        return select_stitched_encoder(encoders.as_ref(), skip_hardware, |codec, mode| {
            preflight_ffmpeg_encoder_at(ffmpeg_bin, codec, preflight_size(mode, export_size))
        });
    }

    let should_try_videotoolbox = encoders
        .as_ref()
        .map(|e| e.contains("prores_videotoolbox"))
        .unwrap_or_else(|| cfg!(target_os = "macos"));
    if should_try_videotoolbox {
        match preflight_ffmpeg_encoder(ffmpeg_bin, "prores_videotoolbox") {
            Ok(()) => {
                return Ok(FfmpegEncoder {
                    codec: "prores_videotoolbox".to_string(),
                    mode: "hardware",
                });
            }
            Err(e) => {
                log::warn!(
                    "render_video: prores_videotoolbox is present but failed preflight; \
                     falling back to prores_ks: {e}"
                );
            }
        }
    } else if cfg!(target_os = "macos") {
        log::warn!("render_video: prores_videotoolbox is not available in this FFmpeg build");
    }

    if encoder_is_listed(encoders.as_ref(), "prores_ks") {
        preflight_ffmpeg_encoder(ffmpeg_bin, "prores_ks")
            .map_err(|e| format!("FFmpeg prores_ks preflight failed: {e}"))?;
        return Ok(FfmpegEncoder {
            codec: "prores_ks".to_string(),
            mode: "software",
        });
    }

    Err("FFmpeg does not provide a working ProRes 4444 encoder. Install an FFmpeg build with prores_ks support.".to_string())
}

fn available_ffmpeg_encoders(ffmpeg_bin: &str) -> Result<HashSet<String>, String> {
    let output = ffmpeg_command(ffmpeg_bin)
        .args(["-hide_banner", "-encoders"])
        .output()
        .map_err(|e| format!("failed to run '{ffmpeg_bin} -encoders': {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("'{ffmpeg_bin} -encoders' exited with {}", output.status)
        } else {
            format!(
                "'{ffmpeg_bin} -encoders' exited with {}: {stderr}",
                output.status
            )
        });
    }

    Ok(parse_ffmpeg_encoder_names(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

fn parse_ffmpeg_encoder_names(output: &str) -> HashSet<String> {
    output
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .map(str::to_string)
        .collect()
}

fn encoder_is_listed(encoders: Option<&HashSet<String>>, codec: &str) -> bool {
    encoders.map(|e| e.contains(codec)).unwrap_or(true)
}

fn preflight_ffmpeg_encoder(ffmpeg_bin: &str, codec: &str) -> Result<(), String> {
    preflight_ffmpeg_encoder_at(ffmpeg_bin, codec, PREFLIGHT_DEFAULT_SIZE)
}

/// Encode one blank `w`x`h` frame with `codec` and discard it, to find out
/// whether this FFmpeg and this machine can really run that encoder.
fn preflight_ffmpeg_encoder_at(
    ffmpeg_bin: &str,
    codec: &str,
    (w, h): (u32, u32),
) -> Result<(), String> {
    use std::io::Write as _;

    // H.264 encoders need even dimensions.
    let (w, h) = ((w.max(2) + 1) & !1, (h.max(2) + 1) & !1);
    let size = format!("{w}x{h}");

    let mut cmd = ffmpeg_command(ffmpeg_bin);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgra",
        "-s",
        &size,
        "-r",
        "1",
        "-i",
        "-",
        "-frames:v",
        "1",
        "-c:v",
        codec,
    ])
    .args(encoder_output_args(codec))
    .args(["-f", "null", "-"])
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start FFmpeg preflight: {e}"))?;

    let write_error = if let Some(mut stdin) = child.stdin.take() {
        let frame = vec![0u8; w as usize * h as usize * 4];
        stdin.write_all(&frame).err().map(|e| e.to_string())
    } else {
        Some("FFmpeg preflight stdin was not available".to_string())
    };

    let output = child
        .wait_with_output()
        .map_err(|e| format!("failed to wait for FFmpeg preflight: {e}"))?;

    if output.status.success() && write_error.is_none() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if let Some(e) = write_error {
        if stderr.is_empty() {
            format!("failed to write FFmpeg preflight frame: {e}")
        } else {
            format!("failed to write FFmpeg preflight frame: {e}; stderr: {stderr}")
        }
    } else if stderr.is_empty() {
        format!("preflight exited with {}", output.status)
    } else {
        format!("preflight exited with {}: {stderr}", output.status)
    })
}

#[cfg(unix)]
fn ensure_executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.mode() & 0o111 == 0 {
            perms.set_mode(perms.mode() | 0o755);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}

#[cfg(not(unix))]
fn ensure_executable(_path: &std::path::Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_space_query_returns_a_value() {
        // The temp dir always exists, so the platform call must succeed and
        // report a sane (nonzero) amount of free space.
        let free = available_disk_bytes(&std::env::temp_dir());
        assert!(free.is_some_and(|b| b > 0), "got {free:?}");
    }

    #[test]
    fn parses_ffmpeg_encoder_names() {
        let encoders = parse_ffmpeg_encoder_names(
            "Encoders:\n\
             V....D h264_videotoolbox    VideoToolbox H.264 Encoder\n\
             VFS... prores_ks            Apple ProRes (iCodec Pro)\n\
             V....D prores_videotoolbox  VideoToolbox ProRes Encoder\n",
        );

        assert!(encoders.contains("h264_videotoolbox"));
        assert!(encoders.contains("prores_ks"));
        assert!(encoders.contains("prores_videotoolbox"));
    }

    #[test]
    fn parses_export_format() {
        assert_eq!(
            ExportFormat::from_str_lossy("prores"),
            ExportFormat::ProRes4444
        );
        assert_eq!(ExportFormat::from_str_lossy("qtrle"), ExportFormat::QtRle);
        assert_eq!(
            ExportFormat::from_str_lossy("stitched"),
            ExportFormat::Stitched
        );
        // Unknown values fall back to the default rather than failing a render.
        assert_eq!(
            ExportFormat::from_str_lossy("bogus"),
            ExportFormat::ProRes4444
        );
    }

    #[test]
    fn encoder_output_args_preserve_alpha() {
        // ProRes needs the 4444 profile — the only alpha-carrying profile.
        assert_eq!(
            encoder_output_args("prores_videotoolbox"),
            ["-profile:v", "4444"]
        );
        assert_eq!(encoder_output_args("prores_ks"), ["-profile:v", "4444"]);
        // qtrle needs argb forced — auto-selection could pick rgb24 (no alpha).
        assert_eq!(encoder_output_args("qtrle"), ["-pix_fmt", "argb"]);
        // Stitched H.264 must be yuv420p or QuickTime/browsers won't play it.
        assert_eq!(
            encoder_output_args("h264_videotoolbox"),
            ["-pix_fmt", "yuv420p"]
        );
        assert_eq!(encoder_output_args("libx264"), ["-pix_fmt", "yuv420p"]);
        assert_eq!(
            encoder_output_args("libopenh264"),
            ["-pix_fmt", "yuv420p", "-profile:v", "high"]
        );
    }

    #[test]
    fn stitched_quality_args_by_codec() {
        // videotoolbox needs an explicit bitrate (its default is too low);
        // 4K30 at 0.12 bits/pixel/frame ≈ 30 Mbps.
        assert_eq!(
            stitched_quality_args("h264_videotoolbox", 3840, 2160, 30),
            ["-b:v", "29859840"]
        );
        // libx264 is CRF-driven instead.
        assert!(
            stitched_quality_args("libx264", 3840, 2160, 30)
                .join(" ")
                .contains("-crf")
        );
        // libopenh264 also needs a GOP size or it emits a single keyframe.
        assert_eq!(
            stitched_quality_args("libopenh264", 3840, 2160, 30),
            ["-b:v", "29859840", "-g", "60"]
        );
    }

    fn encoder_set(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn stitched_works_without_libx264() {
        // The LGPL FFmpeg bundled on Windows/Linux has no libx264 (issue #72).
        // With no working GPU encoder, it falls back to libopenh264.
        let lgpl = encoder_set(&["libopenh264", "h264_nvenc", "prores_ks"]);
        let encoder = select_stitched_encoder(Some(&lgpl), false, |codec, _| {
            if codec == "h264_nvenc" {
                Err("Cannot load nvcuda.dll".to_string())
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(encoder.codec, "libopenh264");
        assert_eq!(encoder.mode, "software");

        // A full build still prefers libx264.
        let gpl = encoder_set(&["libopenh264", "libx264"]);
        let encoder = select_stitched_encoder(Some(&gpl), false, |_, _| Ok(())).unwrap();
        assert_eq!(encoder.codec, "libx264");
    }

    #[test]
    fn stitched_falls_through_failed_preflights() {
        // Encoder listing unavailable: every candidate is tried in turn.
        let encoder = select_stitched_encoder(None, false, |codec, _| {
            if codec == "libopenh264" {
                Ok(())
            } else {
                Err("unknown encoder".to_string())
            }
        })
        .unwrap();
        assert_eq!(encoder.codec, "libopenh264");

        let err =
            select_stitched_encoder(None, false, |_, _| Err("broken".to_string())).unwrap_err();
        assert!(err.contains("libopenh264: broken"), "got {err}");
    }

    #[test]
    fn stitched_prefers_gpu_encoders_on_windows_and_linux() {
        // What the bundled Windows/Linux FFmpeg lists: all three GPU
        // encoders, no videotoolbox, no libx264.
        let bundled = encoder_set(&[
            "h264_nvenc",
            "h264_qsv",
            "h264_amf",
            "libopenh264",
            "prores_ks",
        ]);

        // NVIDIA card: NVENC wins.
        let encoder = select_stitched_encoder(Some(&bundled), false, |_, _| Ok(())).unwrap();
        assert_eq!(encoder.codec, "h264_nvenc");
        assert_eq!(encoder.mode, "hardware");

        // Intel only: NVENC fails, Quick Sync wins.
        let encoder = select_stitched_encoder(Some(&bundled), false, |codec, _| match codec {
            "h264_nvenc" => Err("no NVIDIA driver".to_string()),
            _ => Ok(()),
        })
        .unwrap();
        assert_eq!(encoder.codec, "h264_qsv");

        // AMD only: NVENC and Quick Sync fail, AMF wins.
        let encoder = select_stitched_encoder(Some(&bundled), false, |codec, _| match codec {
            "h264_nvenc" | "h264_qsv" => Err("no device".to_string()),
            _ => Ok(()),
        })
        .unwrap();
        assert_eq!(encoder.codec, "h264_amf");

        // Every failure is reported when nothing works.
        let err = select_stitched_encoder(Some(&bundled), false, |_, _| Err("x".to_string()))
            .unwrap_err();
        for codec in ["h264_nvenc", "h264_qsv", "h264_amf", "libopenh264"] {
            assert!(err.contains(&format!("{codec}: x")), "got {err}");
        }
    }

    #[test]
    fn mac_still_prefers_videotoolbox() {
        let mac = encoder_set(&["h264_videotoolbox", "libx264", "prores_videotoolbox"]);
        let encoder = select_stitched_encoder(Some(&mac), false, |_, _| Ok(())).unwrap();
        assert_eq!(encoder.codec, "h264_videotoolbox");
    }

    #[test]
    fn gpu_encoders_get_4_2_0_and_a_gop() {
        assert_eq!(encoder_output_args("h264_nvenc"), ["-pix_fmt", "yuv420p"]);
        // Quick Sync takes only nv12; AMF gets it too.
        assert_eq!(encoder_output_args("h264_qsv"), ["-pix_fmt", "nv12"]);
        assert_eq!(encoder_output_args("h264_amf"), ["-pix_fmt", "nv12"]);
        for codec in ["h264_nvenc", "h264_qsv", "h264_amf"] {
            assert_eq!(
                stitched_quality_args(codec, 3840, 2160, 30),
                ["-b:v", "29859840", "-g", "60"],
                "{codec}"
            );
        }
    }

    #[test]
    fn hardware_preflights_at_export_size() {
        assert_eq!(preflight_size("hardware", (3840, 2160)), (3840, 2160));
        assert_eq!(preflight_size("software", (3840, 2160)), (640, 360));
    }

    #[test]
    fn software_retry_skips_hardware_encoders() {
        let bundled = encoder_set(&["h264_nvenc", "h264_qsv", "h264_amf", "libopenh264"]);
        let encoder = select_stitched_encoder(Some(&bundled), true, |_, _| Ok(())).unwrap();
        assert_eq!(encoder.codec, "libopenh264");
        assert_eq!(encoder.mode, "software");
    }

    #[test]
    fn retries_only_failed_hardware_exports() {
        let progress = RenderProgress::new();
        let err = "FFmpeg failed (exit status: 1): [h264_nvenc] OpenEncodeSessionEx failed";
        assert!(should_retry_in_software(true, err, &progress));
        // Software encoders aren't retried.
        assert!(!should_retry_in_software(false, err, &progress));
        // Neither are a cancel or a full disk.
        assert!(!should_retry_in_software(
            true,
            "Render cancelled",
            &progress
        ));
        assert!(!should_retry_in_software(
            true,
            "The disk filled up while writing the video, so the export could not be saved.",
            &progress
        ));
        progress.cancel();
        assert!(!should_retry_in_software(true, err, &progress));
    }
}
