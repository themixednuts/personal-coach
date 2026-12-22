export const minuteChoices = [20, 30, 45, 60, 75] as const;
export const focusChoices = ['fullBody', 'upper', 'lower', 'push', 'pull', 'legs'] as const;

export type Overrides = { location: string | null; minutes: number | null; focus: string | null };

/** Today-only overrides. They live in the URL and never change the saved plan. */
export function readOverrides(source: URL | FormData): Overrides {
	const params = source instanceof URL ? source.searchParams : source;
	const read = (name: string) => {
		const value = params.get(name);
		return typeof value === 'string' && value ? value : null;
	};
	const location = read('location');
	const minutes = Number(read('minutes'));
	const focus = read('focus');
	return {
		location: location && /^[a-z0-9-]{1,60}$/i.test(location) ? location : null,
		minutes: (minuteChoices as readonly number[]).includes(minutes) ? minutes : null,
		focus: focus && (focusChoices as readonly string[]).includes(focus) ? focus : null
	};
}

/** The query string for a set of overrides, with one value changed. */
export function overrideQuery(current: Overrides, change: Partial<Overrides> = {}) {
	const next = { ...current, ...change };
	const query = new URLSearchParams();
	if (next.location) query.set('location', next.location);
	if (next.minutes) query.set('minutes', String(next.minutes));
	if (next.focus) query.set('focus', next.focus);
	const text = query.toString();
	return text ? `?${text}` : '';
}
