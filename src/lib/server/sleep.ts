/** When the owner usually sleeps (`/v1/usual-sleep`), and the one question about it. */
import { Effect } from 'effect';
import { UsualSleep } from './contracts/sleep.js';
import { whenAvailable } from './effect/errors.js';
import { get, send } from './effect/http.js';
import { readSetup } from './setup.js';

const path = '/v1/usual-sleep';
export const readSleep = get(path, UsualSleep);

/** The owner's own times. Null: nothing goes by their sleep. */
export const saveSleep = (hours: { asleep: string; awake: string } | null) =>
	send('PUT', path, hours ?? { asleep: null, awake: null }, UsualSleep);

/** Back to what Apple Health says. */
export const forgetSleep = send('DELETE', path, undefined, UsualSleep);

/** "00:50": someone who is up then may still be in the evening before. */
export const isLate = (time: string) => time < '05:00';

/**
 * Asked where the answer matters: while it is late (or something was logged late), Apple Health has
 * no sleep, and it was never answered or refused.
 */
export const askSleep = (from: '/' | '/food', late: boolean) =>
	late
		? Effect.map(whenAvailable(readSetup), (setup) =>
				setup?.questions.some((q) => q.id === 'sleep' && q.state === 'open')
					? {
							title: 'When do you usually sleep?',
							body: "Then what you eat or train after midnight counts for the evening you're still in, too.",
							answer: { label: 'Answer', href: `/more/setup/sleep?from=${from}` },
							dismiss: { label: "Don't ask", action: `/more/setup/sleep?/never&from=${from}` }
						}
					: null
			)
		: Effect.succeed(null);
