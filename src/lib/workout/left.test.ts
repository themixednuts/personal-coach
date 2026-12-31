/** Today with a workout that is open, for unlike people: only one that was left offers its end. */
import { render } from 'svelte/server';
import { expect, test, vi } from 'vite-plus/test';
import TodayPage from '../../routes/+page.svelte';
import { endOf, standAt, type Clock } from './live.js';

type Active = Clock & { id: string; title: string; sets: number };
const shown = vi.hoisted(() => ({ live: {} as object }));
vi.mock('./going.svelte.js', () => ({ liveWorkout: () => shown.live }));
vi.mock('$app/state', () => ({ page: { url: new URL('http://localhost/') } }));

const at = (time: string, day = 30) => `2026-12-${day}T${time}:00.000-06:00`;
const pause = { at: at('15:58'), byItself: true, left: true, idleSec: 420 };
const active = (over: Partial<Active> = {}, live: object = {}): Active => ({
	id: 'w1',
	title: 'Lower body',
	startedAt: at('15:32'),
	pausedSec: 0,
	sets: 7,
	live: { pause, pausesAt: at('15:58'), rest: null, lastSetAt: at('15:51'), next: null, ...live },
	...over
});
const idea = {
	id: 'workout',
	area: 'fitness',
	title: 'Lower body',
	why: 'You started it and it is still open.',
	action: { label: 'Continue', href: '/train/workout?session=w1' }
};
const dinner = {
	id: 'dinner-1',
	source: 'food',
	kind: 'block',
	area: 'cooking',
	title: 'Lentil soup',
	start: 'Evening',
	minutes: null,
	reason: '',
	state: 'later',
	done: false,
	action: { label: 'Open recipe', href: '/food/recipes/1' }
};

function today(workout: Active | null, now = at('13:00', 31), blocks: object[] = []) {
	const ms = Date.parse(now);
	const stand = workout && standAt(workout, ms);
	shown.live = { workout, now: ms, stand, endedAt: endOf(workout, stand) };
	const data = {
		ask: null,
		due: [],
		glance: [],
		overdueSteps: 0,
		primary: { workout, careerStep: null },
		agenda: {
			clock: '13:00',
			blocks,
			beforeBed: [],
			failedSources: [],
			remaining: blocks.length,
			nextActionId: blocks.length ? 'dinner-1' : null,
			nextActionWhen: null,
			evening: null,
			ahead: null,
			ideas: workout ? [idea] : []
		}
	};
	const { body } = render(TodayPage, { props: { data, form: null, params: {} } as never });
	const text = body
		.replace(/<!--.*?-->|<style.*?<\/style>/gs, '')
		.replace(/<[^>]+>/g, ' ')
		.replace(/\s+/g, ' ');
	return { body, text };
}

test('one left the day before offers its real end first, then going on, without a script', () => {
	const { body, text } = today(active());
	expect(text).toMatch(/Still open, with 7 sets saved\. Finish as of Wed, Dec 30 · 15:51 Resume/);
	expect(text).not.toContain('Continue');
	expect(body).toMatch(/method="POST" action="\/train\/workout\?\/finish&(amp;)?session=w1"/);
	expect(body).toMatch(/method="POST" action="\/train\/workout\?\/clock&(amp;)?session=w1"/);
	expect(body).toContain('name="change" value="goOn"');
	expect(text.match(/Lower body/g)).toHaveLength(1);
});

test('one set, and one left earlier the same day', () => {
	const { text } = today(active({ sets: 1 }), at('19:30'));
	expect(text).toMatch(/with 1 set saved\. Finish as of 15:51 Resume/);
});

test('only warm-up sets are said as such', () => {
	expect(today(active({ sets: 0 })).text).toContain('with only warm-up sets saved.');
});

test('one without sets has no end to offer', () => {
	const { text } = today(active({ sets: 0 }, { lastSetAt: null }));
	expect(text).toContain('Continue');
	expect(text).not.toMatch(/Finish as of|saved/);
});

test('one resting mid-workout goes on', () => {
	const rest = { startedAt: at('15:51'), seconds: 90 };
	const { text } = today(active({}, { pause: null, rest }), at('15:52'));
	expect(text).toContain('Continue');
	expect(text).not.toContain('Finish as of');
});

test('one paused a moment ago goes on', () => {
	const { text } = today(active({}, { pause: { ...pause, left: false } }), at('16:10'));
	expect(text).toContain('Continue');
	expect(text).not.toContain('Finish as of');
});

test('one logged for an earlier day never had a clock', () => {
	expect(today(active({ live: null })).text).toMatch(/Continue/);
});

test('what is planned stays on top, with the one that was left under it', () => {
	const { text } = today(active(), at('13:00', 31), [dinner]);
	expect(text).toMatch(
		/Up next.*Lentil soup.*Lower body Still open, with 7 sets saved\. Finish as of/
	);
	expect(text).not.toContain('Continue');
});

test('nothing open says nothing about one', () => {
	expect(today(null).text).not.toMatch(/Finish as of|Continue|still open/i);
});
