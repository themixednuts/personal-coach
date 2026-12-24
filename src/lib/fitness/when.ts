/**
 * A moment as the clock showed it in `zone`, for the formatters in `dates.ts`, which show a time
 * without a zone as it is. A workout done on a trip keeps the day and times of that place.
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
