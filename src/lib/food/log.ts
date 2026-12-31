/** Logging food from any screen: what was eaten before, leftovers, and a new one, each with Undo. */
import type { ActionResult, SubmitFunction } from '$app/forms';
import { goto } from '$app/navigation';
import { once, postAction, problemText } from '#lib/ui/action.js';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { closeSheet } from '#lib/ui/sheet.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';

type Food = {
	name: string;
	calories: number | null;
	proteinG: number | null;
	carbsG: number | null;
	fatG: number | null;
	source: string;
};

/** Whether anything at all is known about what is in it. */
export const isUnknown = ({ calories, proteinG, carbsG, fatG }: Omit<Food, 'source'>) =>
	calories === null && proteinG === null && carbsG === null && fatG === null;

/** "340 kcal · 28 g protein", only what is known, and "about" for an estimate. */
export const shortFacts = ({ calories, proteinG, source }: Food) => {
	const facts = [
		calories === null ? null : `${calories.toLocaleString('en-US')} kcal`,
		proteinG === null ? null : `${proteinG} g protein`
	].filter(Boolean);
	return `${(calories || proteinG) && source === 'estimate' ? 'about ' : ''}${facts.join(' · ')}`;
};

/** The portion as a row shows it: a bare "1" says nothing. */
export const portionText = (portion: string) => (portion.trim() === '1' ? '' : portion);

const plain = (text: string) =>
	text
		.normalize('NFD')
		.replace(/\p{Diacritic}/gu, '')
		.toLowerCase();

/** Those whose name has every word that was typed, in any order. */
export function matching<T extends { name: string }>(foods: readonly T[], typed: string) {
	const words = plain(typed).split(/\s+/).filter(Boolean);
	return foods.filter((food) => words.every((word) => plain(food.name).includes(word)));
}

/** Says what was logged, with Undo, on the day it was saved for: another one after midnight. */
export function sayLogged(name: string, requestId: string, location: string) {
	const day = new URL(location, window.location.href).searchParams.get('day');
	showToast(`Logged ${name}.`, {
		label: 'Undo',
		run: async () => {
			const undone = await postAction(`/food?/remove&day=${day}`, { requestId });
			await refreshQuietly('all');
			showToast(undone.type === 'success' ? `Removed ${name}.` : "Couldn't undo. Try again.");
		}
	});
}

const settle = async (result: ActionResult, done: () => void) => {
	const good = result.type === 'redirect' || result.type === 'success';
	if (good) await closeSheet();
	const refreshed = await refreshQuietly('all');
	if (good) done();
	else showToast(problemText(result, refreshed, "Couldn't log it. Try again."));
};

/** One tap logs a food as it was the last time. */
export const loggingAgain = (name: string, logged?: () => void): SubmitFunction => {
	// The same tap sent twice is one food; the next tap is another.
	let requestId: string | null = null;
	return once(({ formData }) => {
		requestId ??= crypto.randomUUID();
		formData.set('requestId', requestId);
		return ({ result }) =>
			settle(result, () => {
				if (result.type === 'redirect') sayLogged(name, requestId!, result.location);
				requestId = null;
				logged?.();
			});
	});
};

/** One serving of leftovers: out of the kitchen, and in the diary when its nutrition is known. */
export const eatingLeftovers = (name: string, day: string): SubmitFunction => {
	let requestId: string | null = null;
	return once(({ formData }) => {
		requestId ??= crypto.randomUUID();
		formData.set('requestId', requestId);
		return ({ result }) =>
			settle(result, () => {
				const eaten = requestId!;
				requestId = null;
				if (result.type !== 'success') return;
				if (!result.data?.foodLogged)
					return showToast("One serving taken. Its nutrition isn't known.", {
						label: 'By hand',
						run: async () =>
							void (await goto(
								`/food?day=${day}&name=${encodeURIComponent(name)}&portion=1+serving#log-food`
							))
					});
				showToast(`Logged ${name}.`, {
					label: 'Undo',
					run: async () => {
						const undone = await postAction(`/food?/putBack&day=${day}`, {
							requestId: `leftover:${eaten}`
						});
						await refreshQuietly('all');
						showToast(undone.type === 'success' ? 'Put back.' : "Couldn't put it back. Try again.");
					}
				});
			});
	});
};
