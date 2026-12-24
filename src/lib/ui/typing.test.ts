import { beforeEach, expect, test, vi } from 'vite-plus/test';
import { isFilledIn, readBack, writeDown } from './typing.js';

/** Just enough of a form for what this module asks of one. */
class Field {
	name = '';
	type = 'text';
	value = '';
	defaultValue = '';
	checked = false;
	defaultChecked = false;
	secret = false;
	heard: string[] = [];
	constructor(given: Partial<Field>) {
		Object.assign(this, given);
	}
	closest(selector: string) {
		return this.secret && selector.includes('data-secret') ? this : null;
	}
	dispatchEvent(event: Event) {
		return !!this.heard.push(event.type);
	}
}
class Form {
	method = 'post';
	own = false;
	constructor(readonly elements: Field[]) {}
	getAttribute() {
		return '?/save';
	}
	closest() {
		return this.own ? this : null;
	}
}
const form = (...fields: Partial<Field>[]) => new Form(fields.map((f) => new Field(f)));
const el = (it: Form) => it as unknown as HTMLFormElement;
let stored: Map<string, string>;

beforeEach(() => {
	stored = new Map();
	vi.stubGlobal('HTMLInputElement', Field);
	vi.stubGlobal('HTMLTextAreaElement', class {});
	vi.stubGlobal('HTMLSelectElement', class {});
	vi.stubGlobal('HTMLFormElement', Form);
	vi.stubGlobal('sessionStorage', {
		getItem: (key: string) => stored.get(key) ?? null,
		setItem: (key: string, value: string) => stored.set(key, value),
		removeItem: (key: string) => stored.delete(key)
	});
});

test('what was typed comes back once, and whatever follows the field hears of it', () => {
	const due = { name: 'dueOn', defaultValue: '2026-12-24' };
	writeDown('a', el(form({ name: 'company', value: 'Acme' }, { ...due, value: '2026-12-24' })));
	const after = form(
		{ name: 'company' },
		{ ...due, defaultValue: '2026-12-25', value: '2026-12-25' }
	);
	readBack('a', el(after));
	expect(after.elements.map((f) => f.value)).toEqual(['Acme', '2026-12-25']);
	expect(after.elements[0].heard).toEqual(['input']);
	expect(stored.size).toBe(0);
});

test('fields with one name keep their places, choices too', () => {
	const line = (value: string) => ({ name: 'memo', value });
	const place = { name: 'place', type: 'radio' };
	writeDown(
		'b',
		el(
			form(
				line(''),
				line('second'),
				{ ...place, checked: false, defaultChecked: true },
				{ ...place, checked: true }
			)
		)
	);
	const after = form(line(''), line(''), { ...place, checked: true, defaultChecked: true }, place);
	readBack('b', el(after));
	expect(after.elements.map((f) => [f.value, f.checked])).toEqual([
		['', false],
		['second', false],
		['', false],
		['', true]
	]);
});

test('secrets, searches and forms that save themselves are never written down', () => {
	writeDown('c', el(form({ name: 'pin', type: 'password', value: '1234' })));
	writeDown('d', el(form({ name: 'code', value: 'ABCD', secret: true })));
	writeDown('e', el(Object.assign(form({ name: 'q', value: 'soup' }), { method: 'get' })));
	writeDown('f', el(Object.assign(form({ name: 'reps', value: '8' }), { own: true })));
	expect(stored.size).toBe(0);
});

test('a form as it was given is not filled in, and leaves nothing behind', () => {
	const untouched = el(form({ name: 'dueOn', value: '2026-12-24', defaultValue: '2026-12-24' }));
	expect(isFilledIn(untouched)).toBe(false);
	stored.set('coach:typing:g', '[]');
	writeDown('g', untouched);
	expect(stored.size).toBe(0);
});
