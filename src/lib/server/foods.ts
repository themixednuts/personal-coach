import { Effect } from 'effect';
import { BarcodeLookup } from './contracts/food.js';
import { isUnavailable } from './effect/errors.js';
import { get, segment } from './effect/http.js';
import { emptyPart, type DraftPart } from '#lib/supplements/draft.js';

type Product = NonNullable<(typeof BarcodeLookup.Type)['product']>;

/** What the Log food sheet is prefilled with. Unknown values stay null, never 0. */
export type Prefill = {
	code: string;
	name: string | null;
	brand: string | null;
	portion: string | null;
	source: 'packageLabel' | 'foodDatabase';
	calories: number | null;
	proteinG: number | null;
	carbsG: number | null;
	fatG: number | null;
	attribution: { text: string; url: string | null } | null;
};

type Missed = { notFound: string } | { failed: string };
export type Lookup = { prefill: Prefill } | Missed;

const servingText = (s: Product['servingSize']) =>
	s?.text ?? (s?.amount && s.unit ? `${s.amount} ${s.unit}` : null);

const round = (n: number | null | undefined) => (typeof n === 'number' ? Math.round(n) : null);

/** The product as a Log food prefill. Not found and unreachable are answers, not failures. */
const prefill = (code: string, product: Product): Lookup => {
	const serving = servingText(product.servingSize);
	const per = serving && product.perServing ? product.perServing : product.per100;
	const credit = attributed(product);
	return {
		prefill: {
			code,
			name: product.name,
			brand: product.brand,
			portion:
				serving && product.perServing ? serving : product.per100Unit && `100 ${product.per100Unit}`,
			source: product.source === 'user' ? 'packageLabel' : 'foodDatabase',
			calories: round(per?.kcal),
			proteinG: round(per?.proteinG),
			carbsG: round(per?.carbsG),
			fatG: round(per?.fatG),
			attribution: credit === null ? null : { text: credit, url: product.sourceUrl }
		}
	};
};

const attributed = (product: Product) =>
	product.source === 'openFoodFacts'
		? (product.attribution ?? 'Open Food Facts · ODbL')
		: product.source === 'usda'
			? (product.attribution ?? 'USDA FoodData Central')
			: null;

/** The same product as something that goes in a shake: a serving of it, else 100 g or ml. */
export const lookupPart = (code: string) =>
	looked(code, (product) => {
		const { servingSize: size, perServing, per100, per100Unit } = product;
		const serving = size?.amount && size.unit && perServing;
		const values = serving ? perServing : per100Unit ? per100 : null;
		const amount = serving ? String(size.amount) : values ? '100' : '';
		const text = (value: number | null | undefined) =>
			typeof value === 'number' ? String(value) : '';
		const part: DraftPart = {
			...emptyPart(),
			name: (product.name ?? '').slice(0, 80),
			amount,
			per: amount,
			unit: serving ? (size.unit ?? '') : values ? (per100Unit ?? '') : '',
			calories: text(values?.kcal),
			proteinG: text(values?.proteinG),
			carbsG: text(values?.carbsG),
			fatG: text(values?.fatG),
			source: product.source === 'user' ? 'packageLabel' : 'foodDatabase',
			productId: product.id
		};
		return { part, gtin: product.gtin, credit: attributed(product) ?? '' };
	}).pipe(
		Effect.map((found) =>
			'notFound' in found
				? { problem: `${found.notFound} Type it from the label.` }
				: 'failed' in found
					? { problem: found.failed }
					: found
		)
	);

/**
 * Looks a barcode up (`/v1/foods/barcode/{code}`). A contract mismatch still fails, so drift
 * shows as an error page instead of "no product".
 */
export const lookupBarcode = (code: string) => looked(code, (product) => prefill(code, product));

const looked = <A>(code: string, use: (product: Product) => A) =>
	get(`/v1/foods/barcode/${segment(code)}`, BarcodeLookup).pipe(
		Effect.map((body): A | Missed =>
			body.product ? use(body.product) : { notFound: `No product found for ${code}.` }
		),
		Effect.catchIf(
			(e) =>
				e._tag === 'CoachValidationError' ||
				isUnavailable(e) ||
				(e._tag === 'CoachHttpError' && e.status === 404),
			(e): Effect.Effect<Missed> =>
				Effect.succeed(
					e._tag === 'CoachValidationError'
						? { failed: "That code isn't a barcode. Check it and try again." }
						: e._tag === 'CoachHttpError' && e.status === 404
							? { notFound: `No product found for ${code}.` }
							: { failed: "Couldn't reach food sources. Try again." }
				)
		)
	);
