# GTA

An open-world game HUD for ride footage, styled after the look of Grand Theft
Auto VI: thin vitals bars in the top left, a star rating, an "ammo" readout and
cash-style counters in the top right, a tilted minimap that turns with the
rider in the bottom left, and a race panel in the bottom right. The
palette is a Miami-at-dusk sunset: cobalt, violet, hot pink and orange.

This is an unofficial fan homage. It is not affiliated with or endorsed by
Rockstar Games, and it uses none of their logos, fonts or artwork. The icons
are our own SVGs in `templates/_assets` (`gta_heart.svg`, `gta_bolt.svg`,
`gta_cadence.svg`), and the type is two open-licence stand-ins:

- **Passion One Black** for the numbers, a chunky display face in the spirit of
  the game's money and HUD numerals.
- **Big Shoulders Display Bold** for labels, a condensed art-deco face in the
  spirit of the game's menus.

The game's own faces (Pricedown and Rockstar's in-house art-deco font) can't be
bundled in an app. Both bundled fonts are under the SIL Open Font License; the
licence texts sit next to them in `resources/fonts`.

| HUD element | Here |
| --- | --- |
| Health bar (heart) | Heart rate, scaled to the ride's range |
| Focus bar | Power, scaled to the ride's range |
| Stamina bar | Cadence, scaled to the ride's range |
| Wanted stars | **Effort**: heart rate across the ride's range, 0–5 stars |
| Ammo `17/80` | Speed / top speed of the clip |
| Cash | Distance ridden |
| Bank | Elevation climbed so far |
| Minimap + route | Tilted, heading-up OpenStreetMap view of the next ~400 m; route ahead teal |
| Map edge markers | North, and the finish of the ride until it comes into view |
| Waypoint distance | Distance left to the end of the ride |
| Clock and weather | Time of day and temperature |
| Street race panel | Ride time, grade and a progress bar |

## Design

- [YouTube Inspo](https://www.youtube.com/watch?v=GLpyHptx8lQ)

## Notes

- The minimap draws real streets and buildings from OpenStreetMap. The first
  preview of a ride downloads the area along the route once from the public
  Overpass API (overpass-api.de) and keeps it in the app data folder under
  `basemaps/`, so later previews and exports work offline. The request lists
  roughly 1 km squares the ride passes through. That first preview waits for
  the download. If it fails, for example with no internet, the map shows plain
  land with the route on it and tries again after a minute. The
  "© OpenStreetMap contributors" credit is required by the map data's licence
  and is always drawn.
- The plot's `follow` block sets the camera: `ahead` (metres of road in view),
  `pitch` and `anchor_y`. Map colors, road width and opacity are in its
  `basemap` block.
- The preview image below is a made-up ride on real Miami Beach streets.

- Authored at 4K (3840×2160) and scaled to the chosen output resolution.
- The stars use the meter's `segment_shape: "star"`. App versions older than
  that option draw them as five square blocks instead.
- Stars and the three vitals bars scale to the ride's own minimum and maximum,
  so they move on any ride. Set fixed `min`/`max` (for example your heart-rate
  zones) for a rating that means the same thing ride to ride.
- The clock needs GPS timestamps and the temperature needs a sensor that
  records it; without them those two readouts stay blank.
- Units follow the app's unit setting.
- Colors live in `scene.vars`, so `pink`, `route` and the rest re-theme the
  whole overlay in one edit.

## Preview

![GTA preview](preview.jpg)
