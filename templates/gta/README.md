# GTA

An open-world game HUD for ride footage, styled after the look of Grand Theft
Auto VI: thin vitals bars in the top left, a star rating, an "ammo" readout and
cash-style counters in the top right, a rounded-square minimap with the route
ahead in pink in the bottom left, and a race panel in the bottom right. The
palette is a Miami-at-dusk sunset: cobalt, violet, hot pink and orange.

This is an unofficial fan homage. It is not affiliated with or endorsed by
Rockstar Games, and it uses none of their logos, fonts or artwork: every shape
here is drawn by the renderer, and the type is the app's bundled Rajdhani and
Bebas Neue.

| HUD element | Here |
| --- | --- |
| Health bar (heart) | Heart rate, scaled to the ride's range |
| Focus bar | Power, scaled to the ride's range |
| Stamina bar | Cadence, scaled to the ride's range |
| Wanted stars | **Effort**: heart rate across the ride's range, 0–5 stars |
| Ammo `17/80` | Speed / top speed of the clip |
| Cash | Distance ridden |
| Bank | Elevation climbed so far |
| Minimap + route | Whole course, ridden part grey, route ahead pink |
| Waypoint distance | Distance left to the end of the clip |
| Clock and weather | Time of day and temperature |
| Street race panel | Ride time, grade and a progress bar |

## Design

- [YouTube Inspo](https://www.youtube.com/watch?v=GLpyHptx8lQ)

## Notes

- Authored at 4K (3840×2160) and scaled to the chosen output resolution.
- The stars use the meter's `segment_shape: "star"`. App versions older than
  that option draw them as five square blocks instead.
- Stars and the three vitals bars scale to the ride's own minimum and maximum,
  so they move on any ride. Set fixed `min`/`max` (for example your heart-rate
  zones) for a rating that means the same thing ride to ride.
- The clock needs GPS timestamps and the temperature needs a sensor that
  records it; without them those two readouts stay blank.
- Units follow the app's unit setting.
- Colors live in `scene.vars`, so `pink`, `purple` and the rest re-theme the
  whole overlay in one edit.

## Preview

![GTA preview](preview.jpg)
