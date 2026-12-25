import { assert, describe, it } from '@effect/vitest';
import type { Question } from '#lib/server/setup.js';
import { readSizes, sizesEffect, sizesSummary, typedWeights, unknownSizes } from './gear.js';
import { weightPace } from './pace.js';
import { askNow, isOpen, nextOpen, screens, stepHref } from './setup.js';

const question = (
	id: string,
	topic: Question['topic'],
	state: Question['state'] = 'open',
	more: Partial<Question> = {}
): Question => ({ id, topic, place: null, gear: null, state, ...more });
const at = (id: string, topic: 'gear' | 'sizes', gear: string | null, state: Question['state']) =>
	question(id, topic, state, { place: 'home', gear });

const form = (fields: [string, string][]) => {
	const data = new FormData();
	for (const [name, value] of fields) data.append(name, value);
	return data;
};

describe('the order of setup', () => {
	const asked = [
		question('place', 'place', 'answered'),
		at('gear@home', 'gear', null, 'answered'),
		at('kettlebell@home', 'sizes', 'kettlebell', 'open'),
		question('goal', 'goal'),
		question('loseFat', 'loseFat'),
		question('pullUps', 'pullUps', 'answered'),
		question('pushUps', 'pushUps'),
		question('limits', 'limits', 'skipped'),
		question('avoidFoods', 'avoidFoods')
	];
	const all = screens(asked);

	it('asks what belongs together on one screen, and food where food is', () => {
		assert.deepStrictEqual(
			all.map((s) => [s.step, s.questions.length]),
			[
				['place', 1],
				['gear', 2],
				['goal', 2],
				['ability', 2],
				['limits', 1]
			]
		);
		assert.deepStrictEqual(
			all.filter(isOpen).map((s) => s.step),
			['gear', 'goal', 'ability']
		);
	});

	it('goes on from here, then back to what was passed', () => {
		assert.strictEqual(nextOpen(all, { step: 'goal', place: null })?.step, 'ability');
		assert.strictEqual(nextOpen(all, { step: 'ability', place: null })?.step, 'gear');
		assert.strictEqual(nextOpen(all)?.step, 'gear');
		assert.isUndefined(nextOpen(screens([question('goal', 'goal', 'skipped')])));
		assert.strictEqual(
			stepHref({ step: 'gear', place: 'home' }, 'setup'),
			'/train/setup/gear?place=home&from=setup'
		);
	});

	it("asks for the weights today's workout uses first, and never what was dismissed", () => {
		const skipped = [at('kettlebell@home', 'sizes', 'kettlebell', 'skipped')];
		assert.strictEqual(
			askNow(skipped, 'home', new Set(['kettlebell']))?.title,
			'How heavy are your kettlebells?'
		);
		assert.isNull(askNow(skipped, 'home', new Set(['bands'])));
		assert.isNull(askNow(skipped, 'gym', new Set(['kettlebell'])));
		assert.isNull(
			askNow(
				[at('kettlebell@home', 'sizes', 'kettlebell', 'dismissed')],
				'home',
				new Set(['kettlebell'])
			)
		);
		const noGear = [at('gear@home', 'gear', null, 'skipped')];
		assert.strictEqual(askNow(noGear, 'home', new Set())?.title, 'What gear do you have?');
		assert.isNull(askNow(noGear, 'gym', new Set()));
		const left = askNow(asked, 'home', new Set());
		assert.strictEqual(left?.title, '3 questions for your plan');
		assert.match(
			left?.dismiss.action ?? '',
			/^\/train\/setup\/gear\?\/never&place=home&from=train&all=1$/
		);
	});
});

describe('the gear form', () => {
	it('reads tapped sizes with their counts, and typed ones in the chosen unit', () => {
		const sizes = readSizes(
			form([
				['equipment', 'kettlebell'],
				['equipment', 'dumbbells'],
				['unit:kettlebell', 'kg'],
				['size:kettlebell', '35 lb'],
				['count:kettlebell:35 lb', '1'],
				['count:kettlebell:53 lb', '1'],
				['own:kettlebell', '28, 22.5'],
				['size:dumbbells', '20 lb'],
				['count:dumbbells:20 lb', '']
			]),
			unknownSizes
		);
		assert.deepStrictEqual(sizes?.kettlebells, [
			{ weight: 35, unit: 'lb', count: 1 },
			{ weight: 28, unit: 'kg', count: 1 },
			{ weight: 22.5, unit: 'kg', count: 1 }
		]);
		assert.deepStrictEqual(sizes?.dumbbells, [{ weight: 20, unit: 'lb', count: null }]);
	});

	it('drops the weights of gear that is gone, and refuses words', () => {
		const saved = { ...unknownSizes, kettlebells: [{ weight: 35, unit: 'lb' as const, count: 2 }] };
		assert.deepStrictEqual(readSizes(form([['size:kettlebell', '35 lb']]), saved), unknownSizes);
		assert.isNull(
			readSizes(
				form([
					['equipment', 'kettlebell'],
					['own:kettlebell', 'heavy']
				]),
				saved
			)
		);
		assert.isNull(typedWeights('12 stone'));
	});

	it('keeps adjustable handles only with a heaviest weight', () => {
		const fields: [string, string][] = [
			['equipment', 'dumbbells'],
			['range', 'on'],
			['range:min', '5'],
			['range:step', '2.5'],
			['range:count', '2']
		];
		assert.isNull(readSizes(form(fields), unknownSizes)?.dumbbellRange);
		assert.deepStrictEqual(
			readSizes(form([...fields, ['range:max', '50']]), unknownSizes)?.dumbbellRange,
			{
				min: 5,
				max: 50,
				step: 2.5,
				unit: 'lb',
				adjustable: true,
				count: 2
			}
		);
	});

	it('says what the weights do to the plan', () => {
		const bells = (...pieces: [number, number | null][]) => ({
			...unknownSizes,
			kettlebells: pieces.map(([weight, count]) => ({ weight, unit: 'lb' as const, count }))
		});
		assert.strictEqual(
			sizesEffect('kettlebell', bells([35, 1], [53, 1])),
			"Those are big jumps, so you'll add reps before you go up. No two alike, so moves that need a pair stay out."
		);
		assert.strictEqual(
			sizesEffect('kettlebell', bells([35, 2])),
			"With one weight, you'll progress by reps, then by harder moves and slower reps."
		);
		assert.strictEqual(sizesEffect('kettlebell', bells([50, 2], [55, 2])), '');
		assert.match(sizesEffect('kettlebell', bells()), /learns from the weights you log/);
		assert.strictEqual(sizesSummary('kettlebell', bells([35, 2], [53, null])), '2 x 35 lb, 53 lb');
		assert.isNull(sizesSummary('kettlebell', bells()));
	});
});

describe('the pace to a target weight', () => {
	const today = '2026-12-24';
	it('is said against the steady one, and never guessed', () => {
		assert.isNull(weightPace({ now: null, target: 170, by: '2027-01-24', today }));
		assert.isNull(weightPace({ now: 180, target: null, by: null, today }));
		const steady = weightPace({ now: 180, target: 170, by: '2027-03-04', today });
		assert.deepStrictEqual(steady, { text: '10 lb to go, about 1 lb a week.', fast: false });
		const fast = weightPace({ now: 200, target: 170, by: '2027-01-21', today });
		assert.isTrue(fast?.fast);
		assert.match(fast?.text ?? '', /about 7\.5 lb a week\. That's faster .* around Apr 8, 2027\.$/);
		assert.match(
			weightPace({ now: 170, target: 175, by: null, today })?.text ?? '',
			/already there/
		);
	});
});
