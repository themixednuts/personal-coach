/**
 * Days and times as every screen writes them (design v2): a 24-hour clock ("07:05", "19:00") and
 * "Wed, Dec 23". Values are an ISO timestamp or a Date, shown in local time.
 */
type When = string | number | Date;
const clockFormat = new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit' });
const dayFormat = new Intl.DateTimeFormat('en-US', {
	weekday: 'short',
	month: 'short',
	day: 'numeric'
});

const weekdayFormat = new Intl.DateTimeFormat('en-US', { weekday: 'short' });
const monthDayFormat = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric' });
const fullFormat = new Intl.DateTimeFormat('en-US', { dateStyle: 'medium' });

export const clockTime = (at: When) => clockFormat.format(new Date(at));
export const dayLabel = (at: When) => dayFormat.format(new Date(at));
export const dayTime = (at: When) => `${dayLabel(at)} · ${clockTime(at)}`;
/** "Wed 23": a day of the last few weeks, where the month goes without saying; else "Nov 3". */
export const shortDay = (at: When, now: When = Date.now()) => {
	const date = new Date(at);
	const recent = Math.abs(new Date(now).getTime() - date.getTime()) < 27 * 86_400_000;
	return recent ? `${weekdayFormat.format(date)} ${date.getDate()}` : monthDay(date);
};
export const monthDay = (at: When) => monthDayFormat.format(new Date(at));
export const fullDate = (at: When) => fullFormat.format(new Date(at));
/** A calendar day ("2026-12-23") as a time the formatters above show as that same day. */
export const noon = (isoDay: string) => `${isoDay.slice(0, 10)}T12:00`;
/** A calendar day ("2026-12-23"), which has no time zone. */
export const dateLabel = (isoDay: string) => dayLabel(noon(isoDay));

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
