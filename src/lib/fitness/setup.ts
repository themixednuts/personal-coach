/**
 * Setup for Train, one question per screen (`/train/setup/<step>`). Every answer is saved when it
 * is given, so the server knows what is left: a reload or another device goes on from there.
 */
import type { Question } from '#lib/server/setup.js';
import { placeEquipmentLabel } from './labels.js';

export const steps = [
	'place',
	'gear',
	'goal',
	'days',
	'length',
	'experience',
	'ability',
	'limits'
] as const;
export type Step = (typeof steps)[number];

export const isStep = (value: string): value is Step => steps.some((step) => step === value);

/** Page titles, so the route announcer says where the person is. */
export const stepTitle: Record<Step, string> = {
	place: 'Place',
	gear: 'Gear',
	goal: 'Goal',
	days: 'Days',
	length: 'Session length',
	experience: 'Experience',
	ability: 'Strength now',
	limits: 'Limits'
};

const stepOf: Partial<Record<Question['topic'], Step>> = {
	place: 'place',
	gear: 'gear',
	sizes: 'gear',
	goal: 'goal',
	loseFat: 'goal',
	days: 'days',
	length: 'length',
	experience: 'experience',
	pullUps: 'ability',
	pushUps: 'ability',
	limits: 'limits'
};

/** One screen of setup, and the questions it answers. */
export type SetupScreen = { step: Step; place: string | null; questions: Question[] };

/** The screens that apply, in the order they are asked. Gear has one for each place. */
export function screens(questions: readonly Question[]): SetupScreen[] {
	const found = new Map<string, SetupScreen>();
	for (const question of questions) {
		const step = stepOf[question.topic];
		if (!step) continue;
		const key = `${step}@${question.place ?? ''}`;
		const screen = found.get(key);
		if (screen) screen.questions.push(question);
		else found.set(key, { step, place: question.place, questions: [question] });
	}
	return [...found.values()].sort((a, b) => steps.indexOf(a.step) - steps.indexOf(b.step));
}

export const isOpen = (screen: SetupScreen) => screen.questions.some((q) => q.state === 'open');

/** The next screen with something never answered, after `at` first and then from the start. */
export function nextOpen(all: readonly SetupScreen[], at?: { step: Step; place: string | null }) {
	const from = at ? all.findIndex((s) => s.step === at.step && s.place === at.place) : -1;
	return all.find((s, i) => i > from && isOpen(s)) ?? all.find((s, i) => i < from && isOpen(s));
}

export function stepHref(screen: { step: Step; place?: string | null }, from?: string) {
	const query = new URLSearchParams();
	if (screen.place) query.set('place', screen.place);
	if (from) query.set('from', from);
	return `/train/setup/${screen.step}${query.size ? `?${query}` : ''}`;
}

/**
 * The one question Train shows above a workout: first the weights it needs, then the gear if that
 * was skipped, then whatever setup never got to ask. Null when there is nothing left to ask here.
 */
export function askNow(
	questions: readonly Question[],
	place: string | null,
	uses: ReadonlySet<string>
) {
	const sizes = questions.find(
		(q) =>
			q.topic === 'sizes' &&
			q.place === place &&
			(q.state === 'open' || q.state === 'skipped') &&
			q.gear !== null &&
			uses.has(q.gear)
	);
	if (sizes) {
		const gear = (placeEquipmentLabel[sizes.gear ?? ''] ?? 'gear').toLowerCase();
		const many = gear === 'kettlebell' ? 'kettlebells' : gear;
		const at = { step: 'gear' as const, place };
		return {
			title:
				gear.endsWith('s') || many !== gear
					? `How heavy are your ${many}?`
					: `How heavy is your ${gear}?`,
			body: 'Today uses them. With the weights, your plan asks only for ones you have.',
			answer: { label: 'Add weights', href: stepHref(at, 'train') },
			dismiss: { label: "Don't ask", action: actionHref(at, 'never') }
		};
	}
	if (questions.some((q) => q.topic === 'gear' && q.place === place && q.state === 'skipped')) {
		const at = { step: 'gear' as const, place };
		return {
			title: 'What gear do you have?',
			body: 'Until you say, workouts use none.',
			answer: { label: 'Add gear', href: stepHref(at, 'train') },
			dismiss: { label: "Don't ask", action: actionHref(at, 'never') }
		};
	}
	const open = screens(questions).filter(isOpen);
	const next = open[0];
	if (!next) return null;
	const names = open.slice(0, 3).map((screen) => stepTitle[screen.step].toLowerCase());
	return {
		title:
			open.length === 1 ? 'One question for your plan' : `${open.length} questions for your plan`,
		body: `${names[0][0].toUpperCase()}${names.join(', ').slice(1)}${open.length > 3 ? ' and more' : ''}.`,
		answer: { label: 'Answer', href: stepHref(next) },
		dismiss: { label: "Don't ask", action: `${actionHref(next, 'never')}&all=1` }
	};
}

/** A question's form action, from another page. */
function actionHref(screen: { step: Step; place: string | null }, action: string) {
	const place = screen.place ? `&place=${encodeURIComponent(screen.place)}` : '';
	return `/train/setup/${screen.step}?/${action}${place}&from=train`;
}
