#!/usr/bin/env node
import fs from 'node:fs'
import path from 'node:path'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const gpmfExtract = require('gpmf-extract')
const goproTelemetry = require('gopro-telemetry')

const usage = `Usage:
  node scripts/inspect-gopro-gpmd.mjs --video GX010001.MP4 [options]

Options:
  --video <path>       GoPro MP4. Repeat for multiple chapter files.
                       Inputs are sorted by filename by default.
  --samples <n>        Number of GPS samples to print from each file. Default: 8
  --stream <key>       Telemetry stream key to inspect. Use GPS, ACCL, GYRO, GRAV,
                       etc. Default: GPS
  --gps-fix <n>        Minimum GPS fix. Default: 2
  --gps-precision <n>  Maximum GPS precision/DOP x100. Default: 500
  --chunk-size <bytes> Streaming read chunk size. Default: 8388608
  --json-out <path>    Write normalized GPS samples to JSON.
  --no-sort-videos     Keep --video inputs in the exact order provided.
  -h, --help           Show this help`

function fail(message) {
  console.error(`Error: ${message}\n`)
  console.error(usage)
  process.exit(1)
}

function parseArgs(argv) {
  const args = {
    videos: [],
    samples: 8,
    gpsFix: 2,
    gpsPrecision: 500,
    chunkSize: 8 * 1024 * 1024,
    stream: 'GPS',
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
      case '--samples':
        args.samples = Number(next())
        break
      case '--stream':
        args.stream = next()
        break
      case '--gps-fix':
        args.gpsFix = Number(next())
        break
      case '--gps-precision':
        args.gpsPrecision = Number(next())
        break
      case '--chunk-size':
        args.chunkSize = Number(next())
        break
      case '--json-out':
        args.jsonOut = next()
        break
      case '--no-sort-videos':
        args.sortVideos = false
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
  if (!Number.isInteger(args.samples) || args.samples < 0) fail('--samples must be a non-negative integer')
  if (!Number.isFinite(args.gpsFix) || args.gpsFix < 0) fail('--gps-fix must be a non-negative number')
  if (!Number.isFinite(args.gpsPrecision) || args.gpsPrecision <= 0) {
    fail('--gps-precision must be a positive number')
  }
  if (!Number.isInteger(args.chunkSize) || args.chunkSize <= 0) fail('--chunk-size must be a positive integer')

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

function bufferToArrayBuffer(buffer) {
  return buffer.buffer.slice(buffer.byteOffset, buffer.byteOffset + buffer.byteLength)
}

function extractGpmfFromFile(filePath, chunkSize) {
  const fileSize = fs.statSync(filePath).size
  return gpmfExtract((mp4boxFile) => {
    const fd = fs.openSync(filePath, 'r')
    const chunk = Buffer.allocUnsafe(chunkSize)
    let offset = 0
    let nextProgress = 10

    try {
      for (;;) {
        const bytesRead = fs.readSync(fd, chunk, 0, chunk.length, offset)
        if (bytesRead === 0) break
        const arrayBuffer = bufferToArrayBuffer(chunk.subarray(0, bytesRead))
        arrayBuffer.fileStart = offset
        mp4boxFile.appendBuffer(arrayBuffer)
        offset += bytesRead
        const progress = Math.floor((offset / fileSize) * 100)
        if (progress >= nextProgress) {
          console.log(`Read ${progress}% of ${path.basename(filePath)}`)
          nextProgress += 10
        }
      }
      mp4boxFile.flush()
    } finally {
      fs.closeSync(fd)
    }
  })
}

function walkStreams(node, found = [], key = null) {
  if (!node || typeof node !== 'object') return found
  if (node.samples && Array.isArray(node.samples)) found.push({ key, stream: node })
  for (const [childKey, value] of Object.entries(node)) walkStreams(value, found, childKey)
  return found
}

function isGpsStream(stream) {
  const name = String(stream.name ?? '').toUpperCase()
  const units = Array.isArray(stream.units) ? stream.units.join(',') : String(stream.units ?? '')
  return name.includes('GPS') || /\bdeg\b/i.test(units)
}

function firstNumber(...values) {
  for (const value of values) {
    if (value == null || value === '') continue
    const number = Number(value)
    if (Number.isFinite(number)) return number
  }
  return null
}

function normalizeGpsSample(sample) {
  const value = sample.value
  const sticky = sample.sticky ?? {}

  if (Array.isArray(value)) {
    return {
      ctsMs: firstNumber(sample.cts),
      date: sample.date ? new Date(sample.date).toISOString() : null,
      lat: firstNumber(value[0], value.lat, value.latitude),
      lon: firstNumber(value[1], value.lon, value.longitude),
      altM: firstNumber(value[2], value.alt, value.altitude),
      speedMps: firstNumber(value[3], value.speed, sticky.speed),
      fix: firstNumber(value[4], sticky.fix, sticky.GPSF),
      precision: firstNumber(value[5], sticky.precision, sticky.GPSD),
    }
  }

  if (value && typeof value === 'object') {
    return {
      ctsMs: firstNumber(sample.cts),
      date: sample.date ? new Date(sample.date).toISOString() : null,
      lat: firstNumber(value.lat, value.latitude, value.Latitude),
      lon: firstNumber(value.lon, value.lng, value.longitude, value.Longitude),
      altM: firstNumber(value.alt, value.altitude, value.Altitude),
      speedMps: firstNumber(value.speed, value['2D speed'], value.Speed),
      fix: firstNumber(value.fix, value.GPSF, sticky.fix, sticky.GPSF),
      precision: firstNumber(value.precision, value.GPSD, sticky.precision, sticky.GPSD),
    }
  }

  return {
    ctsMs: firstNumber(sample.cts),
    date: sample.date ? new Date(sample.date).toISOString() : null,
    rawValue: value,
  }
}

function normalizeSample(sample) {
  const { cts, date, sticky, value, ...fields } = sample
  return {
    ctsMs: firstNumber(cts),
    date: date ? new Date(date).toISOString() : null,
    value,
    ...fields,
    sticky,
  }
}

function summarize(samples) {
  const valid = samples.filter((sample) => Number.isFinite(sample.lat) && Number.isFinite(sample.lon))
  const speeds = samples.map((sample) => sample.speedMps).filter(Number.isFinite)
  return {
    count: samples.length,
    validPositionCount: valid.length,
    first: valid[0] ?? samples[0] ?? null,
    last: valid.at(-1) ?? samples.at(-1) ?? null,
    maxSpeedMps: speeds.length ? Math.max(...speeds) : null,
  }
}

const args = parseArgs(process.argv.slice(2))
for (const video of args.videos) assertFile(video, 'Video')

const output = []

for (const video of args.videos) {
  console.log(`\n${path.basename(video)}`)
  console.log('Extracting GPMF...')
  const extracted = await extractGpmfFromFile(video, args.chunkSize)
  console.log(
    `GPMF bytes: ${extracted.rawData.length}; telemetry start: ${
      extracted.timing?.start ? extracted.timing.start.toISOString() : 'unknown'
    }; video duration: ${Number(extracted.timing?.videoDuration ?? 0).toFixed(3)}s`,
  )

  const telemetry = await goproTelemetry(extracted, {
    stream: args.stream,
    repeatSticky: true,
    repeatHeaders: true,
    GPSFix: args.gpsFix,
    GPSPrecision: args.gpsPrecision,
  })
  const telemetryStreams = walkStreams(telemetry)
  const selectedStreams =
    args.stream.toUpperCase() === 'GPS'
      ? telemetryStreams.filter(({ stream }) => isGpsStream(stream))
      : telemetryStreams

  if (selectedStreams.length === 0) {
    console.log(`No ${args.stream} streams found after filtering.`)
    const streamList = await goproTelemetry(extracted, { streamList: true })
    console.log(`Available streams: ${JSON.stringify(streamList, null, 2)}`)
    output.push({ video, streams: [] })
    continue
  }

  const streams = selectedStreams.map(({ key, stream }) => {
    const samples = args.stream.toUpperCase() === 'GPS'
      ? stream.samples.map(normalizeGpsSample)
      : stream.samples.map(normalizeSample)
    const summary = args.stream.toUpperCase() === 'GPS' ? summarize(samples) : {
      count: samples.length,
      first: samples[0] ?? null,
      last: samples.at(-1) ?? null,
    }
    console.log(`Stream: ${key ?? 'unknown'} / ${stream.name ?? 'unnamed'} (${stream.samples.length} samples)`)
    if (args.stream.toUpperCase() === 'GPS') {
      console.log(`Valid positions: ${summary.validPositionCount}; max speed: ${summary.maxSpeedMps ?? 'unknown'} m/s`)
    }
    console.log(`First: ${JSON.stringify(summary.first)}`)
    console.log(`Last: ${JSON.stringify(summary.last)}`)
    if (args.samples > 0) {
      console.log(`Sample preview: ${JSON.stringify(samples.slice(0, args.samples), null, 2)}`)
    }
    return {
      key,
      name: stream.name ?? null,
      units: stream.units ?? null,
      summary,
      samples,
    }
  })

  output.push({
    video,
    timing: {
      start: extracted.timing?.start ? extracted.timing.start.toISOString() : null,
      videoDuration: extracted.timing?.videoDuration ?? null,
      frameDuration: extracted.timing?.frameDuration ?? null,
      gpmfSamples: extracted.timing?.samples?.length ?? null,
    },
    streams,
  })
}

if (args.jsonOut) {
  fs.writeFileSync(args.jsonOut, `${JSON.stringify(output, null, 2)}\n`)
  console.log(`\nWrote ${args.jsonOut}`)
}
