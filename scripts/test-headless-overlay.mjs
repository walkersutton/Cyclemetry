#!/usr/bin/env node
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('..', import.meta.url))
const temp = mkdtempSync(path.join(os.tmpdir(), 'cyclemetry-cli-smoke-'))
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, encoding: 'utf8', timeout: 600_000 })
try {
  const activity = path.join(temp, 'fixture.gpx')
  writeFileSync(activity, `<?xml version="1.0"?>
<gpx version="1.1" creator="Cyclemetry synthetic fixture" xmlns="http://www.topografix.com/GPX/1/1">
<trk><trkseg>
${Array.from({ length: 6 }, (_, i) => `<trkpt lat="${40 + 0.0001*i}" lon="-80"><ele>${200+i}</ele><time>2026-01-01T00:00:0${i}Z</time></trkpt>`).join('\n')}
</trkseg></trk></gpx>`)
  const a = path.join(temp, 'Chapter 1.mp4')
  const b = path.join(temp, 'Chapter 2.mp4')
  for (const f of [a, b]) {
    run('ffmpeg', ['-v','error','-f','lavfi','-i','color=c=gray:s=640x360:r=30:d=1',
      '-metadata','creation_time=2026-01-01T00:00:01Z','-pix_fmt','yuv420p','-c:v','libx264',f])
  }
  const output = path.join(temp, 'finished.mp4')
  const result = run(process.execPath, ['scripts/render-and-composite.mjs', '--video', b, '--video', a,
    '--activity', activity, '--template', 'docs/examples/safa-mph.json', '--out', output, '--clip-duration', '2'])
  assert.match(result, /Activity start: 1\.000s/)
  assert.match(result, /Video order: Chapter 1\.mp4, Chapter 2\.mp4/)
  const duration = Number(run('ffprobe', ['-v','error','-show_entries','format=duration','-of','csv=p=0',output]))
  assert.ok(Math.abs(duration - 2) < 0.1, `Unexpected duration: ${duration}`)
  console.log('Headless overlay smoke test passed.')
} finally {
  rmSync(temp, { recursive: true, force: true })
}
