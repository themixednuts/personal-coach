import type { Attachment } from 'svelte/attachments';

const place = (key: string) => `coach:typing:${key}`;

/** The form was sent, or something else fills it in now. */
export const forgetTyping = (key: string) => sessionStorage.removeItem(place(key));

/**
 * Keeps what is typed in a form over a reload, in this tab only: `{@attach keepTyping('weigh')}`.
 * Resetting the form forgets it. A form folded away in `<details>` unfolds when it holds something.
 */
export const keepTyping =
	(key: string): Attachment<HTMLFormElement> =>
	(form) => {
		const fields = () =>
			[...form.elements].filter(
				(field): field is HTMLInputElement | HTMLTextAreaElement =>
					(field instanceof HTMLInputElement && field.type !== 'hidden') ||
					field instanceof HTMLTextAreaElement
			);
		const choice = (field: Element): field is HTMLInputElement =>
			field instanceof HTMLInputElement && (field.type === 'radio' || field.type === 'checkbox');

		const kept = new Map<string, string>(JSON.parse(sessionStorage.getItem(place(key)) ?? '[]'));
		for (const field of kept.size ? fields() : []) {
			const value = kept.get(field.name);
			if (choice(field)) field.checked = value === field.value;
			else if (value !== undefined) field.value = value;
		}
		if (kept.size) form.closest('details')?.setAttribute('open', '');

		const keep = () =>
			sessionStorage.setItem(
				place(key),
				JSON.stringify(
					fields()
						.filter((field) => field.name && (!choice(field) || field.checked))
						.map((field) => [field.name, field.value])
				)
			);
		const forget = () => forgetTyping(key);
		form.addEventListener('input', keep);
		form.addEventListener('reset', forget);
		return () => {
			form.removeEventListener('input', keep);
			form.removeEventListener('reset', forget);
		};
	};
