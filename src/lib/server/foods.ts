import { Effect } from 'effect';
import { BarcodeLookup } from './contracts/food.js';
import { isUnavailable } from './effect/errors.js';
import { get, segment } from './effect/http.js';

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

export type Lookup = { prefill: Prefill } | { notFound: string } | { failed: string };

const servingText = (s: Product['servingSize']) =>
	s?.text ?? (s?.amount && s.unit ? `${s.amount} ${s.unit}` : null);

const round = (n: number | null | undefined) => (typeof n === 'number' ? Math.round(n) : null);

/** The product as a Log food prefill. Not found and unreachable are answers, not failures. */
const prefill = (code: string, product: Product): Lookup => {
	const serving = servingText(product.servingSize);
	const per = serving && product.perServing ? product.perServing : product.per100;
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
			attribution:
				product.source === 'openFoodFacts'
					? { text: product.attribution ?? 'Open Food Facts · ODbL', url: product.sourceUrl }
					: product.source === 'usda'
						? { text: product.attribution ?? 'USDA FoodData Central', url: product.sourceUrl }
						: null
		}
	};
};

/**
 * Looks a barcode up (`/v1/foods/barcode/{code}`). A contract mismatch still fails, so drift
 * shows as an error page instead of "no product".
 */
export const lookupBarcode = (code: string) =>
	get(`/v1/foods/barcode/${segment(code)}`, BarcodeLookup).pipe(
		Effect.map((body): Lookup =>
			body.product ? prefill(code, body.product) : { notFound: `No product found for ${code}.` }
		),
		Effect.catchIf(
			(e) =>
				e._tag === 'CoachValidationError' ||
				isUnavailable(e) ||
				(e._tag === 'CoachHttpError' && e.status === 404),
			(e): Effect.Effect<Lookup> =>
				Effect.succeed(
					e._tag === 'CoachValidationError'
						? { failed: "That code isn't a barcode. Check it and try again." }
						: e._tag === 'CoachHttpError' && e.status === 404
							? { notFound: `No product found for ${code}.` }
							: { failed: "Couldn't reach food sources. Try again." }
				)
		)
	);
