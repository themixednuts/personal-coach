/** Loads are kept in the unit they were typed in, beside pounds to 0.1 lb for the totals. */
export type LoadUnit = 'lb' | 'kg';

/** The international pound: exactly this many kilograms. */
const KG_PER_LB = 0.45359237;
const tenth = (n: number) => Math.round(n * 10) / 10;

/** A pound value in the user's unit, to 0.1. */
export const fromLb = (lb: number, unit: LoadUnit) => (unit === 'kg' ? tenth(lb * KG_PER_LB) : lb);

/** A logged load in the user's unit: kilograms come back exactly as they were typed. */
export const loadIn = (set: { loadLb: number | null; loadKg: number | null }, unit: LoadUnit) =>
	unit === 'kg' && set.loadKg !== null
		? set.loadKg
		: set.loadLb === null
			? null
			: fromLb(set.loadLb, unit);

export const loadUnitName = (unit: LoadUnit) => (unit === 'kg' ? 'kilograms' : 'pounds');
