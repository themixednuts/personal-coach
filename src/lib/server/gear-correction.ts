/**
 * After the owner changed what their dumbbells or kettlebells weigh: was it a mistake all along?
 * Then the sets logged with the old weight are wrong too, and so is the workout in progress. The
 * page keeps the weights from before in its address (`?was=`), so a reload asks the same, and
 * nothing changes before the owner says so.
 */
import type { RequestEvent } from '@sveltejs/kit';
import { Effect, Option, Schema } from 'effect';
import { unknownSizes, weightsText, type GearSizes } from '#lib/fitness/gear.js';
import { GearSizes as Sizes } from './contracts/train.js';
import { CoachValidationError, whenAvailable } from './effect/errors.js';
import { readForm } from './effect/form.js';
import { runAction } from './effect/sveltekit.js';
import { correctGear, gearLogged, type GearLogged } from './plan.js';

const decode = Schema.decodeUnknownOption(Sizes);
function sizesFrom(was: string | null) {
	try {
		return Option.getOrNull(decode({ ...unknownSizes, ...JSON.parse(was ?? '') }));
	} catch {
		return null;
	}
}

const isEmpty = ({ groups, workout }: GearLogged) => !groups.length && !workout;

/** What to ask about at this place. Null when there is nothing to correct. */
export const offerFor = (place: string, was: string | null) =>
	Effect.gen(function* () {
		const before = sizesFrom(was);
		const found = before && (yield* whenAvailable(gearLogged(place, before)));
		return found && !isEmpty(found) ? found : null;
	});

/** After a save: this page again with the question, or null when there is none. */
export const askAfter = (url: URL, place: string, before: GearSizes) =>
	Effect.map(offerFor(place, weightsText(before)), (offer) => {
		if (!offer) return null;
		const kept = [...url.searchParams].filter(([key]) => !key.startsWith('/') && key !== 'was');
		return `${url.pathname}?${new URLSearchParams([...kept, ['was', weightsText(before)]])}`;
	});

const numberOf = (text: string) => (/^\d{1,9}$/.test(text) ? Number(text) : null);
const setOf = (text: string) => {
	const [id, version] = text.split(':');
	return { id, version: numberOf(version ?? '') ?? -1 };
};
const weightOf = (text: string) => {
	const [weight, unit] = text.split(' ');
	return text
		? { weight: Number(weight), unit: unit === 'kg' ? ('kg' as const) : ('lb' as const) }
		: null;
};

/**
 * Gives the picked sets their weight, all or none. Each group posts `to:<n>` and its sets as
 * `sets:<n>`. The answer has what takes it back, in the same shape.
 */
export const correctLogged = (event: Pick<RequestEvent, 'fetch' | 'request'>, place: string) =>
	runAction(
		event,
		Effect.gen(function* () {
			const form = yield* readForm(event.request);
			const list = (name: string) =>
				form
					.getAll(name)
					.flatMap((value) => String(value).split(','))
					.filter(Boolean);
			const undoing = form.has('undo');
			const groups = list('group').map((n) => ({
				from: String(form.get(`from:${n}`) ?? ''),
				to: String(form.get(`to:${n}`) ?? ''),
				sets: list(`sets:${n}`)
			}));
			const picked = groups.filter(({ sets }) => sets.length);
			const workout = form.has('workout');
			if (!picked.length && !workout)
				return yield* new CoachValidationError({ message: 'Pick what to correct.', fields: {} });
			const { sets } = yield* correctGear({
				place,
				changes: picked.map((group) => ({
					to: weightOf(group.to),
					sets: group.sets.map(setOf)
				})),
				workout
			});
			const versions = new Map(sets.map((set) => [set.id, set.version]));
			return {
				corrected: {
					undone: undoing,
					workout,
					groups: picked.map(({ from, to, sets }) => ({
						from,
						to,
						sets: sets.map(setOf).map(({ id }) => `${id}:${versions.get(id)}`)
					}))
				}
			};
		}),
		{
			failure: ({ status, message }) => ({
				correction: status === 409 || status === 422 ? message : "Couldn't correct them. Try again."
			})
		}
	);
