# Zones

A training-log style overlay built around the rider's own power and heart-rate
zones. A full-width panel along the bottom carries a zone-colored power chart
(each stretch filled in the color of its zone) with a zone-colored heart-rate
line under it, so the shape of the whole effort reads at a glance. On the
right, big power and heart-rate readouts sit over bars that light up in the
current zone's color, with cadence, speed and ride time below.

## Notes

- Authored at 4K (3840×2160) and scaled to the chosen output resolution.
- Zone colors come from **Settings → General → Training zones** (FTP and
  threshold or max heart rate), or from Intervals.icu: tick "Also use my power
  and heart-rate zones" when connecting, or turn zone colors on with
  Intervals.icu connected. Zones stay on your computer and are never saved into
  the template.
- With no zones set, the charts fall back to built-in bands for a 250 W FTP and
  182 bpm threshold heart rate, and the bars draw white.
- Zone palette, lowest first: gray, blue, green, yellow, orange, red, purple.
- Needs a file with power and heart rate. Missing metrics leave their chart or
  readout blank rather than breaking the layout.
- Colors for the panel and text are in `scene.vars`.

## Preview

![Zones preview](preview.jpg)
