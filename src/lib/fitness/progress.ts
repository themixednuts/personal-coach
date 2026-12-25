import type { TrainProgress } from '#lib/server/plan.js';
import { fromLb, type LoadUnit } from './units.js';

type Trend = TrainProgress['exercises'][number];

/** "35 lb × 8", "12", "30 s". */
export function bestText({ loadLb, amount }: Trend['now'], hold: boolean, unit: LoadUnit) {
	const done = `${amount}${hold ? ' s' : ''}`;
	if (loadLb === null) return done;
	return `${loadLb < 0 ? '−' : ''}${fromLb(Math.abs(loadLb), unit)} ${unit} × ${done}`;
}

/** "35 lb × 8 → 13", "35 lb × 12 → 53 lb × 6". */
export const fromTo = ({ first, now, hold }: Trend, unit: LoadUnit) =>
	`${bestText(first, hold, unit)} → ${bestText(first.loadLb === now.loadLb ? { ...now, loadLb: null } : now, hold, unit)}`;

const span = (days: number) => (days < 14 ? `${days} days` : `${Math.round(days / 7)} weeks`);

/** How an exercise goes, in a few words. While someone loses fat, holding on is progress. */
export function directionText(
	{ direction, sessions, days }: Pick<Trend, 'direction' | 'sessions' | 'days'>,
	{ loseFat, sessionsToTell }: Pick<TrainProgress, 'loseFat' | 'sessionsToTell'>
) {
	if (direction === 'tooEarly')
		return `Too early to say: ${sessions} of ${sessionsToTell} sessions`;
	const over = `over ${span(days)}`;
	if (direction === 'up') return `Going up ${over}`;
	if (direction === 'down') return `Lower than before ${over}`;
	return loseFat ? `Holding ${over}, which is progress while you lose fat` : `Holding ${over}`;
}
