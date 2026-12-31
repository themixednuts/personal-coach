/** How the numbers for eating read: what they are, what they rest on, and what would help. */
import { monthDay } from '#lib/dates.js';
import type { Intake } from '#lib/server/contracts/food.js';

const whole = (n: number) => n.toLocaleString('en-US');
export const rangeText = (range: { low: number; high: number }, unit = '') =>
	(range.low === range.high ? whole(range.low) : `${whole(range.low)}–${whole(range.high)}`) +
	(unit && ` ${unit}`);

export function proteinBasis({
	perKg: [low, high],
	reason,
	byTarget
}: NonNullable<Intake['protein']>) {
	const why = {
		muscle: 'to build muscle and strength',
		losingFat: 'to keep muscle while you lose fat',
		health: 'to stay well'
	}[reason];
	return `${low} to ${high} g for each kg you ${byTarget ? 'aim for' : 'weigh'}, ${why}. The low end does most of it.`;
}

/** What was logged, as sure as it is: "about 316" with an estimate in it, "≥ 316" with gaps. */
export const eatenText = (n: { estimated: number; missing: number }, text: string) =>
	`${n.missing ? '≥ ' : ''}${n.estimated ? 'about ' : ''}${text}`;

/** Where the calories come from. */
export function energyBasis({ maintain, aim }: Pick<Intake, 'maintain' | 'aim'>) {
	if (!maintain || !aim) return null;
	const from =
		maintain.from === 'log'
			? `By ${maintain.wholeDays} whole days in your diary and ${maintain.weighIns} weigh-ins${maintain.until ? ', from before creatine added water' : ''}, your weight holds at ${rangeText(maintain, 'kcal')}.${maintain.estimatedDays ? ` ${maintain.estimatedDays} of those days ${maintain.estimatedDays === 1 ? 'is' : 'are'} partly estimated, which makes the range wider.` : ''}`
			: `A first guess from your height, age, sex and weight: it holds at ${rangeText(maintain, 'kcal')}. Your own log will narrow it.`;
	const then = {
		loseFat: ' This is a little less, to lose fat slowly.',
		loseFatBuildMuscle: ' This is a small step less, so muscle can still grow.',
		buildMuscle: ' This is a little more, for muscle.',
		keep: ''
	}[aim.reason];
	const floor = aim.atFloor ? ' It stops where eating less needs a professional.' : '';
	return from + then + floor;
}

type Step = { text: string; link?: { label: string; href: string } };

/** What would make the numbers better, the smallest thing first. */
export function nextSteps(missing: Intake['missing']): Step[] {
	const weigh = { label: 'Log a weight', href: '/train/body' };
	return missing.map((step): Step => {
		switch (step.need) {
			case 'weight':
				return { text: 'One weigh-in.', link: weigh };
			case 'aboutYou':
				return {
					text: 'Your height, age and sex, for a first range.',
					link: { label: 'Add them', href: '/goals/about' }
				};
			case 'weighIns':
				return { text: `${step.want - step.have} more weigh-ins over two weeks.`, link: weigh };
			case 'days':
				return { text: `Weigh-ins over ${step.want} days. So far they span ${step.have}.` };
			case 'wholeDays':
				return {
					text: `${step.want - step.have} more days with everything you ate in the diary.`
				};
			case 'water':
				return {
					text: `Time: with creatine's water on the scale, your weight can't show what food does. From ${monthDay(`${step.until}T12:00`)} it can again.`
				};
			case 'labels':
				return {
					text: 'More days logged from labels or USDA foods: too much of your diary is estimated to tell.'
				};
			case 'steadier':
				return {
					text: 'More weigh-ins: your weight still moves too much from day to day to tell.'
				};
		}
	});
}

export const heldText = {
	under18:
		'These numbers are made for adults, so there are none here. A doctor or dietitian can help.',
	lowWeight:
		'Your weight, or the one you aim for, is under the healthy range for your height, so eating less isn’t suggested. A doctor or dietitian can help.'
} as const;

export const notMedical =
	'Not medical advice. With a condition, a pregnancy or medication, ask your doctor or a dietitian first.';
