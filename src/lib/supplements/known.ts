/**
 * What is known about creatine, protein powder and caffeine, with the sources and how strong they
 * are. Nothing here says to buy, take or raise anything: how much is the owner's to set.
 */
import { monthDay } from '#lib/dates.js';
import type { Water } from '#lib/server/contracts/body.js';
import type { Substance } from '#lib/server/contracts/supplements.js';

const noon = (day: string) => monthDay(`${day}T12:00`);

/** What creatine's first weeks do to every statement about weight. */
export const waterText = ({ from, until, sure }: Water) =>
	sure
		? `You started creatine on ${noon(from)}. That commonly adds 1 to 2 kg (2 to 4 lb) of water in the first weeks, so until ${noon(until)} your weight says little about fat.`
		: `You first logged creatine on ${noon(from)}. If you had just started, it commonly adds 1 to 2 kg (2 to 4 lb) of water, so until ${noon(until)} your weight says little about fat.`;

/** One calm sentence, no more. */
export const overText: Record<Substance, string> = {
	creatine:
		"That's more creatine than the usual 3 to 5 g a day; if you didn't mean it to be, check the label.",
	caffeine:
		"That's more caffeine than the 400 mg a day the FDA cites for most adults, before any coffee."
};

type Source = { name: string; strength: string; href: string };
type Topic = { id: string; title: string; facts: [string, string][]; sources: Source[] };

const doctor =
	'With kidney disease, a pregnancy, breastfeeding or medicines, ask your doctor first.';

export const known: Topic[] = [
	{
		id: 'creatine',
		title: 'Creatine',
		facts: [
			[
				'Usual amount',
				'3 to 5 g a day. Some start with 20 g a day for 5 to 7 days: that fills the muscles sooner, not further.'
			],
			['When', 'The time of day hardly seems to matter. The few trials are small and disagree.'],
			['What it does', 'Somewhat more strength, together with strength training.'],
			[
				'Your weight',
				'Commonly 1 to 2 kg more in the first month, mostly water in the muscles, not fat.'
			],
			[
				'Ask first',
				`${doctor} It slightly raises creatinine, a blood value for the kidneys, so mention it before a blood test.`
			]
		],
		sources: [
			{
				name: 'NIH Office of Dietary Supplements, 2024',
				strength: 'Government review: amounts, weight, medicines',
				href: 'https://ods.od.nih.gov/factsheets/ExerciseAndAthleticPerformance-HealthProfessional/'
			},
			{
				name: 'Strength, 2026',
				strength: 'Strong: 63 trials taken together, 1,489 people',
				href: 'https://europepmc.org/article/PMC/PMC13600305'
			},
			{
				name: 'Kidneys, 2025',
				strength: 'Moderate: 21 studies, most small and short',
				href: 'https://doi.org/10.1186/s12882-025-04558-6'
			},
			{
				name: 'Water and loading, 2021',
				strength: 'Expert review',
				href: 'https://europepmc.org/article/PMC/PMC7871530'
			},
			{
				name: 'Sports nutrition society, 2017',
				strength: 'Expert position; some authors have industry ties',
				href: 'https://europepmc.org/article/PMC/PMC5469049'
			},
			{
				name: 'Time of day, 2022',
				strength: 'Weak: a review of a few small trials',
				href: 'https://doi.org/10.3389/fspor.2022.893714'
			}
		]
	},
	{
		id: 'protein',
		title: 'Protein powder',
		facts: [
			[
				'Usual amount',
				'20 to 40 g of protein at a time. Food can cover all of it: powder is only handy.'
			],
			[
				'Enough',
				'Together with food, more than about 1.6 g for each kg you weigh a day added no more muscle on average.'
			],
			['When', "Before or after training hardly matters. The day's total does."],
			['Ask first', doctor]
		],
		sources: [
			{
				name: 'How much, 2018',
				strength: 'Strong: 49 trials taken together, 1,863 people',
				href: 'https://europepmc.org/article/PMC/PMC5867436'
			},
			{
				name: 'Around training, 2013',
				strength: 'Moderate: trials taken together, by total protein',
				href: 'https://europepmc.org/article/PMC/PMC3879660'
			},
			{
				name: 'Sports nutrition society, 2017',
				strength: 'Expert position; some authors have industry ties',
				href: 'https://europepmc.org/article/PMC/PMC5477153'
			}
		]
	},
	{
		id: 'caffeine',
		title: 'Caffeine',
		facts: [
			[
				'Usual amount',
				'Up to 400 mg a day, from everything together, is not generally linked to harm in most adults.'
			],
			['When', 'Trials with training mostly gave 3 to 6 mg per kg, about an hour before.'],
			[
				'Sleep',
				'In trials it took 45 minutes off a night on average. About 100 mg no longer did when taken 9 hours before bed, about 200 mg 13 hours before.'
			],
			[
				'Ask first',
				'With a heart or other condition, medicines, a pregnancy or breastfeeding, ask your doctor first.'
			]
		],
		sources: [
			{
				name: 'FDA, 2024',
				strength: 'Government advice: the daily amount, who should ask',
				href: 'https://www.fda.gov/consumers/consumer-updates/spilling-beans-how-much-caffeine-too-much'
			},
			{
				name: 'Sleep, 2023',
				strength: 'Moderate: 24 studies taken together',
				href: 'https://doi.org/10.1016/j.smrv.2023.101764'
			},
			{
				name: 'Sports nutrition society, 2021',
				strength: 'Expert position; some authors have industry ties',
				href: 'https://europepmc.org/article/PMC/PMC7777221'
			}
		]
	}
];

/** For any of them. */
export const tested = {
	text: 'What is in the tub can differ from its label. NSF Certified for Sport, Informed Choice and BSCG test products themselves: their mark is on the pack. Supplements can also get in the way of medicines, so tell your doctor or pharmacist what you take.',
	href: 'https://ods.od.nih.gov/factsheets/ExerciseAndAthleticPerformance-HealthProfessional/',
	source: 'NIH Office of Dietary Supplements'
};
