import { error, type RequestEvent } from '@sveltejs/kit';
import { Effect } from 'effect';
import { whenAvailable, CoachValidationError } from '#lib/server/effect/errors.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { lookupPart } from '#lib/server/foods.js';
import { listPantry } from '#lib/server/pantry.js';
import {
	addSupplement,
	changeSupplement,
	readSupplements,
	removeSupplement,
	takenText,
	takeSupplement
} from '#lib/server/supplements.js';
import {
	draftOf,
	emptyDraft,
	emptyPart,
	filled,
	supplementOf,
	type Draft,
	type DraftPart
} from '#lib/supplements/draft.js';
import type { Actions, PageServerLoad } from './$types.js';

const list = '/food/supplements';
const kinds = ['shake', 'supplement'] as const;

const find = (id: string) =>
	Effect.map(readSupplements, ({ items }) => items.find((item) => item.id === id) ?? null);

/** One of them, or a new `shake` or `supplement`. */
export const load: PageServerLoad = async (event) => {
	const { id } = event.params;
	const fresh = kinds.find((kind) => kind === id);
	const [item, pantry] = await runLoad(
		event,
		Effect.all([fresh ? Effect.succeed(null) : find(id), whenAvailable(listPantry)], {
			concurrency: 'unbounded'
		}),
		{ unavailable: 'Your shakes and supplements are unavailable. Reload to try again.' }
	);
	const kind = item?.kind ?? fresh;
	if (!kind) error(404, "That isn't one of your shakes and supplements any more.");
	return {
		kind,
		item: item && { id: item.id, name: item.name, version: item.version },
		draft: item ? draftOf(item) : emptyDraft(kind),
		requestId: crypto.randomUUID(),
		/** What a serving can come from. */
		tubs: (pantry ?? [])
			.filter((batch) => batch.cookId === null && batch.quantity !== 0)
			.map(({ id, name, location }) => ({ id, name, location }))
			.sort((a, b) => a.name.localeCompare(b.name))
	};
};

const often = ['daily', 'trainingDays', 'whenever'] as const;
const sources = ['packageLabel', 'foodDatabase', 'estimate'] as const;

/** The form as typed. Each part has every field once, in order. */
function draftFrom(form: FormData): Draft {
	const all = Object.fromEntries(
		Object.keys(emptyPart()).map((field) => [field, form.getAll(`part.${field}`).map(String)])
	) as Record<keyof DraftPart, string[]>;
	return {
		name: String(form.get('name') ?? ''),
		often: often.find((value) => value === form.get('often')) ?? 'whenever',
		parts: all.per.map((_, i) => {
			const at = (field: keyof DraftPart) => all[field][i] ?? '';
			return {
				name: at('name'),
				amount: at('amount'),
				unit: at('unit'),
				calories: at('calories'),
				proteinG: at('proteinG'),
				carbsG: at('carbsG'),
				fatG: at('fatG'),
				tub: at('tub'),
				per: at('per'),
				source: sources.find((value) => value === at('source')) ?? 'estimate',
				productId: at('productId')
			};
		})
	};
}

/** Changes the form itself, and shows it again. Nothing is kept yet. */
async function redraw(event: RequestEvent, form: FormData, change: string) {
	const draft = draftFrom(form);
	const [what, at] = change.split(':');
	if (what === 'more') return { draft: { ...draft, parts: [...draft.parts, emptyPart()] } };
	if (what === 'drop')
		return { draft: { ...draft, parts: draft.parts.filter((_, i) => i !== Number(at)) } };
	const code = String(form.get('barcode') ?? '').replace(/\s+/g, '');
	if (!code) return { draft, note: 'Scan a barcode or type its number.' };
	return runAction(
		event,
		Effect.gen(function* () {
			const found = yield* lookupPart(code);
			if ('problem' in found) return { draft, note: found.problem };
			const batch = (yield* whenAvailable(listPantry))?.find(
				(batch) => batch.gtin === found.gtin && batch.quantity !== 0
			);
			const part = { ...found.part, tub: batch?.id ?? '' };
			return {
				draft: { ...draft, parts: filled(draft.parts, part) },
				note: `Found ${part.name || 'it, without a name'}. ${found.credit}`
			};
		}),
		{ failure: () => ({ draft, note: "Couldn't look that up. Try again." }) }
	);
}

export const actions: Actions = {
	save: async (event) => {
		const form = await event.request.formData();
		const change = form.get('redraw');
		if (change !== null) return redraw(event, form, String(change));
		const { id } = event.params;
		const draft = draftFrom(form);
		const requestId = requestIdOf(form).requestId ?? crypto.randomUUID();
		return runAction(
			event,
			Effect.gen(function* () {
				const fresh = kinds.find((kind) => kind === id);
				const item = fresh ? null : yield* find(id);
				const kind = item?.kind ?? fresh ?? 'supplement';
				const kept = supplementOf(kind, draft, item?.started ?? null);
				if ('problem' in kept)
					return yield* new CoachValidationError({ message: kept.problem, fields: {} });
				const view = fresh
					? yield* addSupplement(requestId, kept)
					: yield* changeSupplement(id, Number(form.get('version')) || 0, kept);
				const added = view.items.at(-1);
				if (!fresh || !added || !form.has('take')) return { saved: kept.name, taken: null };
				// The same id on a retry, so it is logged once.
				const taken = yield* takeSupplement(added.id, { requestId, seen: 0 });
				return {
					saved: kept.name,
					taken: { id: taken.id, already: taken.already, text: takenText(taken) }
				};
			}),
			{
				redirectTo: () => list,
				failure: (problem) => ({
					draft,
					message:
						problem.status < 500 ? problem.message : "Couldn't save that. Try again in a moment."
				})
			}
		);
	},

	remove: (event) =>
		runAction(event, Effect.as(removeSupplement(event.params.id), { removed: event.params.id }), {
			redirectTo: ({ removed }) => `${list}?removed=${encodeURIComponent(removed)}`,
			redirectEnhanced: true,
			failure: () => ({ message: "Couldn't remove it. Try again." })
		})
};
