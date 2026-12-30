# Headless telemetry overlays

The desktop editor remains the usual way to compose and align an overlay. These
commands reuse its native renderer for local scripts, batch jobs, and footage
that has already passed through a stabilization or editing step.

## Requirements

- Node.js, Cargo and the desktop build prerequisites for this repository
- FFmpeg and FFprobe on PATH (the standalone overlay renderer uses Cyclemetry's
  native FFmpeg discovery)
- For the optional GoPro metadata inspector: run `pnpm install --frozen-lockfile`
  at the repository root

## Render a transparent overlay

Run from the repository root. Supply a GPX, FIT, or TCX activity and a template.
The Tauri configuration override below skips bundling the web UI for this
command; the Node wrapper applies it automatically.

```sh
TAURI_CONFIG='{"build":{"frontendDist":[]}}' cargo run --locked --manifest-path src-tauri/Cargo.toml --bin cyclemetry-render-overlay -- \
  --activity ride.fit --template templates/safa/safa.json --out overlay.mov \
  --width 1920 --height 1080 --start 18.5 --duration 30
```

`--start` is the time in seconds into the activity, not into the video.
Cropped exports write a placement sidecar next to the MOV. Keep both together
when compositing.

## Composite onto video

For a one-step render, pass one or more chapters. Files are sorted by name by
default; use `--no-sort-videos` to preserve argument order. Chapters must be
sequential and share compatible stream parameters for FFmpeg concatenation.

```sh
pnpm run render:ride \
  --video GX010001.MP4 --video GX020001.MP4 \
  --activity ride.fit --template docs/examples/safa-mph.json \
  --activity-start 18.5 --out finished.mp4
```

The optional MPH example uses the existing Safa design with a single speed
unit and repositioned readouts; the shared Safa template is unchanged.

If you omit `--activity-start`, automatic alignment is attempted only for
GPX when both the track and source video have usable timestamps. For FIT and
TCX, pass the offset explicitly or the template's start is used. `--offset`
delays the overlay when positive and trims its head when negative. Use
`--clip-duration 10` for a quick preview or `--dry-run` to inspect commands.

To reuse an existing overlay, run:

```sh
node scripts/composite-overlay.mjs \
  --video GX010001.MP4 --overlay overlay.mov --out finished.mp4
```

## Inspect GoPro telemetry

```sh
pnpm run inspect:gopro --video GX010001.MP4 --samples 3
```

The inspector is a diagnostic tool, not an automatic activity matcher.
Output may contain location coordinates; review it before sharing.

Run `node scripts/test-headless-overlay.mjs` for a short synthetic smoke test
that doesn't use anyone's ride data.
