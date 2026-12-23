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

export const clockTime = (at: When) => clockFormat.format(new Date(at));
export const dayLabel = (at: When) => dayFormat.format(new Date(at));
export const dayTime = (at: When) => `${dayLabel(at)} · ${clockTime(at)}`;
/** A calendar day ("2026-12-23"), which has no time zone. */
export const dateLabel = (isoDay: string) => dayLabel(`${isoDay}T12:00`);
