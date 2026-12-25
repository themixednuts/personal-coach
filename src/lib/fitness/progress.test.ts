import { assert, it } from '@effect/vitest';
import { bestText, directionText, fromTo } from './progress.js';

const when = { loseFat: false, sessionsToTell: 3 };

it("writes a best set in the plan's unit", () => {
	assert.strictEqual(bestText({ loadLb: 35, amount: 8 }, false, 'lb'), '35 lb × 8');
	assert.strictEqual(bestText({ loadLb: null, amount: 12 }, false, 'lb'), '12');
	assert.strictEqual(bestText({ loadLb: null, amount: 30 }, true, 'lb'), '30 s');
	assert.strictEqual(bestText({ loadLb: -44, amount: 5 }, false, 'kg'), '−20 kg × 5');
});

it('names a weight again only when it changed', () => {
	const trend = (loadLb: number, amount: number) => ({
		exerciseId: 'goblet-squat',
		name: 'Goblet Squat',
		direction: 'up' as const,
		first: { loadLb: 35, amount: 8 },
		now: { loadLb, amount },
		days: 21,
		sessions: 6,
		hold: false
	});
	assert.strictEqual(fromTo(trend(35, 13), 'lb'), '35 lb × 8 → 13');
	assert.strictEqual(fromTo(trend(53, 6), 'lb'), '35 lb × 8 → 53 lb × 6');
});

it('says too early instead of guessing', () => {
	const said = directionText({ direction: 'tooEarly', sessions: 1, days: 0 }, when);
	assert.strictEqual(said, 'Too early to say: 1 of 3 sessions');
});

it('counts holding on as progress while losing fat', () => {
	const level = { direction: 'level' as const, sessions: 6, days: 21 };
	assert.strictEqual(directionText(level, when), 'Holding over 3 weeks');
	assert.match(directionText(level, { ...when, loseFat: true }), /progress while you lose fat/);
});
