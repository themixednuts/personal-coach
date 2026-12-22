/** Loads are stored in pounds (to 0.1 lb); kilograms are only how they're shown and typed. */
export type LoadUnit = 'lb' | 'kg';

const LB_PER_KG = 2.20462;
const tenth = (n: number) => Math.round(n * 10) / 10;

/** A stored pound value in the user's unit, to 0.1. */
export const fromLb = (lb: number, unit: LoadUnit) => (unit === 'kg' ? tenth(lb / LB_PER_KG) : lb);

/** What the user typed, as the pounds the API expects. Blank and unreadable input pass through for the API to judge. */
export function toLb(text: string, unit: LoadUnit) {
	const value = text.trim();
	if (unit === 'lb' || value === '' || !Number.isFinite(Number(value))) return value;
	return String(tenth(Number(value) * LB_PER_KG));
}

export const loadUnitName = (unit: LoadUnit) => (unit === 'kg' ? 'kilograms' : 'pounds');
