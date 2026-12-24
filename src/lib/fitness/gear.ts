import type { Location } from '#lib/server/plan.js';

export type GearSizes = Location['sizes'];

/** Nothing said yet about what the gear weighs. */
export const unknownSizes: GearSizes = {
	dumbbells: [],
	dumbbellRange: null,
	kettlebells: [],
	bars: [],
	plates: [],
	bands: [],
	vest: null
};

const bars = ['barbell', 'ezBar', 'plasticBarbell'];

/** The sizes of what is still there: gear that is taken off a place takes its weights along. */
export function sizesOf(equipment: readonly string[], sizes: GearSizes): GearSizes {
	const has = (id: string) => equipment.includes(id);
	return {
		dumbbells: has('dumbbells') ? sizes.dumbbells : [],
		dumbbellRange: has('dumbbells') ? sizes.dumbbellRange : null,
		kettlebells: has('kettlebell') ? sizes.kettlebells : [],
		bars: sizes.bars.filter((bar) => has(bar.kind)),
		plates: bars.some(has) ? sizes.plates : [],
		bands: has('bands') ? sizes.bands : [],
		vest: has('weightedVest') ? sizes.vest : null
	};
}
