#!/usr/bin/env node
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'

const usage = `Usage:
  node scripts/composite-overlay.mjs --video ride.mp4 --overlay overlay.mov --out final.mp4 [options]
  node scripts/composite-overlay.mjs --video GX010001.MP4 --video GX020001.MP4 --overlay overlay.mov --out final.mp4 [options]

Required:
  --video <path>       Ride video file. Repeat for sequential GoPro chapters.
                       Inputs are sorted by filename by default.
  --overlay <path>     Transparent Cyclemetry overlay .mov
  --out <path>         Output video path

Options:
  --offset <seconds>   Shift overlay relative to video. Positive starts overlay later;
                       negative skips that many seconds from overlay start. Default: 0
  --duration <seconds> Stop the final output after this many seconds.
  --placement <path>   Cyclemetry .placement.txt file. Defaults to <overlay>.placement.txt
  --x <px>             Overlay X position. Overrides placement file.
  --y <px>             Overlay Y position. Overrides placement file.
  --encoder <name>     Video encoder. Default: libx264
  --crf <n>            libx264/libx265 quality. Lower is better. Default: 18
  --preset <name>      libx264/libx265 preset. Default: medium
  --video-bitrate <v>  Bitrate for hardware encoders, e.g. 50000k
  --pix-fmt <format>   Output pixel format. Default: yuv420p
  --audio <mode>       copy, aac, or none. Default: aac
  --no-sort-videos     Keep --video inputs in the exact order provided.
  --ffmpeg <path>      FFmpeg binary. Default: ffmpeg
  --dry-run            Print ffmpeg command without running it
  -h, --help           Show this help

Notes:
  Multiple --video inputs are joined with FFmpeg's concat demuxer. This is a good
  fit for GoPro chapter files from the same recording, which usually share codec,
  resolution, frame rate, and audio layout.`

function fail(message) {
  console.error(`Error: ${message}\n`)
  console.error(usage)
  process.exit(1)
}

function parseArgs(argv) {
  const args = {
    videos: [],
    ffmpeg: 'ffmpeg',
    offset: 0,
    duration: null,
    encoder: 'libx264',
    crf: '18',
    preset: 'medium',
    pixFmt: 'yuv420p',
    audio: 'aac',
    dryRun: false,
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
      case '--overlay':
        args.overlay = next()
        break
      case '--out':
        args.out = next()
        break
      case '--offset':
        args.offset = Number(next())
        break
      case '--duration':
        args.duration = Number(next())
        break
      case '--placement':
        args.placement = next()
        break
      case '--x':
        args.x = Number(next())
        break
      case '--y':
        args.y = Number(next())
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
      case '--no-sort-videos':
        args.sortVideos = false
        break
      case '--ffmpeg':
        args.ffmpeg = next()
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
  if (!args.overlay) fail('Provide --overlay')
  if (!args.out) fail('Provide --out')
  if (!Number.isFinite(args.offset)) fail('--offset must be a number')
  if (args.duration != null && (!Number.isFinite(args.duration) || args.duration <= 0)) {
    fail('--duration must be a positive number')
  }
  if (args.x != null && !Number.isFinite(args.x)) fail('--x must be a number')
  if (args.y != null && !Number.isFinite(args.y)) fail('--y must be a number')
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

function parsePlacement(file) {
  if (!file || !fs.existsSync(file)) return {}
  const text = fs.readFileSync(file, 'utf8')
  const match = text.match(/x\s*=\s*(-?\d+)\s*px\s*,\s*y\s*=\s*(-?\d+)\s*px/i)
  if (!match) return {}
  return { x: Number(match[1]), y: Number(match[2]) }
}

function concatListPath(videos) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'cyclemetry-concat-'))
  const file = path.join(dir, 'videos.txt')
  const body = videos
    .map((video) => `file '${path.resolve(video).replaceAll("'", "'\\''")}'`)
    .join('\n')
  fs.writeFileSync(file, `${body}\n`)
  return { dir, file }
}

function encoderArgs({ encoder, crf, preset, videoBitrate }) {
  const args = ['-c:v', encoder]
  if (encoder.includes('videotoolbox') || encoder.includes('nvenc') || encoder.includes('qsv')) {
    if (videoBitrate) args.push('-b:v', videoBitrate)
  } else {
    args.push('-crf', crf, '-preset', preset)
  }
  return args
}

function shellQuote(value) {
  if (/^[A-Za-z0-9_./:=,+-]+$/.test(value)) return value
  return `'${value.replaceAll("'", "'\\''")}'`
}

const args = parseArgs(process.argv.slice(2))
if (!args.dryRun && fs.existsSync(args.out)) fail(`Output already exists: ${args.out}`)

for (const video of args.videos) assertFile(video, 'Video')
if (!args.dryRun) assertFile(args.overlay, 'Overlay')

const placementFile = args.placement ?? `${args.overlay}.placement.txt`
const placement = parsePlacement(placementFile)
const x = args.x ?? placement.x ?? 0
const y = args.y ?? placement.y ?? 0

if (!Number.isInteger(x) || !Number.isInteger(y)) {
  fail('Overlay x/y must be whole pixels')
}

let temp = null
let inputArgs
if (args.videos.length === 1) {
  inputArgs = ['-i', args.videos[0]]
} else {
  temp = concatListPath(args.videos)
  inputArgs = ['-f', 'concat', '-safe', '0', '-i', temp.file]
}

const offset = args.offset
const overlayTiming =
  offset >= 0
    ? `setpts=PTS-STARTPTS+${offset}/TB`
    : `trim=start=${Math.abs(offset)},setpts=PTS-STARTPTS`
const filter =
  `[1:v]format=rgba,${overlayTiming}[ov];` +
  `[0:v][ov]overlay=${x}:${y}:format=auto:eof_action=pass:shortest=0[outv]`

const ffmpegArgs = [
  '-hide_banner',
  '-n',
  ...inputArgs,
  '-i',
  args.overlay,
  '-filter_complex',
  filter,
  '-map',
  '[outv]',
]
if (args.duration != null) ffmpegArgs.push('-t', String(args.duration))

if (args.audio !== 'none') {
  ffmpegArgs.push('-map', '0:a?')
  if (args.audio === 'copy') {
    ffmpegArgs.push('-c:a', 'copy')
  } else {
    ffmpegArgs.push('-c:a', 'aac', '-b:a', '192k')
  }
}

ffmpegArgs.push(...encoderArgs(args), '-pix_fmt', args.pixFmt, '-movflags', '+faststart', args.out)

console.log(`Overlay placement: x=${x}, y=${y}`)
console.log(`Overlay offset: ${offset}s`)
console.log(`Video order: ${args.videos.map((video) => path.basename(video)).join(', ')}`)
if (placement.x != null || placement.y != null) console.log(`Placement file: ${placementFile}`)

if (args.dryRun) {
  console.log([args.ffmpeg, ...ffmpegArgs].map(shellQuote).join(' '))
  if (temp) fs.rmSync(temp.dir, { recursive: true, force: true })
  process.exit(0)
}

const result = spawnSync(args.ffmpeg, ffmpegArgs, { stdio: 'inherit' })
if (temp) fs.rmSync(temp.dir, { recursive: true, force: true })
if (result.error) fail(result.error.message)
process.exit(result.status ?? 1)
