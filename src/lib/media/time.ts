/** Format seconds as m:ss, or m:ss.s when `tenths` is set. Never negative. */
export function clock(seconds: number, tenths = false): string {
	const safe = Math.max(0, Number.isFinite(seconds) ? seconds : 0);
	const whole = tenths ? Math.floor(safe * 10) / 10 : Math.round(safe);
	const m = Math.floor(whole / 60);
	const s = whole - m * 60;
	const ss = tenths ? s.toFixed(1).padStart(4, '0') : String(s).padStart(2, '0');
	return `${m}:${ss}`;
}

/** Whole days between two YYYY-MM-DD strings (b − a), or null if either is missing. */
export function daysBetween(a: string, b: string): number | null {
	if (!a || !b) return null;
	const ms = Date.parse(`${b}T00:00:00Z`) - Date.parse(`${a}T00:00:00Z`);
	return Number.isFinite(ms) ? Math.round(ms / 86_400_000) : null;
}

/** Display a YYYY-MM-DD string without shifting it through the local time zone. */
export function shortDate(iso: string): string {
	const t = Date.parse(`${iso}T00:00:00Z`);
	if (!Number.isFinite(t)) return iso;
	return new Intl.DateTimeFormat(undefined, {
		month: 'short',
		day: 'numeric',
		year: 'numeric',
		timeZone: 'UTC'
	}).format(t);
}

/** Today as YYYY-MM-DD in the browser's local zone, optionally offset by whole days. */
export function localISODate(offsetDays = 0): string {
	const d = new Date();
	d.setDate(d.getDate() + offsetDays);
	const mm = String(d.getMonth() + 1).padStart(2, '0');
	const dd = String(d.getDate()).padStart(2, '0');
	return `${d.getFullYear()}-${mm}-${dd}`;
}
