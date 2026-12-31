/**
 * Shared save path for the My plan sub-screens. Each screen posts only its own fields;
 * the rest of the plan comes from a fresh read, and the posted version guards the write.
 */
import type { Cookies, RequestEvent } from '@sveltejs/kit';
import { Effect } from 'effect';
import { CoachValidationError, type CoachError } from './effect/errors.js';
import { unknownSizes } from '#lib/fitness/gear.js';
import { readForm } from './effect/form.js';
import type { CoachApi } from './effect/http.js';
import { runAction, type ActionProblem } from './effect/sveltekit.js';
import { locationPreset, readPlan, savePlan, type Location, type Plan } from './plan.js';

/**
 * Undo for a removed place. The plan is one document with no restore endpoint, so the removed
 * place waits in a short-lived httpOnly cookie until Undo puts it back where it was.
 */
const removedCookie = 'plan-removed-place';
const removedPath = '/train/plan/places';
type Removed = { index: number; location: Location };

export function rememberRemovedPlace(cookies: Cookies, url: URL, removed: Removed) {
	cookies.set(removedCookie, JSON.stringify(removed), {
		path: removedPath,
		httpOnly: true,
		sameSite: 'lax',
		secure: url.protocol === 'https:',
		maxAge: 600
	});
}

export function readRemovedPlace(cookies: Cookies): Removed | null {
	try {
		const value = JSON.parse(cookies.get(removedCookie) ?? 'null') as Removed | null;
		return value && typeof value.index === 'number' && value.location?.id ? value : null;
	} catch {
		return null;
	}
}

export function forgetRemovedPlace(cookies: Cookies) {
	cookies.delete(removedCookie, { path: removedPath });
}

export const pick = <T extends string>(
	value: FormDataEntryValue | null,
	allowed: readonly T[],
	fallback: T
) => (allowed.includes(value as T) ? (value as T) : fallback);

export const number = (value: FormDataEntryValue | null) =>
	value === null || value === '' ? null : Number(value);

export const placeKinds = ['commercialGym', 'homeGym', 'bodyweight', 'custom'] as const;

/** What a new place starts with. A gym's gear is known enough; anywhere else it is asked. */
export const startPlace = (kind: (typeof placeKinds)[number]) =>
	kind === 'commercialGym'
		? Effect.map(locationPreset(kind), ({ equipment }) => ({ name: 'Gym', equipment }))
		: Effect.succeed({
				name: { homeGym: 'Home', bodyweight: 'Anywhere', custom: 'New place' }[kind],
				equipment: [] as readonly string[]
			});

/** A place with its own id, the default when it is the first. */
export function newPlace(
	plan: Plan,
	starter: { name: string; equipment: readonly string[] }
): Location {
	const base =
		starter.name
			.toLowerCase()
			.replace(/[^a-z0-9]+/g, '-')
			.replace(/^-|-$/g, '') || 'place';
	let id = base;
	for (let n = 2; plan.locations.some((l) => l.id === id); n++) id = `${base}-${n}`;
	return {
		id,
		name: starter.name,
		isDefault: plan.locations.length === 0,
		equipment: starter.equipment,
		without: [],
		sizes: unknownSizes
	};
}

/** `fail()` data for a plan save: 409 says reload, 422 carries the server's field errors. */
export const planFailure = (problem: ActionProblem) => ({
	message:
		problem.status === 409
			? 'Plan changed elsewhere. Reload before saving.'
			: problem.status === 422 || problem.status === 410
				? problem.message
				: "Couldn't save your plan. Try again.",
	errors: problem.fields
});

/**
 * Runs a plan-editing program as a form action: plain posts go to `done` (PRG), enhanced posts
 * get the value back; failures use `planFailure`.
 */
export const runPlanAction = <A>(
	event: Pick<RequestEvent, 'fetch' | 'request'>,
	program: Effect.Effect<A, CoachError, CoachApi>,
	done: ((value: A) => string | null) | null,
	redirectEnhanced = false
) =>
	runAction(event, program, {
		redirectTo: done ?? undefined,
		redirectEnhanced,
		failure: planFailure
	});

/**
 * Applies one screen's fields to the current plan and saves it. Enhanced posts stay on the
 * screen (autosave); plain posts go back to `done`, like tapping Back after editing.
 */
export function saveSection(
	event: Pick<RequestEvent, 'fetch' | 'request'>,
	/** A string is why it can't be saved. */
	apply: (current: Plan, form: FormData) => Plan | string,
	/** Where a plain post goes; `before` is the plan as it was. */
	done: string | ((before: Plan) => Effect.Effect<string, CoachError, CoachApi>) = '/train/plan'
) {
	const program = Effect.gen(function* () {
		const form = yield* readForm(event.request);
		const current = yield* readPlan;
		const version = Number(form.get('version'));
		const next = apply(current, form);
		if (typeof next === 'string')
			return yield* new CoachValidationError({ message: next, fields: {} });
		yield* savePlan({
			...next,
			version: Number.isFinite(version) ? version : current.version
		});
		const to = typeof done === 'string' ? done : yield* done(current);
		return { saved: true as const, to };
	});
	return runPlanAction(event, program, ({ to }) => to);
}
