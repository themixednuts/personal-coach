/**
 * Days and times as every screen writes them (design v2): a 24-hour clock ("07:05", "19:00") and
 * "Wed, Dec 23". A moment is an ISO timestamp, milliseconds or a Date, shown in the coach's time
 * zone wherever the browser is: the schedule, the diary and "today" are all kept in that zone. A
 * calendar day ("2026-12-23"), or a time with no zone ("2026-12-23T22:30"), is itself everywhere.
 */
type When = string | number | Date;

/** The coach's zone, which each page names (hooks.server.ts). On the server it is its own. */
const timeZone =
	typeof document === 'undefined' ? undefined : document.documentElement.dataset.zone;

function writer(locale: string, options: Intl.DateTimeFormatOptions) {
	const moment = new Intl.DateTimeFormat(locale, { ...options, timeZone });
	const asWritten = new Intl.DateTimeFormat(locale, { ...options, timeZone: 'UTC' });
	return (at: When) => {
		const written = typeof at === 'string' && /^\d{4}-\d{2}-\d{2}(T[\d:.]+)?$/.exec(at);
		if (!written) return moment.format(new Date(at));
		return asWritten.format(new Date(written[1] ? `${at}Z` : at));
	};
}
const weekday = writer('en-US', { weekday: 'short' });
const dayOfMonth = writer('en-US', { day: 'numeric' });

export const clockTime = writer('en-GB', { hour: '2-digit', minute: '2-digit' });
export const dayLabel = writer('en-US', { weekday: 'short', month: 'short', day: 'numeric' });
export const dayTime = (at: When) => `${dayLabel(at)} · ${clockTime(at)}`;
export const monthDay = writer('en-US', { month: 'short', day: 'numeric' });
export const fullDate = writer('en-US', { dateStyle: 'medium' });
/** "Wed 23": a day of the last few weeks, where the month goes without saying; else "Nov 3". */
export const shortDay = (at: When, now: When = Date.now()) =>
	Math.abs(new Date(now).getTime() - new Date(at).getTime()) < 27 * 86_400_000
		? `${weekday(at)} ${dayOfMonth(at)}`
		: monthDay(at);
/** The calendar day of a moment, as `YYYY-MM-DD`. */
export const isoDay = writer('sv-SE', { dateStyle: 'short' });

/**
 * A moment as the clock showed it in `zone`: a time with no zone, which the writers above leave as
 * it is. A workout done on a trip keeps the day and times of that place. Without a zone it is the
 * coach's, like any other moment.
 */
export function clockIn(at: string, zone: string | undefined): string {
	if (!zone) return at;
	return new Intl.DateTimeFormat('sv-SE', {
		dateStyle: 'short',
		timeStyle: 'medium',
		timeZone: zone
	})
		.format(new Date(at))
		.replace(' ', 'T');
}

/** Whether it is a day of the calendar ("2026-02-30" isn't) in a year this app could show. */
export function isCalendarDay(day: string) {
	if (!/^20\d{2}-\d{2}-\d{2}$/.test(day)) return false;
	const date = new Date(`${day}T00:00:00Z`);
	return !Number.isNaN(date.getTime()) && date.toISOString().startsWith(day);
}

/** `YYYY-MM-DD` plus `days` (calendar arithmetic in UTC, so no zone shift). */
export function plusDays(day: string, days: number) {
	const date = new Date(`${day}T00:00:00Z`);
	date.setUTCDate(date.getUTCDate() + days);
	return date.toISOString().slice(0, 10);
}
