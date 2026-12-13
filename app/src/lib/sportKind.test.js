import test from 'node:test'
import assert from 'node:assert/strict'
import { sportKind } from './sportKind.js'

const cases = {
  ride: [
    'Ride',
    'VirtualRide',
    'GravelRide',
    'EBikeRide',
    'TrackRide',
    'Cyclocross',
    'Handcycle',
    'Velomobile',
  ],
  run: ['Run', 'TrailRun', 'VirtualRun'],
  walk: ['Walk', 'Snowshoe'],
  climb: ['Hike', 'RockClimbing'],
  water: [
    'Swim',
    'OpenWaterSwim',
    'Surfing',
    'Windsurf',
    'Kitesurf',
    'WaterSport',
  ],
  paddle: [
    'Rowing',
    'VirtualRow',
    'Kayaking',
    'Canoeing',
    'StandUpPaddling',
    'Sail',
  ],
  snow: ['AlpineSki', 'NordicSki', 'RollerSki', 'Snowboard'],
  gym: [
    'WeightTraining',
    'Crossfit',
    'Workout',
    'HighIntensityIntervalTraining',
    'Elliptical',
    'StairStepper',
  ],
  yoga: ['Yoga', 'Pilates'],
  other: ['Golf', 'Other', '', null, undefined],
}

for (const [kind, types] of Object.entries(cases)) {
  test(`sportKind: ${kind}`, () => {
    for (const t of types) assert.equal(sportKind(t), kind, String(t))
  })
}
