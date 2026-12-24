import type { Attachment } from 'svelte/attachments';

/**
 * What is typed outlives a reload, in this tab only. It is written down as the page goes away and
 * read once, so nothing lies about after a save. Passwords, and whatever is inside `data-secret`,
 * are never written down.
 */
type Field = HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement;
type Kept = [form: string, name: string, nth: number, value: string];

const place = (key: string) => `coach:typing:${key}`;
const isChoice = (field: Field): field is HTMLInputElement =>
	field instanceof HTMLInputElement && (field.type === 'radio' || field.type === 'checkbox');
const untold = ['hidden', 'password', 'file', 'submit', 'button', 'reset', 'image'];

/** The fields of a form to fill in and send. A search or a form that saves itself has none. */
const fieldsOf = (form: HTMLFormElement) =>
	form.method !== 'post' || form.closest('[data-autosave], [data-secret]')
		? []
		: [...form.elements].filter(
				(field): field is Field =>
					(field instanceof HTMLInputElement ||
						field instanceof HTMLTextAreaElement ||
						field instanceof HTMLSelectElement) &&
					!!field.name &&
					!untold.includes(field.type) &&
					!field.closest('[data-secret]')
			);

const isTyped = (field: Field) =>
	field instanceof HTMLSelectElement
		? ![...field.options].every((option) => option.selected === option.defaultSelected) &&
			// Without a choice of its own a list starts on its first option.
			!(field.selectedIndex === 0 && ![...field.options].some((option) => option.defaultSelected))
		: isChoice(field)
			? field.checked !== field.defaultChecked
			: field.value !== field.defaultValue;

export const isFilledIn = (form: HTMLFormElement) => fieldsOf(form).some(isTyped);

const formsIn = (root: HTMLElement) =>
	root instanceof HTMLFormElement ? [root] : [...root.querySelectorAll('form')];
/** Every field with the same name in forms with the same action, in order. */
function* named(root: HTMLElement): Generator<[Field, form: string, nth: number]> {
	const seen = new Map<string, number>();
	for (const form of formsIn(root))
		for (const field of fieldsOf(form)) {
			const action = form.getAttribute('action') ?? '';
			const nth = seen.get(action + field.name) ?? 0;
			seen.set(action + field.name, nth + 1);
			yield [field, action, nth];
		}
}

export function writeDown(key: string, root: HTMLElement) {
	const kept: Kept[] = [];
	for (const [field, form, nth] of named(root))
		if (isTyped(field))
			kept.push([form, field.name, nth, isChoice(field) ? String(field.checked) : field.value]);
	if (kept.length) sessionStorage.setItem(place(key), JSON.stringify(kept));
	else forget(key);
}

export const forget = (key: string) => sessionStorage.removeItem(place(key));

/** Fills in what was written down, once. A fold that holds some of it opens. */
export function readBack(key: string, root: HTMLElement) {
	const kept: Kept[] = JSON.parse(sessionStorage.getItem(place(key)) ?? '[]');
	forget(key);
	if (!kept.length) return;
	for (const [field, form, nth] of named(root)) {
		const [, , , value] =
			kept.find(([of, name, n]) => of === form && name === field.name && n === nth) ?? [];
		if (value === undefined) continue;
		if (isChoice(field)) field.checked = value === 'true';
		else field.value = value;
		// Whatever follows the field hears of it, as if it were typed again.
		field.dispatchEvent(new Event('input', { bubbles: true }));
		if (isChoice(field) || field instanceof HTMLSelectElement)
			field.dispatchEvent(new Event('change', { bubbles: true }));
		field.closest('details')?.setAttribute('open', '');
	}
}

/** Runs as the page goes away, also when a phone drops it in the background, and when it is back. */
export function onLeaving(leave: () => void, back: () => void) {
	const seen = () => (document.visibilityState === 'hidden' ? leave() : back());
	addEventListener('pagehide', leave);
	document.addEventListener('visibilitychange', seen);
	return () => {
		removeEventListener('pagehide', leave);
		document.removeEventListener('visibilitychange', seen);
	};
}

/** For a form of the page itself: `{@attach keepTyping('cash')}`. A `Sheet` does it for its own. */
export const keepTyping =
	(key: string): Attachment<HTMLFormElement> =>
	(form) => {
		readBack(key, form);
		return onLeaving(
			() => writeDown(key, form),
			() => forget(key)
		);
	};
