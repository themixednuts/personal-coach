/** The form for a shake or a supplement: everything as typed, and what is kept of it. */
import type { Part, Supplement } from '#lib/server/contracts/supplements.js';

export const valueFields = ['calories', 'proteinG', 'carbsG', 'fatG'] as const;
type ValueField = (typeof valueFields)[number];

export type DraftPart = Record<ValueField | 'name' | 'amount' | 'unit' | 'tub', string> & {
	/** Values that came with a barcode are for this amount: with another, they change along. */
	per: string;
	source: Part['source'];
	productId: string;
};
export type Draft = {
	name: string;
	often: Supplement['often'];
	parts: DraftPart[];
};

export const emptyPart = (): DraftPart => ({
	name: '',
	amount: '',
	unit: '',
	calories: '',
	proteinG: '',
	carbsG: '',
	fatG: '',
	tub: '',
	per: '',
	source: 'packageLabel',
	productId: ''
});

/** A shake is only due when the owner says so; what is a supplement is mostly daily. */
export const emptyDraft = (kind: Supplement['kind']): Draft => ({
	name: '',
	often: kind === 'shake' ? 'whenever' : 'daily',
	parts: [emptyPart()]
});

const text = (value: number | null) => (value === null ? '' : String(value));

export const draftOf = ({ name, often, parts }: Supplement): Draft => ({
	name,
	often,
	parts: parts.map((part) => ({
		name: part.name,
		amount: text(part.amount),
		unit: part.unit ?? '',
		calories: text(part.values.calories),
		proteinG: text(part.values.proteinG),
		carbsG: text(part.values.carbsG),
		fatG: text(part.values.fatG),
		tub: part.tub ?? '',
		per: part.productId ? text(part.amount) : '',
		source: part.source,
		productId: part.productId ?? ''
	}))
});

/** A typed number with a point or a comma. Null when blank, undefined when it isn't one. */
export function typed(value: string) {
	const plain = value.trim().replace(',', '.');
	if (!plain) return null;
	const number = Number(plain);
	return Number.isFinite(number) && number >= 0 ? number : undefined;
}

const tenth = (value: number) => Math.round(value * 10) / 10;

/** Values that came with a barcode, for the amount it says now. What is unknown stays unknown. */
export function rescaled(part: DraftPart): DraftPart {
	const [per, amount] = [typed(part.per), typed(part.amount)];
	if (!per || !amount || per === amount) return part;
	const scaled = { ...part, per: part.amount };
	for (const field of valueFields) {
		const value = typed(part[field]);
		if (value) scaled[field] = String(tenth((value * amount) / per));
	}
	return scaled;
}

/** Puts what a barcode says where nothing is written yet, or adds it. */
export function filled(parts: readonly DraftPart[], found: DraftPart): DraftPart[] {
	const blank = parts.findIndex((part) => !part.name.trim() && !part.amount.trim());
	return blank < 0 ? [...parts, found] : parts.map((part, i) => (i === blank ? found : part));
}

const isBlank = (part: DraftPart) =>
	![part.name, part.amount, ...valueFields.map((field) => part[field])].some((value) =>
		value.trim()
	);

/** What is kept, or what to correct. The server checks the rest. */
export function supplementOf(
	kind: Supplement['kind'],
	draft: Draft,
	started: Supplement['started']
): Supplement | { problem: string } {
	const parts: Part[] = [];
	// A part left empty isn't in it.
	const written = kind === 'shake' ? draft.parts.filter((part) => !isBlank(part)) : draft.parts;
	for (const part of written.map(rescaled)) {
		const amount = typed(part.amount);
		const [calories, proteinG, carbsG, fatG] = valueFields.map((field) => typed(part[field]));
		if (amount === undefined) return { problem: 'Enter the amount as a number, like 30.' };
		if (
			calories === undefined ||
			proteinG === undefined ||
			carbsG === undefined ||
			fatG === undefined
		)
			return { problem: 'Enter values as numbers, or leave them blank.' };
		const none = [calories, proteinG, carbsG, fatG].every((value) => value === null);
		parts.push({
			name: part.name.trim() || (kind === 'supplement' ? draft.name.trim() : ''),
			amount,
			unit: part.unit.trim() || null,
			values: { calories, proteinG, carbsG, fatG },
			source: none && !part.productId ? 'estimate' : part.source,
			productId: part.productId || null,
			tub: part.tub || null
		});
	}
	if (!parts.length) return { problem: 'Enter what goes in it.' };
	return { name: draft.name.trim() || parts[0].name, kind, often: draft.often, parts, started };
}
