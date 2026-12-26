// Linear light multipliers. Directions are in bridge space (+X bow, +Y up,
// +Z starboard). The photographic sky is already graded for sRGB display.
export const film = {
  exposure: 1.09,
  key: { direction: [19, 8.4, 2.5], color: 0xd5eaf2, closed: 4.15, open: 3.52 },
  rim: { direction: [-7, 4, -17], color: 0xc9e8ee, power: 1.84 },
  bounce: { sky: 0xb6c6cb, ground: 0x827061, power: .28 },
  reflection: { body: .61, glass: .96, terminal: .55, sky: 1.12, grids: 4.7 },
  cabin: { closed: 1.1, open: 1.83, practicals: 1.18 },
  station: { flood: 26, searchlight: 34, collar: 2.5 },
  stock: { saturation: .62, roughness: .88, grain: .76 },
  sky: { tilt: 15, right: .69, down: .041, gain: 1, halfHeight: .346, halfWidth: .64 },
  // Apparent frame margin only. Do not rescale the hull, crew or coupler.
  berth: { desktop: 1.15, portrait: 1.085, shiftX: .036, shiftY: .053 },
} as const;
