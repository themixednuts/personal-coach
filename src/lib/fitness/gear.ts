import type { Location } from '#lib/server/plan.js';

export type GearSizes = Location['sizes'];
export type Piece = GearSizes['kettlebells'][number];
export type Unit = Piece['unit'];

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

const barKinds = ['barbell', 'ezBar', 'plasticBarbell'] as const;
type BarKind = (typeof barKinds)[number];

/** The weights that sets are logged with one by one, as text: for an address, and to compare. */
export const weightsText = ({ dumbbells, dumbbellRange, kettlebells }: GearSizes) =>
	JSON.stringify({ dumbbells, dumbbellRange, kettlebells });

/** What to offer to tap: the sizes shops sell most. Any other weight can be typed. */
export const commonSizes = {
	kettlebell: { lb: [10, 15, 20, 25, 30, 35, 44, 53, 70], kg: [4, 6, 8, 10, 12, 16, 20, 24, 32] },
	dumbbells: { lb: [5, 8, 10, 15, 20, 25, 30, 35, 40, 50], kg: [2, 4, 5, 8, 10, 12, 15, 20, 25] },
	barbell: { lb: [45, 35, 25, 15], kg: [20, 15, 10] },
	ezBar: { lb: [15, 20, 25], kg: [7, 10] },
	plasticBarbell: { lb: [2, 5, 10], kg: [1, 2, 5] },
	plates: { lb: [2.5, 5, 10, 25, 35, 45], kg: [1.25, 2.5, 5, 10, 15, 20, 25] },
	weightedVest: { lb: [10, 20, 30, 40], kg: [5, 10, 15, 20] }
} as const;
export type SizedKind = keyof typeof commonSizes;

/** How many of a size there usually are. It shows on the size, to change before it is saved. */
export const usualCount: Partial<Record<SizedKind, number>> = {
	kettlebell: 1,
	dumbbells: 2,
	plates: 2
};

export const bandLevels = {
	extraLight: 'Extra light',
	light: 'Light',
	medium: 'Medium',
	heavy: 'Heavy',
	extraHeavy: 'Extra heavy'
} as const;

const lbPerKg = 1 / 0.45359237;
export const inLb = (piece: { weight: number; unit: Unit }) =>
	piece.unit === 'kg' ? piece.weight * lbPerKg : piece.weight;

/** "35 lb": how a size is written and posted. */
export const sizeKey = (piece: { weight: number; unit: Unit }) => `${piece.weight} ${piece.unit}`;
const readKey = (key: string) => {
	const [, weight, unit] = /^(\d+(?:\.\d+)?) (lb|kg)$/.exec(key) ?? [];
	return weight ? { weight: Number(weight), unit: unit as Unit } : null;
};

/** Weights typed by hand, "28" or "28, 40". Null when one isn't a number. */
export function typedWeights(text: string): number[] | null {
	const parts = text.split(/[\s,;]+/).filter(Boolean);
	return parts.every((part) => /^\d{1,4}(\.\d{1,3})?$/.test(part)) ? parts.map(Number) : null;
}

/** The pieces of one kind a place has saved. */
export function piecesOf(kind: SizedKind, sizes: GearSizes): readonly Piece[] {
	if (kind === 'kettlebell') return sizes.kettlebells;
	if (kind === 'dumbbells') return sizes.dumbbells;
	if (kind === 'plates') return sizes.plates;
	if (kind === 'weightedVest') return sizes.vest ? [{ ...sizes.vest, count: null }] : [];
	return sizes.bars.filter((bar) => bar.kind === kind);
}

/** One kind's sizes from the gear form, or null when a typed one isn't a number. */
function readPieces(form: FormData, kind: SizedKind, saved: readonly Piece[]): Piece[] | null {
	const typed = typedWeights(String(form.get(`own:${kind}`) ?? ''));
	if (!typed) return null;
	const unit: Unit = form.get(`unit:${kind}`) === 'kg' ? 'kg' : 'lb';
	const keys = new Set([
		...form.getAll(`size:${kind}`).map(String),
		...typed.map((weight) => sizeKey({ weight, unit }))
	]);
	return [...keys].flatMap((key) => {
		const size = readKey(key);
		if (!size) return [];
		const counted = form.get(`count:${kind}:${key}`);
		const count = counted
			? Number(counted)
			: counted === null && usualCount[kind] && !saved.some((piece) => sizeKey(piece) === key)
				? usualCount[kind]
				: counted === ''
					? null
					: (saved.find((piece) => sizeKey(piece) === key)?.count ?? null);
		return [{ ...size, count }];
	});
}

/** The gear form's weights. `saved` keeps what the form has no field for. */
export function readSizes(form: FormData, saved: GearSizes): GearSizes | null {
	const has = new Set(form.getAll('equipment').map(String));
	const read = (kind: SizedKind, there: boolean) =>
		there ? readPieces(form, kind, piecesOf(kind, saved)) : [];
	const kettlebells = read('kettlebell', has.has('kettlebell'));
	const dumbbells = read('dumbbells', has.has('dumbbells'));
	const plates = read(
		'plates',
		barKinds.some((kind) => has.has(kind))
	);
	const vest = read('weightedVest', has.has('weightedVest'));
	const bars = barKinds.map((kind) => ({ kind, pieces: read(kind, has.has(kind)) }));
	if (!kettlebells || !dumbbells || !plates || !vest || bars.some((bar) => !bar.pieces))
		return null;

	const amount = (name: string) => typedWeights(String(form.get(`range:${name}`) ?? ''))?.[0];
	const max = has.has('dumbbells') && form.get('range') === 'on' ? amount('max') : undefined;
	const heaviest = vest.reduce<Piece | null>(
		(best, piece) => (best && inLb(best) > inLb(piece) ? best : piece),
		null
	);
	return {
		kettlebells,
		dumbbells,
		plates,
		bars: bars.flatMap(({ kind, pieces }) =>
			(pieces ?? []).map((piece) => ({ kind: kind as BarKind, ...piece }))
		),
		dumbbellRange:
			max === undefined
				? null
				: {
						min: amount('min') ?? max,
						max,
						step: amount('step') ?? 5,
						unit: form.get('range:unit') === 'kg' ? 'kg' : 'lb',
						adjustable: saved.dumbbellRange?.adjustable ?? true,
						count: Number(form.get('range:count')) || null
					},
		bands: has.has('bands')
			? form
					.getAll('bands')
					.flatMap((level) => (String(level) in bandLevels ? [level as Band] : []))
			: [],
		vest: heaviest && {
			weight: heaviest.weight,
			unit: heaviest.unit,
			step:
				saved.vest && sizeKey(saved.vest) === sizeKey(heaviest) ? (saved.vest.step ?? null) : null
		}
	};
}
type Band = GearSizes['bands'][number];

/** What these weights do to the plan, said right where they are picked. '' when nothing stands out. */
export function sizesEffect(kind: 'kettlebell' | 'dumbbells', sizes: GearSizes): string {
	const pieces = piecesOf(kind, sizes)
		.map((piece) => ({ ...piece, lb: inLb(piece) }))
		.sort((a, b) => a.lb - b.lb);
	if (kind === 'dumbbells' && sizes.dumbbellRange) return '';
	if (!pieces.length)
		return "Left blank, the plan learns from the weights you log, and can't tell what else you have.";
	const says: string[] = [];
	if (pieces.length === 1)
		says.push("With one weight, you'll progress by reps, then by harder moves and slower reps.");
	else {
		const jump = pieces.slice(1).some((piece, i) => piece.lb / pieces[i].lb > 1.2);
		if (jump) says.push("Those are big jumps, so you'll add reps before you go up.");
	}
	if (pieces.every((piece) => piece.count === 1))
		says.push('No two alike, so moves that need a pair stay out.');
	return says.join(' ');
}

/** A short line of what a place's gear weighs, or null when nothing is known. */
export function sizesSummary(kind: string, sizes: GearSizes): string | null {
	if (kind === 'bands') {
		return sizes.bands.map((level) => bandLevels[level]).join(', ') || null;
	}
	if (!(kind in commonSizes)) return null;
	const parts = piecesOf(kind as SizedKind, sizes).map(
		(piece) => `${piece.count && piece.count > 1 ? `${piece.count} x ` : ''}${sizeKey(piece)}`
	);
	const range = kind === 'dumbbells' ? sizes.dumbbellRange : null;
	if (range) parts.push(`${range.min} to ${range.max} ${range.unit}`);
	return parts.join(', ') || null;
}
