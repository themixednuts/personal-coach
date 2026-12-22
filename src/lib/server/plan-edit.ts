/**
 * Shared save path for the My plan sub-screens. Each screen posts only its own fields;
 * the rest of the plan comes from a fresh read, and the posted version guards the write.
 */
import type { Cookies, RequestEvent } from '@sveltejs/kit';
import { Effect } from 'effect';
import type { CoachError } from './effect/errors.js';
import { readForm } from './effect/form.js';
import type { CoachApi } from './effect/http.js';
import { runAction, type ActionProblem } from './effect/sveltekit.js';
import { readPlan, savePlan, type Location, type Plan } from './plan.js';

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
	apply: (current: Plan, form: FormData) => Plan,
	done = '/train/plan'
) {
	const program = Effect.gen(function* () {
		const form = yield* readForm(event.request);
		const current = yield* readPlan;
		const version = Number(form.get('version'));
		yield* savePlan({
			...apply(current, form),
			version: Number.isFinite(version) ? version : current.version
		});
		return { saved: true as const };
	});
	return runPlanAction(event, program, () => done);
}
