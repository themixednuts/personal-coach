/**
 * The widget's script on a stand-in for Scriptable (`scriptable.ts`), with the answers recorded from
 * coach-server: what each size says, and what becomes of the key.
 */
import { describe, expect, it } from 'vite-plus/test';
import going from '../../../crates/coach-server/tests/fixtures/contracts/glance-going.json';
import left from '../../../crates/coach-server/tests/fixtures/contracts/glance-left.json';
import paused from '../../../crates/coach-server/tests/fixtures/contracts/glance-paused.json';
import next from '../../../crates/coach-server/tests/fixtures/contracts/glance.json';
import { scriptFile } from '#lib/server/widget.js';
import installed from './installed.js?raw';
import { Phone, type Answer } from './scriptable.js';

const key = 'pretend-widget-key';
const origin = 'https://coach.example.ts.net';
const file = JSON.parse(scriptFile(origin, key)) as { name: string; script: string };
const families = ['small', 'medium', 'large', 'extraLarge', 'extraLargePortrait'];
const accessories = ['accessoryInline', 'accessoryRectangular', 'accessoryCircular'];
const empty = { version: 1, at: next.at, day: next.day, workout: null, food: null, ahead: [] };

/** The time on the phone when it asks. The recorded answers are from a Thursday, 14:05 in Chicago. */
const asked = '2031-03-13T14:05:30-05:00';
const answers = (body: unknown): Answer => ({ status: 200, body: JSON.stringify(body) });
const phone = (body: unknown) => new Phone(file.script, () => answers(body));
const says = async (body: unknown, family: string, at = asked) =>
	(await phone(body).run(family, at)).text.join(' | ');

/** The recorded times are Chicago's, and this machine may be anywhere. */
const local = (iso: string) => {
	const at = new Date(iso);
	return `${String(at.getHours()).padStart(2, '0')}:${String(at.getMinutes()).padStart(2, '0')}`;
};

describe('the file for Scriptable', () => {
	it('has the address and the key once each, and no slot left', () => {
		expect(file.name).toBe('Coach');
		expect(file.script.split(key)).toHaveLength(2);
		expect(file.script.split(origin)).toHaveLength(2);
		expect(file.script).not.toMatch(/__[A-Z]+__/);
	});
});

describe('the key', () => {
	it('moves to the Keychain and out of the script the first time', async () => {
		const iphone = phone(next);
		await iphone.run('small', asked);
		expect([...iphone.keychain.values()]).toEqual([key]);
		expect(iphone.files.get(iphone.script)).not.toContain(key);
		await iphone.run('medium', asked);
		expect(iphone.asked).toEqual([
			{
				url: `${origin}/v1/glance`,
				headers: { Authorization: `Bearer ${key}`, Accept: 'application/json' }
			},
			{
				url: `${origin}/v1/glance`,
				headers: { Authorization: `Bearer ${key}`, Accept: 'application/json' }
			}
		]);
		expect([...iphone.files.values()].join()).not.toContain(key);
	});

	it('is forgotten with everything it read once Coach refuses it', async () => {
		const iphone = phone(next);
		await iphone.run('large', asked);
		iphone.answer = () => ({ status: 401, body: '{}' });
		expect((await iphone.run('large', asked)).text[0]).toBe('Not connected');
		expect(iphone.keychain.size).toBe(0);
		expect([...iphone.files.keys()]).toEqual([iphone.script]);
		// It doesn't go on asking without one.
		const before = iphone.asked.length;
		await iphone.run('large', asked);
		expect(iphone.asked).toHaveLength(before);
	});
});

describe('what it shows', () => {
	it('every size draws every answer, with its time, and asks again later', async () => {
		for (const body of [next, going, paused, left, empty])
			for (const family of [...families, ...accessories]) {
				const { text, refresh, url } = await phone(body).run(family, asked);
				expect(text.join(' '), family).toContain(`as of ${local(body.at)}`);
				expect(refresh!.getTime() - Date.parse(asked)).toBe(15 * 60_000);
				expect(url).toBe(`${origin}${body.workout ? body.workout.path : '/'}`);
			}
	});

	it('says how the workout stands, and never a running time', async () => {
		expect(await says(going, 'small')).toContain(
			`Workout open | Full body | since ${local(going.workout.since)}`
		);
		expect(await says(paused, 'small')).toContain('Workout paused | Full body');
		expect(await says(left, 'medium')).toContain('Not finished yet | Full body | since Wed');
		expect(await says(next, 'medium')).toContain(
			'Next workout | Full body | Tomorrow · 43 min | Example Gym'
		);
		expect(await says(paused, 'accessoryCircular')).toMatch(/^\d\d:\d\d \| as of/);
		expect(await says(paused, 'accessoryInline')).toMatch(/^Paused at \d\d:\d\d, as of/);
	});

	it('protein and energy stand against their ranges, and say when something is missing', async () => {
		const large = await says(next, 'large');
		expect(large).toContain('Protein | at least about 42 | of 140–185 g');
		expect(large).toContain('Energy | about 820 | of 1,750–2,650 kcal');
		const nothing = { ...next, food: { ...next.food, logged: 0 } };
		expect(await says(nothing, 'large')).toContain('Protein | Nothing logged | of 140–185 g');
		const unset = { eaten: 0, unit: 'g', unknown: 0, range: null };
		const neither = { ...next, food: { logged: 0, protein: unset, energy: null } };
		for (const family of families)
			expect(await says(neither, family), family).not.toMatch(/Protein|null/);
		const own = { eaten: 90, unit: 'g', unknown: 0, range: { low: 120, high: 120 } };
		const target = { ...next, food: { logged: 1, protein: own, energy: null } };
		expect(await says(target, 'small')).toContain('Protein | 90 of 120 g');
		expect(await says(target, 'large')).not.toContain('Energy');
	});

	it('says about in every size when some of it is only an estimate', async () => {
		const amount = (eaten: number, unit: string, unknown = 0) => ({
			eaten,
			unit,
			unknown,
			range: { low: 2000, high: 2000 }
		});
		const day = { ...next, workout: null, ahead: [] };
		const estimated = { protein: amount(42, 'g'), energy: amount(1316, 'kcal') };
		const food = { logged: 2, protein: null, energy: null, estimated };
		for (const family of [...families, ...accessories]) {
			const said = await says({ ...day, food }, family);
			expect(said, family).toMatch(/(about |~)42\b/);
			expect(said, family).not.toMatch(/(?<!about |~)(\b42|1,316)\b/);
		}
		expect(await says({ ...day, food }, 'large')).toContain('Energy | about 1,316 | of 2,000 kcal');
		const gaps = { ...food, estimated: { ...estimated, protein: amount(42, 'g', 1) } };
		expect(await says({ ...day, food: gaps }, 'large')).toContain('at least about 42');
	});

	it('makes nothing up when there is nothing', async () => {
		for (const family of families)
			expect(await says(empty, family)).toBe(`Workout | None planned | as of ${local(empty.at)}`);
		expect(await says(empty, 'accessoryRectangular')).toBe(
			`No workout planned | as of ${local(empty.at)}`
		);
	});

	it('says which one is dinner and which is a bill', async () => {
		expect(next.ahead.map(({ kind }) => kind)).toContain('dinner');
		expect(await says(next, 'large')).toContain('Dinner | Eating out');
		const bill = { title: 'Example Power', kind: 'bill', at: null, minutes: null, path: '/' };
		const only = { ...next, food: null, ahead: [bill] };
		expect(await says(only, 'medium')).toContain('Today | Bill | Example Power');
		expect(await says(only, 'small')).toContain('Bill Example Power');
		expect(await says(only, 'accessoryRectangular')).toContain('Bill Example Power');
	});

	it('leaves out what is over by the time it is drawn', async () => {
		const ahead = [
			{ title: 'Pretend class', kind: null, at: '15:00', minutes: 30, path: '/' },
			{ title: 'Pretend call', kind: null, at: '15:10', minutes: null, path: '/' }
		];
		const later = new Date(asked);
		later.setHours(15, 20);
		const both = await says({ ...next, ahead }, 'large', later.toISOString());
		expect(both).toContain('Pretend class');
		later.setHours(15, 31);
		const one = await says({ ...next, ahead }, 'large', later.toISOString());
		expect(one).not.toContain('Pretend class');
		expect(one).toContain('Pretend call');
	});
});

describe('while Coach is away', () => {
	it('keeps what it had with its time, and drops what was only about that day', async () => {
		const iphone = phone(next);
		await iphone.run('large', asked);
		iphone.answer = () => 'unreachable';
		const evening = (await iphone.run('large', '2031-03-13T18:00:00-05:00')).text.join(' | ');
		expect(evening).toContain('at least about 42');
		expect(evening).toContain(`as of ${local(next.at)}`);
		const tomorrow = (await iphone.run('large', '2031-03-14T14:00:00-05:00')).text.join(' | ');
		expect(tomorrow).toContain('Next workout | Full body | Today');
		expect(tomorrow).not.toMatch(/Protein|Energy|Call the studio/);
		expect(tomorrow).toContain(`as of Thu ${local(next.at)}`);
		// The day it was planned for is over, and what became of it isn't known.
		const later = (await iphone.run('large', '2031-03-16T14:00:00-05:00')).text.join(' | ');
		expect(later).not.toContain('Full body');
	});

	it('keeps it when Coach answers with an error too', async () => {
		const iphone = phone(next);
		await iphone.run('small', asked);
		iphone.answer = () => ({ status: 503, body: "Couldn't read everything." });
		expect((await iphone.run('small', asked)).text).toContain('Full body');
	});

	it('says what to check when it never read anything', async () => {
		const iphone = new Phone(file.script, () => 'unreachable');
		const { text, url } = await iphone.run('medium', asked);
		expect(text.join(' ')).toBe(
			"Coach didn't answer Check that your PC and Tailscale are on. It tries again by itself."
		);
		expect(url).toBe(`${origin}/more/widget`);
		// The key waits for the next try.
		expect(iphone.keychain.size).toBe(1);
	});

	it('asks for a new script when the answer is from a newer Coach', async () => {
		expect(await says({ ...next, version: 2 }, 'small')).toContain('Coach was updated');
	});
});

/**
 * An installed script stays on the phone until its owner sends it again. `installed.js` is the first
 * one that was handed out, as it was.
 */
describe('a script that was installed before estimates', () => {
	const older = installed.replace('__ADDRESS__', origin).replace('__KEY__', key);
	const reads = async (body: unknown, family: string) => {
		const { text } = await new Phone(older, () => answers(body)).run(family, asked);
		return text.join(' | ');
	};
	const amount = (eaten: number, unit: string, unknown = 0) => ({
		eaten,
		unit,
		unknown,
		range: { low: 2000, high: 2000 }
	});

	it('still draws every answer in every size', async () => {
		for (const body of [next, going, paused, left, empty])
			for (const family of [...families, ...accessories]) {
				const said = await reads(body, family);
				expect(said, family).toContain(`as of ${local(body.at)}`);
				expect(said, family).not.toMatch(/updated|undefined|null|NaN/);
			}
	});

	it('shows less on a day with estimates, and never one as if it were measured', async () => {
		const estimated = { protein: amount(42, 'g'), energy: amount(1316, 'kcal', 1) };
		const day = { ...next, workout: null, ahead: [] };
		for (const family of [...families, ...accessories]) {
			const all = { logged: 2, protein: null, energy: null, estimated };
			const none = await reads({ ...day, food: all }, family);
			expect(none, family).toContain(`as of ${local(next.at)}`);
			expect(none, family).not.toMatch(/42|1,?316|updated|undefined|null|NaN/);
			// Protein from labels and only the calories estimated: the measured one stays.
			const some = { ...all, protein: amount(77, 'g'), estimated: { ...estimated, protein: null } };
			const said = await reads({ ...day, food: some }, family);
			if (family !== 'accessoryInline') expect(said, family).toContain('77');
			expect(said, family).not.toMatch(/1,?316/);
		}
	});
});

it('opened in Scriptable it shows the medium widget', async () => {
	const iphone = phone(next);
	await iphone.run(null, asked);
	expect(iphone.presented).toBe(true);
});
