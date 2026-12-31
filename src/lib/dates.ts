/**
 * Days and times as every screen writes them (design v2): a 24-hour clock ("07:05", "19:00") and
 * "Wed, Dec 23".
 *
 * - A moment is an ISO timestamp in UTC, milliseconds or a Date. It is shown in the time zone of
 *   the device that asks, like "today" (`zoneFrom`).
 * - What was recorded comes with the clock of the place it was made
 *   ("2026-12-23T23:30:00.000-06:00") and is shown as written, so it keeps its day and time
 *   wherever the owner is later.
 * - A calendar day ("2026-12-23") is itself everywhere.
 */
type When = string | number | Date;
type Zone = string | undefined;

/** Until something better is known, the zone each page names (hooks.server.ts). */
let zoneNow = (): Zone =>
	typeof document === 'undefined' ? undefined : document.documentElement.dataset.zone;

/** The server gives the zone of each request, and a page the one its device is in. */
export const zoneFrom = (source: () => Zone) => {
	zoneNow = source;
};

function writer(locale: string, options: Intl.DateTimeFormatOptions) {
	const formats = new Map<Zone, Intl.DateTimeFormat>();
	const inZone = (timeZone: Zone) => {
		const known = formats.get(timeZone);
		if (known) return known;
		const format = new Intl.DateTimeFormat(locale, { ...options, timeZone });
		formats.set(timeZone, format);
		return format;
	};
	return (at: When) => {
		const written =
			typeof at === 'string' && /^(\d{4}-\d{2}-\d{2})(?:(T[\d:.]+)(?:[+-]\d{2}:\d{2})?)?$/.exec(at);
		if (!written) return inZone(zoneNow()).format(new Date(at));
		const [, day, time] = written;
		return inZone('UTC').format(new Date(time ? `${day}${time}Z` : day));
	};
}
const weekday = writer('en-US', { weekday: 'short' });
const dayOfMonth = writer('en-US', { day: 'numeric' });

export const clockTime = writer('en-GB', { hour: '2-digit', minute: '2-digit' });
export const dayLabel = writer('en-US', { weekday: 'short', month: 'short', day: 'numeric' });
export const weekdayName = writer('en-US', { weekday: 'long' });
/** "Wednesday, Dec 23". */
export const dayName = writer('en-US', { weekday: 'long', month: 'short', day: 'numeric' });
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

/** A moment as the clock showed it in `zone`, which the writers above leave as it is. */
export function clockIn(at: string, zone: string): string {
	return new Intl.DateTimeFormat('sv-SE', {
		dateStyle: 'short',
		timeStyle: 'medium',
		timeZone: zone
	})
		.format(new Date(at))
		.replace(' ', 'T');
}

/** Whether it is a time zone this app can write days in. */
export function isZone(zone: string) {
	try {
		new Intl.DateTimeFormat('en', { timeZone: zone });
		return true;
	} catch {
		return false;
	}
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
