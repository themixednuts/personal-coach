/** The owner's usual sleep in words. */
import type { UsualSleep } from './server/contracts/sleep.js';

type Range = NonNullable<UsualSleep['learned']>['asleep'];

const range = ({ early, middle, late, steady }: Range) =>
	steady === 'time' ? middle : steady === 'range' ? `${early} to ${late}` : 'at no usual time';

/** "Asleep 02:30 to 04:00, up 11:00". */
export function learnedText({ asleep, awake }: NonNullable<UsualSleep['learned']>) {
	if (asleep.steady === 'varies' && awake.steady === 'varies') return 'Varies';
	return `Asleep ${range(asleep)}, up ${range(awake)}`;
}

export const nightsText = (nights: number) => `${nights} ${nights === 1 ? 'night' : 'nights'}`;

/** One line for "Your setup". Null: nothing is known, so the question's own state says it. */
export function sleepText({ source, asleep, awake, learned, nights }: UsualSleep) {
	if (source === 'off') return 'Not used';
	if (source === 'owner') return `Asleep ${asleep}, up ${awake}`;
	if (learned) return `${learnedText(learned)}, from Apple Health`;
	return nights ? `${nightsText(nights)} from Apple Health so far` : null;
}
