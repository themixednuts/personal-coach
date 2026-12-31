import type { PlanChange } from '#lib/server/plan.js';

type Kind = PlanChange['kind'];
type Answers = { yes: string; no?: string; otherLoad?: boolean };

/** Only something to read: the plan is the same after it. */
const notes: readonly Kind[] = ['setup', 'gear', 'moreTime'];
export const isNote = ({ kind }: Pick<PlanChange, 'kind'>) => notes.includes(kind);

const answers: Record<Kind, Answers> = {
	heavier: { yes: 'OK', no: 'Not yet', otherLoad: true },
	lighter: { yes: 'OK', no: 'Keep the weight', otherLoad: true },
	harder: { yes: 'OK', no: 'Not yet' },
	swap: { yes: 'OK', no: 'Keep the old one' },
	easierWeek: { yes: 'OK', no: 'Train as usual' },
	afterBreak: { yes: 'OK', no: 'Train as usual' },
	fewerDays: { yes: 'OK', no: 'Plan for every day' },
	pace: { yes: 'OK', no: 'Plan as before' },
	lessToday: { yes: 'Yes, less today', no: 'No' },
	setup: { yes: 'Got it' },
	gear: { yes: 'Got it' },
	moreTime: { yes: 'Got it' }
};

/** What the owner can say to a change. */
export const answersTo = ({ kind }: Pick<PlanChange, 'kind'>) => answers[kind];
