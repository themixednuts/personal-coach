import { expect, it } from 'vite-plus/test';
import { nextText, pauseReason, standAt, timer } from './live.js';

const at = (time: string) => `2026-12-30T${time}.000-06:00`;
const clock = (over: object) => ({
	startedAt: at('15:30:00'),
	pausedSec: 0,
	live: { pause: null, pausesAt: at('15:57:00'), rest: null, lastSetAt: null, next: null, ...over }
});
const now = (time: string) => Date.parse(at(time));

it('a rest counts on past the suggested length', () => {
	const resting = clock({ rest: { startedAt: at('15:51:00'), seconds: 60 } });
	expect(standAt(resting, now('15:51:30')).rest).toMatchObject({ passed: 30, seconds: 60 });
	expect(standAt(resting, now('15:55:00')).rest).toMatchObject({ passed: 240 });
	// The device's clock is a little behind the server's.
	expect(standAt(resting, now('15:50:58')).rest).toMatchObject({ passed: 0 });
});

it('time stops when it pauses, also when that comes while the page is open', () => {
	const running = clock({ rest: { startedAt: at('15:51:00'), seconds: 60 } });
	const idle = standAt(running, now('17:00:00'));
	expect(idle).toMatchObject({ elapsed: 27 * 60, rest: null, pause: { at: at('15:57:00') } });
	const byHand = clock({
		pause: { at: at('15:40:00'), byItself: false, left: false, idleSec: null }
	});
	expect(standAt({ ...byHand, pausedSec: 120 }, now('15:50:00')).elapsed).toBe(8 * 60);
});

it('says why and what is next', () => {
	const pause = { at: '', left: false };
	expect(pauseReason({ ...pause, byItself: true, idleSec: 420 })).toMatch(/for 7 minutes/);
	expect(pauseReason({ ...pause, byItself: false, idleSec: null })).toBe('You paused it.');
	const next = { names: ['Row', 'Press'], superset: true, round: 2, rounds: 3 };
	expect(nextText(next)).toBe('Round 2 of 3');
	expect(nextText({ ...next, superset: false })).toBe('Row, set 2 of 3');
	expect([timer(65), timer(3729)]).toEqual(['1:05', '1:02:09']);
});
