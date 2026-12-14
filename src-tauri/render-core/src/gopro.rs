//! GoPro GPS import: read the camera's own GPS track out of a video file.
//!
//! GoPro cameras with a GPS receiver (HERO5 through HERO11, HERO13, MAX) record
//! telemetry as GPMF ("General Purpose Metadata Format") in a timed-metadata
//! track of the MP4 itself, so a rider who films without a bike computer still
//! has a position, altitude and speed stream that lines up with the video.
//!
//! Two layers, both pure std (plus chrono for the UTC stamp), so this module
//! builds for the wasm web companion as well as the desktop app:
//!
//! 1. **MP4**: walk the box tree to the track whose sample description is
//!    `gpmd`, and expand its sample tables (`stts`, `stsz`, `stsc`,
//!    `stco`/`co64`) into one byte range + time span per payload. Only the
//!    `moov` box and the payloads themselves are read, never the video, so a
//!    4 GiB chapter costs a few megabytes of I/O.
//! 2. **GPMF**: each payload is a tree of KLV entries (`DEVC` → `STRM` →
//!    sensor keys). GPS lives in a stream holding `GPS5` (HERO5–HERO10: lat,
//!    lon, alt, 2D speed, 3D speed at ~18 Hz, with `GPSF` fix / `GPSP` DOP /
//!    `GPSU` UTC once per payload) or `GPS9` (HERO11+: the same plus per-sample
//!    UTC, DOP and fix at 10 Hz). `SCAL` divides the stored integers back into
//!    real units.
//!
//! Timing comes from the MP4 sample table, so every GPS sample carries its time
//! from the first video frame. The GPS clock then fixes that video time to UTC
//! ([`GoproGps::start_utc_ms`]); the desktop probe uses the same anchor as the
//! video's recording time, so a track imported from a video lines up with that
//! video exactly, and with a bike computer's file to within the GPS clock.
//!
//! Reference: <https://github.com/gopro/gpmf-parser> (README, "GPMF" and the
//! per-camera sensor tables).

use std::io::{Read, Seek, SeekFrom};

/// One GPS reading, in real units.
#[derive(Debug, Clone, PartialEq)]
pub struct GpsSample {
    /// Seconds from the first video frame.
    pub time: f64,
    pub lat: f64,
    pub lon: f64,
    /// Metres above the WGS 84 ellipsoid, as the camera reports it.
    pub alt: f64,
    /// 2D ground speed, m/s.
    pub speed: f64,
    /// 0 = no lock, 2 = 2D, 3 = 3D. `None` when the stream carried no fix field.
    pub fix: Option<u8>,
    /// Dilution of precision (GoPro's `GPSP` / 100). Lower is better.
    pub dop: Option<f64>,
    /// UTC of this reading in Unix millis, when the camera stamped it (GPS9
    /// per sample, GPS5 per payload on its first sample).
    pub utc_ms: Option<i64>,
}

impl GpsSample {
    /// A reading worth plotting: the receiver had a lock (when it says), the
    /// precision is usable, and the position isn't the 0,0 placeholder cameras
    /// write before the first fix.
    pub fn is_usable(&self) -> bool {
        let locked = self.fix.is_none_or(|f| f >= 2);
        let precise = self.dop.is_none_or(|d| d <= MAX_DOP);
        let placed = !(self.lat == 0.0 && self.lon == 0.0)
            && self.lat.abs() <= 90.0
            && self.lon.abs() <= 180.0;
        locked && precise && placed && self.alt.is_finite() && self.speed.is_finite()
    }
}

/// GoPro documents GPSP under 500 (DOP 5) as good. A ride under trees or
/// between buildings spends long stretches above that, so allow up to 10
/// before dropping a reading; worse than that the position wanders by tens of
/// metres and only adds noise.
pub const MAX_DOP: f64 = 10.0;

/// Everything GPS-related read from one video.
#[derive(Debug, Clone, Default)]
pub struct GoproGps {
    /// Every GPS reading in the file, usable or not, in time order.
    pub samples: Vec<GpsSample>,
    /// Length of the telemetry track in seconds (matches the video's length).
    pub duration: f64,
    /// UTC of the first video frame in Unix millis, from the GPS clock. `None`
    /// when the camera never got a lock, so there's no trustworthy time.
    pub start_utc_ms: Option<i64>,
}

impl GoproGps {
    pub fn usable_samples(&self) -> impl Iterator<Item = &GpsSample> {
        self.samples.iter().filter(|s| s.is_usable())
    }
}

/// Read the GPS track from a GoPro video on disk.
pub fn read_gps_file(path: &str) -> Result<GoproGps, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Failed to open video: {e}"))?;
    read_gps(&mut std::io::BufReader::new(file))
}

/// Read the GPS track from any seekable MP4/MOV source.
pub fn read_gps<R: Read + Seek>(r: &mut R) -> Result<GoproGps, String> {
    let moov = read_moov(r)?;
    let track = find_gpmd_track(&moov).ok_or(NO_TELEMETRY)?;
    let payloads = track.payloads()?;

    let mut out = GoproGps {
        duration: payloads.last().map(|p| p.start + p.duration).unwrap_or(0.0),
        ..Default::default()
    };
    let mut buf = Vec::new();
    for p in &payloads {
        if p.size == 0 || p.size > MAX_PAYLOAD_BYTES {
            continue;
        }
        buf.resize(p.size as usize, 0);
        r.seek(SeekFrom::Start(p.offset))
            .and_then(|_| r.read_exact(&mut buf))
            .map_err(|e| format!("Failed to read GoPro telemetry: {e}"))?;
        collect_gps(&buf, p.start, p.duration, &mut out.samples);
    }
    // Payloads are already in time order; a stable sort guards odd files that
    // interleave two GPS streams without reordering equal stamps.
    out.samples.sort_by(|a, b| a.time.total_cmp(&b.time));
    out.start_utc_ms = start_utc_ms(&out.samples);
    Ok(out)
}

const NO_TELEMETRY: &str = "This video has no GoPro telemetry track. GPS import needs \
     the original file from a GoPro with GPS (HERO5–HERO11, HERO13 or MAX); \
     exports from editing apps usually drop the telemetry.";

/// Bound on a single telemetry payload. Real ones are a few KB per second of
/// video; anything near this is a corrupt size field, not data.
const MAX_PAYLOAD_BYTES: u32 = 16 * 1024 * 1024;
/// Bound on the `moov` box we'll buffer. A two-hour 4K video's is a few MB.
const MAX_MOOV_BYTES: u64 = 256 * 1024 * 1024;
/// Bound on table entry counts read from the file, so a corrupt count can't
/// ask for gigabytes of allocation.
const MAX_SAMPLES: usize = 10_000_000;

// ─── UTC anchor ──────────────────────────────────────────────────────────────

/// Unix millis of 2000-01-01T00:00:00Z, GPS9's day count epoch.
const Y2K_MS: i64 = 946_684_800_000;

/// UTC of the first video frame: each stamped, locked reading gives one
/// estimate (`utc − time`); the median shrugs off a stray bad stamp, such as
/// the stale time some firmware writes in the first payload after a lock.
/// Estimates before 2016 (cameras with GPS shipped late 2016) or after 2100
/// are clock garbage from before the first fix.
fn start_utc_ms(samples: &[GpsSample]) -> Option<i64> {
    let lo = 1_451_606_400_000i64; // 2016-01-01
    let hi = 4_102_444_800_000i64; // 2100-01-01
    let mut est: Vec<i64> = samples
        .iter()
        .filter(|s| s.fix.is_none_or(|f| f >= 2))
        .filter_map(|s| Some(s.utc_ms? - (s.time * 1000.0).round() as i64))
        .filter(|ms| (lo..hi).contains(ms))
        .collect();
    if est.is_empty() {
        return None;
    }
    est.sort_unstable();
    Some(est[est.len() / 2])
}

// ─── MP4 ─────────────────────────────────────────────────────────────────────

/// Find the top-level `moov` box and return its body. Skips over `mdat`
/// without reading it, wherever `moov` sits (GoPro writes it after `mdat`).
fn read_moov<R: Read + Seek>(r: &mut R) -> Result<Vec<u8>, String> {
    let end = r
        .seek(SeekFrom::End(0))
        .map_err(|e| format!("Failed to read video: {e}"))?;
    let mut pos = 0u64;
    while pos + 8 <= end {
        r.seek(SeekFrom::Start(pos))
            .map_err(|e| format!("Failed to read video: {e}"))?;
        let mut hdr = [0u8; 16];
        r.read_exact(&mut hdr[..8])
            .map_err(|e| format!("Failed to read video: {e}"))?;
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let (size, header) = match size32 {
            0 => (end - pos, 8),
            1 => {
                r.read_exact(&mut hdr[8..16])
                    .map_err(|e| format!("Failed to read video: {e}"))?;
                (u64::from_be_bytes(hdr[8..16].try_into().unwrap()), 16)
            }
            n => (n, 8),
        };
        if size < header || pos + size > end {
            break;
        }
        if &kind == b"moov" {
            let body = size - header;
            if body > MAX_MOOV_BYTES {
                return Err("The video's index is too large to read.".into());
            }
            let mut moov = vec![0u8; body as usize];
            r.read_exact(&mut moov)
                .map_err(|e| format!("Failed to read video: {e}"))?;
            return Ok(moov);
        }
        pos += size;
    }
    Err("This file isn't an MP4/MOV video Cyclemetry can read (no movie index found).".into())
}

/// Iterate the child boxes of a box body: `(type, body)`.
fn boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        if pos + 8 > data.len() {
            return None;
        }
        let size32 = be_u32(&data[pos..])? as usize;
        let kind: [u8; 4] = data[pos + 4..pos + 8].try_into().ok()?;
        let (size, header) = match size32 {
            0 => (data.len() - pos, 8),
            1 => (be_u64(data.get(pos + 8..)?)? as usize, 16),
            n => (n, 8),
        };
        if size < header || pos.checked_add(size)? > data.len() {
            return None;
        }
        let body = &data[pos + header..pos + size];
        pos += size;
        Some((kind, body))
    })
}

fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data).find(|(k, _)| k == kind).map(|(_, b)| b)
}

fn path<'a>(data: &'a [u8], kinds: &[&[u8; 4]]) -> Option<&'a [u8]> {
    kinds.iter().try_fold(data, |d, k| child(d, k))
}

fn be_u16(b: &[u8]) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(..2)?.try_into().ok()?))
}
fn be_u32(b: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?))
}
fn be_u64(b: &[u8]) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(..8)?.try_into().ok()?))
}

/// Sample tables of the `gpmd` track, still in file form.
struct GpmdTrack<'a> {
    timescale: u32,
    stts: &'a [u8],
    stsz: &'a [u8],
    stsc: &'a [u8],
    /// Chunk offsets and whether they're 64-bit (`co64`) entries.
    chunk_offsets: (&'a [u8], bool),
}

/// One telemetry payload: where it is and which stretch of video it covers.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Payload {
    offset: u64,
    size: u32,
    start: f64,
    duration: f64,
}

fn find_gpmd_track(moov: &[u8]) -> Option<GpmdTrack<'_>> {
    boxes(moov)
        .filter(|(k, _)| k == b"trak")
        .find_map(|(_, trak)| {
            let mdia = child(trak, b"mdia")?;
            let stbl = path(mdia, &[b"minf", b"stbl"])?;
            // stsd: version/flags(4) entry_count(4), then the first sample
            // entry's size(4) and format(4).
            let stsd = child(stbl, b"stsd")?;
            if stsd.get(12..16)? != b"gpmd" {
                return None;
            }
            let mdhd = child(mdia, b"mdhd")?;
            let timescale = match mdhd.first()? {
                1 => be_u32(mdhd.get(20..)?)?,
                _ => be_u32(mdhd.get(12..)?)?,
            };
            let chunk_offsets = match child(stbl, b"co64") {
                Some(b) => (b, true),
                None => (child(stbl, b"stco")?, false),
            };
            Some(GpmdTrack {
                timescale,
                stts: child(stbl, b"stts")?,
                stsz: child(stbl, b"stsz")?,
                stsc: child(stbl, b"stsc")?,
                chunk_offsets,
            })
        })
}

impl GpmdTrack<'_> {
    fn payloads(&self) -> Result<Vec<Payload>, String> {
        let bad = || "The video's telemetry index is damaged.".to_string();
        if self.timescale == 0 {
            return Err(bad());
        }
        let ts = self.timescale as f64;

        // Sample sizes.
        let uniform = be_u32(self.stsz.get(4..).ok_or_else(bad)?).ok_or_else(bad)?;
        let count = be_u32(self.stsz.get(8..).ok_or_else(bad)?).ok_or_else(bad)? as usize;
        if count > MAX_SAMPLES {
            return Err(bad());
        }
        let sizes: Vec<u32> = if uniform != 0 {
            vec![uniform; count]
        } else {
            (0..count)
                .map(|i| be_u32(self.stsz.get(12 + i * 4..)?))
                .collect::<Option<_>>()
                .ok_or_else(bad)?
        };

        // Sample times.
        let mut times = Vec::with_capacity(count);
        let entries = be_u32(self.stts.get(4..).ok_or_else(bad)?).ok_or_else(bad)? as usize;
        let mut t = 0u64;
        'stts: for e in 0..entries {
            let at = 8 + e * 8;
            let n = be_u32(self.stts.get(at..).ok_or_else(bad)?).ok_or_else(bad)?;
            let delta = be_u32(self.stts.get(at + 4..).ok_or_else(bad)?).ok_or_else(bad)?;
            for _ in 0..n {
                if times.len() == count {
                    break 'stts;
                }
                times.push((t as f64 / ts, delta as f64 / ts));
                t += delta as u64;
            }
        }
        if times.len() < count {
            return Err(bad());
        }

        // Chunk offsets.
        let (co, wide) = self.chunk_offsets;
        let chunks = be_u32(co.get(4..).ok_or_else(bad)?).ok_or_else(bad)? as usize;
        if chunks > MAX_SAMPLES {
            return Err(bad());
        }
        let chunk_offset = |c: usize| -> Option<u64> {
            if wide {
                be_u64(co.get(8 + c * 8..)?)
            } else {
                be_u32(co.get(8 + c * 4..)?).map(u64::from)
            }
        };

        // Sample-to-chunk runs: (first_chunk 1-based, samples_per_chunk).
        let runs_n = be_u32(self.stsc.get(4..).ok_or_else(bad)?).ok_or_else(bad)? as usize;
        let runs: Vec<(usize, usize)> = (0..runs_n.min(MAX_SAMPLES))
            .map(|i| {
                let at = 8 + i * 12;
                Some((
                    be_u32(self.stsc.get(at..)?)? as usize,
                    be_u32(self.stsc.get(at + 4..)?)? as usize,
                ))
            })
            .collect::<Option<_>>()
            .ok_or_else(bad)?;

        let mut out = Vec::with_capacity(count);
        let mut sample = 0usize;
        for (ri, &(first, per_chunk)) in runs.iter().enumerate() {
            let last = runs.get(ri + 1).map(|r| r.0).unwrap_or(chunks + 1);
            for chunk in first.max(1)..last {
                let mut offset = chunk_offset(chunk - 1).ok_or_else(bad)?;
                for _ in 0..per_chunk {
                    if sample == count {
                        return Ok(out);
                    }
                    let (start, duration) = times[sample];
                    out.push(Payload {
                        offset,
                        size: sizes[sample],
                        start,
                        duration,
                    });
                    offset += sizes[sample] as u64;
                    sample += 1;
                }
            }
        }
        Ok(out)
    }
}

// ─── GPMF ────────────────────────────────────────────────────────────────────

/// One KLV entry: 4-char key, type char, struct size, repeat count, data.
struct Klv<'a> {
    key: [u8; 4],
    kind: u8,
    size: usize,
    repeat: usize,
    data: &'a [u8],
}

fn klvs(buf: &[u8]) -> impl Iterator<Item = Klv<'_>> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        let hdr = buf.get(pos..pos + 8)?;
        let key: [u8; 4] = hdr[..4].try_into().ok()?;
        // Payloads are zero-padded to their sample size.
        if key == [0; 4] {
            return None;
        }
        let kind = hdr[4];
        let size = hdr[5] as usize;
        let repeat = be_u16(&hdr[6..])? as usize;
        let len = size * repeat;
        let data = buf.get(pos + 8..pos + 8 + len)?;
        pos += 8 + len.div_ceil(4) * 4;
        Some(Klv {
            key,
            kind,
            size,
            repeat,
            data,
        })
    })
}

/// Byte width of one GPMF value type, `None` for types GPS never uses.
fn type_width(t: u8) -> Option<usize> {
    Some(match t {
        b'b' | b'B' | b'c' => 1,
        b's' | b'S' => 2,
        b'l' | b'L' | b'f' | b'q' | b'F' => 4,
        b'd' | b'j' | b'J' | b'Q' => 8,
        _ => return None,
    })
}

/// Read one numeric value of GPMF type `t` from the front of `b`.
fn read_num(t: u8, b: &[u8]) -> Option<f64> {
    Some(match t {
        b'b' => *b.first()? as i8 as f64,
        b'B' => *b.first()? as f64,
        b's' => be_u16(b)? as i16 as f64,
        b'S' => be_u16(b)? as f64,
        b'l' => be_u32(b)? as i32 as f64,
        b'L' => be_u32(b)? as f64,
        b'f' => f32::from_bits(be_u32(b)?) as f64,
        b'd' => f64::from_bits(be_u64(b)?),
        b'j' => be_u64(b)? as i64 as f64,
        b'J' => be_u64(b)? as f64,
        b'q' => be_u32(b)? as i32 as f64 / 65536.0,
        b'Q' => be_u64(b)? as i64 as f64 / 4_294_967_296.0,
        _ => return None,
    })
}

/// All numbers in a KLV entry, flattened (one entry per element of every
/// repeat). Complex (`?`) entries need their `TYPE` string to decode.
fn numbers(klv: &Klv<'_>, complex: Option<&[u8]>) -> Option<Vec<f64>> {
    let layout: Vec<u8> = match klv.kind {
        b'?' => complex?.to_vec(),
        t => {
            let w = type_width(t)?;
            if !klv.size.is_multiple_of(w) {
                return None;
            }
            vec![t; klv.size / w]
        }
    };
    let stride: usize = layout
        .iter()
        .map(|&t| type_width(t))
        .sum::<Option<usize>>()?;
    if stride != klv.size || stride == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(layout.len() * klv.repeat);
    for rec in klv.data.chunks_exact(stride) {
        let mut at = 0;
        for &t in &layout {
            out.push(read_num(t, &rec[at..])?);
            at += type_width(t)?;
        }
    }
    Some(out)
}

/// Walk one payload and append its GPS readings, timed across the payload's
/// span of video.
fn collect_gps(buf: &[u8], start: f64, duration: f64, out: &mut Vec<GpsSample>) {
    for devc in klvs(buf).filter(|k| k.kind == 0 && &k.key == b"DEVC") {
        for strm in klvs(devc.data).filter(|k| k.kind == 0 && &k.key == b"STRM") {
            collect_stream(strm.data, start, duration, out);
        }
    }
}

/// Stream-scoped state: `SCAL`, `TYPE` and the GPS5 side fields apply to the
/// data key that follows them inside the same `STRM`.
fn collect_stream(strm: &[u8], start: f64, duration: f64, out: &mut Vec<GpsSample>) {
    let mut scal: Vec<f64> = Vec::new();
    let mut complex: Option<Vec<u8>> = None;
    let mut fix: Option<u8> = None;
    let mut dop: Option<f64> = None;
    let mut gpsu: Option<i64> = None;

    for klv in klvs(strm) {
        match &klv.key {
            b"SCAL" => scal = numbers(&klv, None).unwrap_or_default(),
            b"TYPE" => complex = Some(klv.data.iter().copied().take_while(|&c| c != 0).collect()),
            b"GPSF" => fix = numbers(&klv, None).and_then(|v| v.first().map(|&f| f as u8)),
            b"GPSP" => dop = numbers(&klv, None).and_then(|v| v.first().map(|&p| p / 100.0)),
            b"GPSU" => gpsu = parse_gpsu(klv.data),
            b"GPS5" | b"GPS9" => {
                let fields = if &klv.key == b"GPS5" { 5 } else { 9 };
                let Some(raw) = numbers(&klv, complex.as_deref()) else {
                    continue;
                };
                if raw.len() != fields * klv.repeat || klv.repeat == 0 {
                    continue;
                }
                let scale = |i: usize| -> f64 {
                    let s = match scal.len() {
                        0 => 1.0,
                        1 => scal[0],
                        _ => scal.get(i).copied().unwrap_or(1.0),
                    };
                    if s == 0.0 { 1.0 } else { s }
                };
                let step = duration / klv.repeat as f64;
                for (i, rec) in raw.chunks_exact(fields).enumerate() {
                    let v = |j: usize| rec[j] / scale(j);
                    let (sample_dop, sample_fix, utc_ms) = if fields == 9 {
                        // days since 2000, seconds since midnight, DOP, fix.
                        let utc = Y2K_MS
                            + (v(5).round() as i64) * 86_400_000
                            + (v(6) * 1000.0).round() as i64;
                        (Some(v(7)), Some(v(8).round() as u8), Some(utc))
                    } else {
                        (dop, fix, if i == 0 { gpsu } else { None })
                    };
                    out.push(GpsSample {
                        time: start + step * i as f64,
                        lat: v(0),
                        lon: v(1),
                        alt: v(2),
                        speed: v(3),
                        fix: sample_fix,
                        dop: sample_dop,
                        utc_ms,
                    });
                }
            }
            _ => {}
        }
    }
}

/// `GPSU` is `yymmddhhmmss.sss` in UTC.
fn parse_gpsu(data: &[u8]) -> Option<i64> {
    use chrono::NaiveDateTime;
    let s = std::str::from_utf8(data.get(..16)?).ok()?;
    let dt = NaiveDateTime::parse_from_str(&format!("20{s}"), "%Y%m%d%H%M%S%.3f").ok()?;
    Some(dt.and_utc().timestamp_millis())
}

// ─── Track output ────────────────────────────────────────────────────────────

/// One averaged GPS point for the activity track.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackPoint {
    /// Unix millis (UTC), on the same clock as the video's start.
    pub utc_ms: i64,
    pub lat: f64,
    pub lon: f64,
    pub alt: f64,
    pub speed: f64,
}

/// Average the usable readings into one point per second of video.
///
/// The rest of Cyclemetry is tuned for 1 Hz bike-computer tracks (its
/// elevation and gradient smoothing windows count samples), and the camera's
/// 10–18 Hz readings jitter by a metre or two between neighbours, so a
/// per-second mean is both the expected density and a cleaner track. Seconds
/// with no usable reading (a tunnel, the minute before the first lock) are
/// left out rather than invented.
pub fn track_points(gps: &GoproGps) -> Result<Vec<TrackPoint>, String> {
    let start = gps.start_utc_ms.ok_or(
        "The camera never got a GPS lock while recording, so this video has no GPS track. \
         Turn on GPS on the camera and let it find satellites before you start recording.",
    )?;
    let mut points: Vec<TrackPoint> = Vec::new();
    let mut bin: Option<i64> = None;
    let mut acc = [0.0f64; 5];
    let mut n = 0.0;
    let mut flush = |acc: &mut [f64; 5], n: &mut f64| {
        if *n > 0.0 {
            points.push(TrackPoint {
                utc_ms: start + (acc[0] / *n * 1000.0).round() as i64,
                lat: acc[1] / *n,
                lon: acc[2] / *n,
                alt: acc[3] / *n,
                speed: acc[4] / *n,
            });
        }
        *acc = [0.0; 5];
        *n = 0.0;
    };
    for s in gps.usable_samples() {
        let b = s.time.floor() as i64;
        if bin != Some(b) {
            flush(&mut acc, &mut n);
            bin = Some(b);
        }
        acc[0] += s.time;
        acc[1] += s.lat;
        acc[2] += s.lon;
        acc[3] += s.alt;
        acc[4] += s.speed;
        n += 1.0;
    }
    flush(&mut acc, &mut n);
    if points.len() < 2 {
        return Err(
            "This video's GPS track has fewer than two usable seconds; the camera may not \
             have had a good satellite lock."
                .into(),
        );
    }
    Ok(points)
}

/// Write the track as GPX 1.1, with the camera's ground speed in
/// `<extensions><speed>` (m/s), which Cyclemetry's GPX reader prefers over
/// speed derived from positions.
pub fn to_gpx(points: &[TrackPoint], name: &str) -> String {
    use chrono::{DateTime, SecondsFormat};
    use std::fmt::Write;
    let iso = |ms: i64| {
        DateTime::from_timestamp_millis(ms)
            .map(|d| d.to_rfc3339_opts(SecondsFormat::Millis, true))
            .unwrap_or_default()
    };
    let name = xml_escape(name);
    let mut out = String::with_capacity(160 * points.len() + 512);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(
        "<gpx version=\"1.1\" creator=\"Cyclemetry GoPro GPS import\" \
         xmlns=\"http://www.topografix.com/GPX/1/1\">\n",
    );
    let _ = writeln!(
        out,
        "  <metadata><name>{name}</name><desc>GPS track read from the GoPro video's \
         own telemetry. Elevation is the camera's GPS altitude (WGS 84).</desc>\
         <time>{}</time></metadata>",
        points.first().map(|p| iso(p.utc_ms)).unwrap_or_default()
    );
    let _ = writeln!(out, "  <trk><name>{name}</name><trkseg>");
    for p in points {
        let _ = writeln!(
            out,
            "    <trkpt lat=\"{:.7}\" lon=\"{:.7}\"><ele>{:.2}</ele><time>{}</time>\
             <extensions><speed>{:.3}</speed></extensions></trkpt>",
            p.lat,
            p.lon,
            p.alt,
            iso(p.utc_ms),
            p.speed
        );
    }
    out.push_str("  </trkseg></trk>\n</gpx>\n");
    out
}

fn xml_escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    // ── Builders for a minimal GoPro-shaped MP4 ──

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
        b
    }

    fn full_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = vec![0, 0, 0, 0];
        v.extend_from_slice(body);
        mp4_box(kind, &v)
    }

    fn klv(key: &[u8; 4], kind: u8, size: u8, repeat: u16, data: &[u8]) -> Vec<u8> {
        let mut v = key.to_vec();
        v.push(kind);
        v.push(size);
        v.extend_from_slice(&repeat.to_be_bytes());
        v.extend_from_slice(data);
        while !v.len().is_multiple_of(4) {
            v.push(0);
        }
        v
    }

    fn nest(key: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = children.concat();
        // Nested entries use size 1 with the byte length as the repeat.
        klv(key, 0, 1, body.len() as u16, &body)
    }

    fn i32s(v: &[i32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    /// A GPS5 payload: `n` samples stepping north from `lat0`.
    fn gps5_payload(lat0: f64, n: usize, fix: u32, gpsu: &str) -> Vec<u8> {
        let scal = i32s(&[10_000_000, 10_000_000, 1000, 1000, 100]);
        let mut data = Vec::new();
        for i in 0..n {
            data.extend(i32s(&[
                ((lat0 + i as f64 * 1e-5) * 1e7) as i32,
                (-122.4 * 1e7) as i32,
                12_500,
                8_000,
                800,
            ]));
        }
        let strm = nest(
            b"STRM",
            &[
                klv(b"STNM", b'c', 1, 3, b"GPS"),
                klv(b"GPSF", b'L', 4, 1, &fix.to_be_bytes()),
                klv(b"GPSU", b'U', 16, 1, gpsu.as_bytes()),
                klv(b"GPSP", b'S', 2, 1, &250u16.to_be_bytes()),
                klv(b"SCAL", b'l', 4, 5, &scal),
                klv(b"GPS5", b'l', 20, n as u16, &data),
            ],
        );
        // An accelerometer stream first, to prove streams don't leak state.
        let accl = nest(
            b"STRM",
            &[
                klv(b"SCAL", b's', 2, 1, &418i16.to_be_bytes()),
                klv(b"ACCL", b's', 6, 1, &[0, 1, 0, 2, 0, 3]),
            ],
        );
        nest(b"DEVC", &[accl, strm])
    }

    /// Wrap payloads in `ftyp`, `mdat` and a `moov` with one `gpmd` track,
    /// one payload per second, laid out like a camera writes them.
    fn gopro_mp4(payloads: &[Vec<u8>], co64: bool) -> Vec<u8> {
        let ftyp = mp4_box(b"ftyp", b"mp41\0\0\0\0");
        let mdat_body: Vec<u8> = payloads.concat();
        let mdat = mp4_box(b"mdat", &mdat_body);
        let first = (ftyp.len() + 8) as u64;

        let timescale = 1000u32;
        let mut mdhd = vec![0u8; 12]; // version/flags, creation, modification
        mdhd.extend(timescale.to_be_bytes());
        mdhd.extend((payloads.len() as u32 * 1001).to_be_bytes());
        mdhd.extend([0u8; 4]);

        let mut stsd = 1u32.to_be_bytes().to_vec();
        stsd.extend(mp4_box(b"gpmd", &[0u8; 8]));
        let mut stts = 1u32.to_be_bytes().to_vec();
        stts.extend((payloads.len() as u32).to_be_bytes());
        stts.extend(1001u32.to_be_bytes());
        let mut stsz = 0u32.to_be_bytes().to_vec();
        stsz.extend((payloads.len() as u32).to_be_bytes());
        for p in payloads {
            stsz.extend((p.len() as u32).to_be_bytes());
        }
        // Two payloads per chunk, so chunk/sample bookkeeping is exercised.
        let mut stsc = 1u32.to_be_bytes().to_vec();
        stsc.extend([0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1]);
        let mut offsets = Vec::new();
        let mut at = first;
        for (i, p) in payloads.iter().enumerate() {
            if i % 2 == 0 {
                offsets.push(at);
            }
            at += p.len() as u64;
        }
        let mut co = (offsets.len() as u32).to_be_bytes().to_vec();
        for o in &offsets {
            if co64 {
                co.extend(o.to_be_bytes());
            } else {
                co.extend((*o as u32).to_be_bytes());
            }
        }
        let stbl = mp4_box(
            b"stbl",
            &[
                full_box(b"stsd", &stsd),
                full_box(b"stts", &stts),
                full_box(b"stsc", &stsc),
                full_box(b"stsz", &stsz),
                full_box(if co64 { b"co64" } else { b"stco" }, &co),
            ]
            .concat(),
        );
        let mdia = mp4_box(
            b"mdia",
            &[mp4_box(b"mdhd", &mdhd), mp4_box(b"minf", &stbl)].concat(),
        );
        // A video track without gpmd first, as in a real file.
        let video_trak = mp4_box(
            b"trak",
            &mp4_box(
                b"mdia",
                &mp4_box(
                    b"minf",
                    &mp4_box(
                        b"stbl",
                        &full_box(b"stsd", &[0, 0, 0, 1, 0, 0, 0, 16, b'h', b'v', b'c', b'1']),
                    ),
                ),
            ),
        );
        let moov = mp4_box(b"moov", &[video_trak, mp4_box(b"trak", &mdia)].concat());
        [ftyp, mdat, moov].concat()
    }

    #[test]
    fn reads_gps5_track_and_anchors_utc() {
        let payloads: Vec<Vec<u8>> = (0..4)
            .map(|i| {
                let gpsu = format!("261213150{i}00.000");
                gps5_payload(37.0 + i as f64 * 1e-4, 18, 3, &gpsu)
            })
            .collect();
        for co64 in [false, true] {
            let gps = read_gps(&mut Cursor::new(gopro_mp4(&payloads, co64))).unwrap();
            assert_eq!(gps.samples.len(), 72);
            let s = &gps.samples[19];
            assert!((s.time - (1.001 + 1.001 / 18.0)).abs() < 1e-9);
            assert!((s.lat - (37.0001 + 1e-5)).abs() < 1e-7);
            assert!((s.lon + 122.4).abs() < 1e-7);
            assert!((s.alt - 12.5).abs() < 1e-9);
            assert!((s.speed - 8.0).abs() < 1e-9);
            assert_eq!(s.fix, Some(3));
            assert_eq!(s.dop, Some(2.5));
            assert!((gps.duration - 4.004).abs() < 1e-9);
            // GPSU 15:00:00, 15:01:00, … give estimates a minute apart; the
            // median picks the middle one: 2026-12-13 15:02:00 − 2.002 s.
            let expect = chrono::NaiveDate::from_ymd_opt(2026, 12, 13)
                .unwrap()
                .and_hms_opt(15, 2, 0)
                .unwrap()
                .and_utc()
                .timestamp_millis()
                - 2002;
            assert_eq!(gps.start_utc_ms, Some(expect));
        }
    }

    #[test]
    fn skips_samples_without_a_lock() {
        let payloads = vec![
            gps5_payload(0.0, 18, 0, "000000000000.000"),
            gps5_payload(37.0, 18, 3, "261213150000.000"),
            gps5_payload(37.1, 18, 3, "261213150001.000"),
        ];
        let gps = read_gps(&mut Cursor::new(gopro_mp4(&payloads, false))).unwrap();
        assert_eq!(gps.usable_samples().count(), 36);
        let pts = track_points(&gps).unwrap();
        assert_eq!(pts.len(), 2);
        // First locked payload covers 1.001–2.002 s; its mean time is the
        // bin's point time on the video clock.
        let mean_t: f64 = 1.001 + 1.001 * 8.5 / 18.0;
        let start = gps.start_utc_ms.unwrap();
        assert_eq!(pts[0].utc_ms, start + (mean_t * 1000.0).round() as i64);
        assert!((pts[0].speed - 8.0).abs() < 1e-9);
    }

    #[test]
    fn no_lock_anywhere_is_a_clear_error() {
        let payloads = vec![gps5_payload(0.0, 18, 0, "000000000000.000"); 3];
        let gps = read_gps(&mut Cursor::new(gopro_mp4(&payloads, false))).unwrap();
        assert!(gps.start_utc_ms.is_none());
        assert!(
            track_points(&gps)
                .unwrap_err()
                .contains("never got a GPS lock")
        );
    }

    #[test]
    fn reads_gps9_complex_records() {
        // HERO11 layout: TYPE "lllllllSS", 9 scales, per-sample time and fix.
        let scal = i32s(&[10_000_000, 10_000_000, 1000, 1000, 100, 1, 1000, 100, 1]);
        let mut data = Vec::new();
        let days = 9843i32; // 2026-12-13
        for i in 0..10i32 {
            data.extend(i32s(&[
                (51.5 * 1e7) as i32 + i * 100,
                (-0.12 * 1e7) as i32,
                30_000,
                6_500,
                700,
                days,
                54_000_000 + i * 100, // 15:00:00.000 + i * 0.1 s
            ]));
            data.extend(150u16.to_be_bytes());
            data.extend(3u16.to_be_bytes());
        }
        let strm = nest(
            b"STRM",
            &[
                klv(b"SCAL", b'l', 4, 9, &scal),
                klv(b"TYPE", b'c', 1, 9, b"lllllllSS"),
                klv(b"GPS9", b'?', 32, 10, &data),
            ],
        );
        let payload = nest(b"DEVC", &[strm]);
        let gps = read_gps(&mut Cursor::new(gopro_mp4(
            &[payload.clone(), payload],
            false,
        )))
        .unwrap();
        assert_eq!(gps.samples.len(), 20);
        let s = &gps.samples[3];
        assert!((s.lat - (51.5 + 3e-5)).abs() < 1e-7);
        assert!((s.alt - 30.0).abs() < 1e-9);
        assert!((s.speed - 6.5).abs() < 1e-9);
        assert_eq!(s.dop, Some(1.5));
        assert_eq!(s.fix, Some(3));
        let day_ms = Y2K_MS + days as i64 * 86_400_000;
        assert_eq!(s.utc_ms, Some(day_ms + 54_000_300));
        assert!(gps.start_utc_ms.is_some());
    }

    #[test]
    fn video_without_telemetry_is_rejected() {
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0");
        let moov = mp4_box(b"moov", &mp4_box(b"trak", &mp4_box(b"mdia", &[])));
        let err = read_gps(&mut Cursor::new([ftyp, moov].concat())).unwrap_err();
        assert!(err.contains("no GoPro telemetry"), "{err}");
        let err = read_gps(&mut Cursor::new(b"not a video at all".to_vec())).unwrap_err();
        assert!(err.contains("isn't an MP4"), "{err}");
    }

    #[test]
    fn damaged_sizes_do_not_panic() {
        let payloads: Vec<Vec<u8>> = (0..2)
            .map(|_| gps5_payload(37.0, 18, 3, "261213150000.000"))
            .collect();
        let file = gopro_mp4(&payloads, false);
        // Flip bytes across the file; every outcome must be Ok or Err, never a panic.
        for i in (0..file.len()).step_by(7) {
            let mut f = file.clone();
            f[i] ^= 0xff;
            let _ = read_gps(&mut Cursor::new(f));
        }
        // Truncated payload KLV.
        let mut short = Vec::new();
        collect_gps(&payloads[0][..40], 0.0, 1.0, &mut short);
    }

    #[test]
    fn gpx_output_round_trips_through_the_gpx_reader() {
        let payloads: Vec<Vec<u8>> = (0..5)
            .map(|i| gps5_payload(37.0 + i as f64 * 2e-4, 18, 3, "261213150000.000"))
            .collect();
        let gps = read_gps(&mut Cursor::new(gopro_mp4(&payloads, false))).unwrap();
        let pts = track_points(&gps).unwrap();
        let gpx = to_gpx(&pts, "GX010042 <ride> & co");
        assert!(gpx.contains("GX010042 &lt;ride&gt; &amp; co"));
        let activity = crate::activity::Activity::parse_gpx(&gpx).unwrap();
        assert_eq!(activity.course.len(), 5);
        assert_eq!(activity.start_time_ms, Some(pts[0].utc_ms));
        assert!((activity.speed[2] - 8.0).abs() < 1e-9);
        assert!(activity.has_wall_clock_time_axis());
    }
}
