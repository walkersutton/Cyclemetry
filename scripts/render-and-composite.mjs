#!/usr/bin/env node
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const usage = `Usage:
  node scripts/render-and-composite.mjs \\
    --video GX010001.MP4 --activity ride.fit --template templates/safa/safa.json --out final.mp4 [options]

Required:
  --video <path>       Ride video file. Repeat for sequential GoPro chapters.
                       Inputs are sorted by filename by default.
  --activity <path>    GPX, FIT, or TCX activity file
  --template <path>    Cyclemetry template JSON
  --out <path>         Final composited video path

Options:
  --offset <seconds>   Shift overlay relative to video. Positive starts overlay later;
                       negative skips that many seconds from overlay start. Default: 0
  --activity-start <s> Override the activity start second used for overlay rendering.
  --no-auto-sync       Do not infer activity start from video/GPX timestamps.
  --clip-duration <s>  Render only the first N seconds of the joined video.
  --overlay-out <path> Keep the generated transparent overlay at this path.
                       Default: temporary file deleted after compositing.
  --keep-overlay       Keep the temporary overlay file.
  --width <px>         Override inferred video width.
  --height <px>        Override inferred video height.
  --duration <seconds> Override inferred total video duration for overlay generation.
  --no-sort-videos     Keep --video inputs in the exact order provided.
  --encoder <name>     Final video encoder. Default: libx264
  --crf <n>            libx264/libx265 quality. Lower is better. Default: 18
  --preset <name>      libx264/libx265 preset. Default: medium
  --video-bitrate <v>  Bitrate for hardware encoders, e.g. 50000k
  --pix-fmt <format>   Output pixel format. Default: yuv420p
  --audio <mode>       copy, aac, or none. Default: aac
  --ffmpeg <path>      FFmpeg binary. Default: ffmpeg
  --ffprobe <path>     FFprobe binary. Default: ffprobe
  --cargo <path>       Cargo binary. Default: cargo
  --dry-run            Print commands without running them
  -h, --help           Show this help`

function fail(message) {
  console.error(`Error: ${message}\n`)
  console.error(usage)
  process.exit(1)
}

function parseArgs(argv) {
  const args = {
    videos: [],
    offset: 0,
    autoSync: true,
    activityStart: null,
    clipDuration: null,
    encoder: 'libx264',
    crf: '18',
    preset: 'medium',
    pixFmt: 'yuv420p',
    audio: 'aac',
    ffmpeg: 'ffmpeg',
    ffprobe: 'ffprobe',
    cargo: 'cargo',
    dryRun: false,
    keepOverlay: false,
    sortVideos: true,
  }

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]
    const next = () => {
      const value = argv[++i]
      if (value == null || value.startsWith('--')) fail(`Missing value for ${arg}`)
      return value
    }

    switch (arg) {
      case '--video':
        args.videos.push(next())
        break
      case '--activity':
        args.activity = next()
        break
      case '--template':
        args.template = next()
        break
      case '--out':
        args.out = next()
        break
      case '--offset':
        args.offset = Number(next())
        break
      case '--activity-start':
        args.activityStart = Number(next())
        break
      case '--no-auto-sync':
        args.autoSync = false
        break
      case '--clip-duration':
        args.clipDuration = Number(next())
        break
      case '--overlay-out':
        args.overlayOut = next()
        break
      case '--keep-overlay':
        args.keepOverlay = true
        break
      case '--width':
        args.width = Number(next())
        break
      case '--height':
        args.height = Number(next())
        break
      case '--duration':
        args.duration = Number(next())
        break
      case '--no-sort-videos':
        args.sortVideos = false
        break
      case '--encoder':
        args.encoder = next()
        break
      case '--crf':
        args.crf = next()
        break
      case '--preset':
        args.preset = next()
        break
      case '--video-bitrate':
        args.videoBitrate = next()
        break
      case '--pix-fmt':
        args.pixFmt = next()
        break
      case '--audio':
        args.audio = next()
        break
      case '--ffmpeg':
        args.ffmpeg = next()
        break
      case '--ffprobe':
        args.ffprobe = next()
        break
      case '--cargo':
        args.cargo = next()
        break
      case '--dry-run':
        args.dryRun = true
        break
      case '-h':
      case '--help':
        console.log(usage)
        process.exit(0)
      default:
        fail(`Unknown argument: ${arg}`)
    }
  }

  if (args.videos.length === 0) fail('Provide at least one --video')
  if (!args.activity) fail('Provide --activity')
  if (!args.template) fail('Provide --template')
  if (!args.out) fail('Provide --out')
  if (!Number.isFinite(args.offset)) fail('--offset must be a number')
  if (args.activityStart != null && (!Number.isFinite(args.activityStart) || args.activityStart < 0)) {
    fail('--activity-start must be a non-negative number')
  }
  if (args.clipDuration != null && (!Number.isFinite(args.clipDuration) || args.clipDuration <= 0)) {
    fail('--clip-duration must be a positive number')
  }
  if (args.width != null && (!Number.isInteger(args.width) || args.width <= 0)) {
    fail('--width must be a positive integer')
  }
  if (args.height != null && (!Number.isInteger(args.height) || args.height <= 0)) {
    fail('--height must be a positive integer')
  }
  if ((args.width == null) !== (args.height == null)) {
    fail('--width and --height must be provided together')
  }
  if (args.duration != null && (!Number.isFinite(args.duration) || args.duration <= 0)) {
    fail('--duration must be a positive number')
  }
  if (!['copy', 'aac', 'none'].includes(args.audio)) {
    fail('--audio must be copy, aac, or none')
  }
  if (args.sortVideos) {
    args.videos.sort((a, b) =>
      path.basename(a).localeCompare(path.basename(b), undefined, {
        numeric: true,
        sensitivity: 'base',
      }),
    )
  }

  return args
}

function assertFile(file, label) {
  if (!fs.existsSync(file)) fail(`${label} does not exist: ${file}`)
  if (!fs.statSync(file).isFile()) fail(`${label} is not a file: ${file}`)
}

function repoRoot() {
  return path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
}

function shellQuote(value) {
  if (/^[A-Za-z0-9_./:=,+-]+$/.test(String(value))) return String(value)
  return `'${String(value).replaceAll("'", "'\\''")}'`
}

function runCommand(cmd, args, options = {}) {
  const prefix = options.printPrefix ? options.printPrefix + ' ' : ''
  console.log(prefix + [cmd, ...args].map(shellQuote).join(' '))
  if (options.dryRun) return
  const result = spawnSync(cmd, args, { stdio: 'inherit', cwd: options.cwd, env: options.env })
  if (result.error) throw result.error
  if (result.status !== 0) throw new Error(`${cmd} failed (status ${result.status ?? result.signal})`)
}

function inferDimensions(args) {
  if (args.width && args.height) return { width: args.width, height: args.height }

  const result = spawnSync(
    args.ffprobe,
    [
      '-v',
      'error',
      '-select_streams',
      'v:0',
      '-show_entries',
      'stream=width,height',
      '-of',
      'json',
      args.videos[0],
    ],
    { encoding: 'utf8' },
  )
  if (result.error) fail(result.error.message)
  if (result.status !== 0) fail(result.stderr || 'ffprobe failed')
  const parsed = JSON.parse(result.stdout)
  const stream = parsed.streams?.[0]
  if (!stream?.width || !stream?.height) fail(`Could not infer dimensions from ${args.videos[0]}`)
  return { width: stream.width, height: stream.height }
}

function inferDuration(args) {
  if (args.duration) return args.duration

  let total = 0
  for (const video of args.videos) {
    const result = spawnSync(
      args.ffprobe,
      ['-v', 'error', '-show_entries', 'format=duration', '-of', 'json', video],
      { encoding: 'utf8' },
    )
    if (result.error) fail(result.error.message)
    if (result.status !== 0) fail(result.stderr || `ffprobe failed for ${video}`)
    const parsed = JSON.parse(result.stdout)
    const duration = Number(parsed.format?.duration)
    if (!Number.isFinite(duration) || duration <= 0) {
      fail(`Could not infer duration from ${video}`)
    }
    total += duration
  }
  return total
}

function firstGpxTimeMs(activityPath) {
  if (path.extname(activityPath).toLowerCase() !== '.gpx') return null
  const text = fs.readFileSync(activityPath, 'utf8')
  const match = text.match(/<time>([^<]+)<\/time>/)
  if (!match) return null
  const ms = Date.parse(match[1])
  return Number.isFinite(ms) ? ms : null
}

function videoCreationTimeMs(args) {
  const result = spawnSync(
    args.ffprobe,
    ['-v', 'error', '-show_entries', 'format_tags=creation_time', '-of', 'json', args.videos[0]],
    { encoding: 'utf8' },
  )
  if (result.error) fail(result.error.message)
  if (result.status !== 0) return null
  const parsed = JSON.parse(result.stdout)
  const value = parsed.format?.tags?.creation_time
  if (!value) return null
  const ms = Date.parse(value)
  return Number.isFinite(ms) ? ms : null
}

function inferActivityStart(args) {
  if (args.activityStart != null) return args.activityStart
  if (!args.autoSync) return null

  const gpxMs = firstGpxTimeMs(args.activity)
  const videoMs = videoCreationTimeMs(args)
  if (gpxMs == null || videoMs == null) return null

  return Math.max(0, (videoMs - gpxMs) / 1000)
}

const args = parseArgs(process.argv.slice(2))
if (!args.dryRun && [args.out, args.overlayOut].some((file) => file && fs.existsSync(file))) {
  fail('Choose new output paths so existing media is not overwritten')
}
for (const video of args.videos) assertFile(video, 'Video')
assertFile(args.activity, 'Activity')
assertFile(args.template, 'Template')

const root = repoRoot()
const { width, height } = inferDimensions(args)
const duration = args.clipDuration ?? inferDuration(args)
const activityStart = inferActivityStart(args)
const tempDir = args.overlayOut ? null : args.dryRun
  ? path.join(os.tmpdir(), 'cyclemetry-overlay-DryRun')
  : fs.mkdtempSync(path.join(os.tmpdir(), 'cyclemetry-overlay-'))
const overlayOut = args.overlayOut ?? path.join(tempDir, 'overlay.mov')

console.log(`Overlay size: ${width}x${height}`)
console.log(`Overlay duration: ${duration.toFixed(3)}s`)
if (activityStart != null) console.log(`Activity start: ${activityStart.toFixed(3)}s`)
else console.log('Activity start: template default')
console.log(`Video order: ${args.videos.map((video) => path.basename(video)).join(', ')}`)

const renderArgs = [
  'run',
  '--locked',
  '--manifest-path',
  'src-tauri/Cargo.toml',
  '--bin',
  'cyclemetry-render-overlay',
  '--',
  '--activity',
  path.resolve(args.activity),
  '--template',
  path.resolve(args.template),
  '--out',
  path.resolve(overlayOut),
  '--width',
  String(width),
  '--height',
  String(height),
  '--duration',
  String(duration),
]
if (activityStart != null) renderArgs.push('--start', String(activityStart))

const tauriConfig = process.env.TAURI_CONFIG ?? JSON.stringify({ build: { frontendDist: [] } })
try {
  runCommand(args.cargo, renderArgs, {
    cwd: root,
    dryRun: args.dryRun,
    env: { ...process.env, TAURI_CONFIG: tauriConfig },
    printPrefix: 'TAURI_CONFIG=' + shellQuote(tauriConfig),
  })

  const compositeArgs = [
    path.join(root, 'scripts/composite-overlay.mjs'),
    ...args.videos.flatMap((video) => ['--video', path.resolve(video)]),
    '--overlay',
    path.resolve(overlayOut),
    '--out',
    path.resolve(args.out),
    '--offset',
    String(args.offset),
    '--duration',
    String(duration),
    '--encoder',
    args.encoder,
    '--crf',
    args.crf,
    '--preset',
    args.preset,
    '--pix-fmt',
    args.pixFmt,
    '--audio',
    args.audio,
    '--ffmpeg',
    args.ffmpeg,
  ]
  if (args.videoBitrate) compositeArgs.push('--video-bitrate', args.videoBitrate)
  if (args.dryRun) compositeArgs.push('--dry-run')

  runCommand(process.execPath, compositeArgs, { cwd: root, dryRun: false })
} catch (error) {
  console.error(`Error: ${error.message}`)
  process.exitCode = 1
} finally {
  if (tempDir && !args.keepOverlay && !args.dryRun) {
    fs.rmSync(tempDir, { recursive: true, force: true })
  } else if (!args.dryRun && fs.existsSync(overlayOut)) {
    console.log(`Overlay kept at: ${overlayOut}`)
  }
}
