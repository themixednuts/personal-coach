import { assert, describe, it } from '@effect/vitest';
import { cookStepCue, cueText, templates, type CueId } from './templates.js';

/** A spoken string must be one template with its slots filled. */
const fromTemplate = (text: string) =>
	Object.values(templates).some((t) =>
		new RegExp(`^${t.replace(/[.*+?^$()|[\]\\]/g, '\\$&').replace(/\\?\{\w+\\?\}/g, '.+')}$`).test(
			text
		)
	);

describe('cue templates', () => {
	it('fill slots from data only; a missing slot says nothing', () => {
		assert.strictEqual(cueText('restDone', { n: 2, total: 3 }), 'Rest done. Set 2 of 3.');
		assert.strictEqual(
			cueText('nextExercise', { exercise: 'Pushups', sets: 3, dose: '10–15 reps' }),
			'Next: Pushups, 3 sets, 10–15 reps.'
		);
		assert.isNull(cueText('nextSet', { exercise: 'Pushups', n: 1, total: 3 }));
	});

	it('cook steps: the text (and cue), or the first sentence then "More on screen."', () => {
		assert.strictEqual(
			cookStepCue({ number: 2, text: 'Brown the chicken.', cue: 'Until golden.' }, 5),
			'Step 2 of 5. Brown the chicken. Until golden.'
		);
		const long = cookStepCue(
			{ number: 1, text: `Heat the oil. ${'Stir well and keep going. '.repeat(15)}`, cue: null },
			3
		);
		assert.strictEqual(long, 'Step 1 of 3. Heat the oil. More on screen.');
	});

	it('every cue the screens can produce is a template', () => {
		const samples: [CueId, Record<string, string | number>][] = [
			['restDone', { n: 1, total: 3 }],
			['nextSet', { exercise: 'Goblet Squat', n: 2, total: 3, dose: '8–12 reps' }],
			['nextExercise', { exercise: 'Plank', sets: 3, dose: '30–45 s' }],
			['cookTimerStart', { name: 'Simmer', time: '12 min' }],
			['cookTimerDone', { name: 'Simmer' }]
		];
		for (const [id, slots] of samples) assert.isTrue(fromTemplate(cueText(id, slots)!), id);
		assert.isTrue(fromTemplate(cookStepCue({ number: 1, text: 'Boil water.', cue: null }, 2)!));
	});
});

describe('speaker', () => {
	it('uses on-device voices only, is off by default, and drops stale cues', async () => {
		const spoken: string[] = [];
		const store = new Map<string, string>();
		const voices = [
			{ name: 'Network', lang: 'en-US', localService: false },
			{ name: 'Local', lang: 'en-US', localService: true }
		];
		Object.defineProperty(globalThis, 'navigator', {
			value: { language: 'en-US' },
			configurable: true
		});
		Object.assign(globalThis, {
			window: globalThis,
			document: Object.assign(new EventTarget(), { visibilityState: 'visible' }),
			localStorage: {
				getItem: (k: string) => store.get(k) ?? null,
				setItem: (k: string, v: string) => store.set(k, v)
			},
			SpeechSynthesisUtterance: class {
				voice: unknown = null;
				lang = '';
				constructor(public text: string) {}
			},
			speechSynthesis: {
				getVoices: () => voices,
				addEventListener: () => {},
				removeEventListener: () => {},
				cancel: () => {},
				speak: (u: { text: string; voice: { name: string } }) =>
					spoken.push(`${u.voice.name}: ${u.text}`)
			}
		});
		const { cues, say, setUpCues, toggleCues } = await import('./speaker.svelte.js');
		setUpCues();
		assert.isFalse(cues.on);
		say('restDone', 'Rest done. Set 1 of 3.');
		assert.lengthOf(spoken, 0);
		toggleCues();
		say('restDone', 'Rest done. Set 1 of 3.');
		say('restDone', 'Rest done. Set 2 of 3.', Date.now() - 6000);
		assert.deepStrictEqual(spoken, ['Local: Rest done. Set 1 of 3.']);
		assert.strictEqual(store.get('coach-cues'), 'on');
	});
});
