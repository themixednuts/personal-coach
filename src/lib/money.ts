/**
 * Budget amounts are integer milliunits (1000 = 1.00 of the budget's currency), as ynab-rs sends
 * them. Formatting rounds to cents for display only; parsing is exact (string arithmetic).
 */

const formats = new Map<string, Intl.NumberFormat>();
function format(currency: string) {
	let found = formats.get(currency);
	if (!found) {
		try {
			found = new Intl.NumberFormat('en-US', { style: 'currency', currency });
		} catch {
			found = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD' });
		}
		formats.set(currency, found);
	}
	return found;
}

/** Formats milliunits as money, with a true minus sign for outflows. */
export function money(
	milliunits: number,
	{ signed = false, currency = 'USD' }: { signed?: boolean; currency?: string } = {}
) {
	const cents = Math.round(milliunits / 10);
	const text = format(currency).format(Math.abs(cents) / 100);
	if (cents < 0) return `−${text}`;
	return signed && cents > 0 ? `+${text}` : text;
}

/** Milliunits as a plain decimal for an input's value, e.g. 250000 → "250.00". */
export function amountInput(milliunits: number) {
	const sign = milliunits < 0 ? '-' : '';
	const cents = Math.round(Math.abs(milliunits) / 10);
	return `${sign}${Math.floor(cents / 100)}.${String(cents % 100).padStart(2, '0')}`;
}

/**
 * "6.40", "$1,250", "-20" → milliunits (6400, 1250000, -20000), exactly. Null when it isn't an
 * amount with at most 2 decimals. Accepts a leading minus (or −) and ignores `$`, commas and
 * spaces.
 */
export function toMilliunits(input: string): number | null {
	const cleaned = input.replace(/[$,\s]/g, '').replace(/^−/, '-');
	const match = /^(-|\+)?(\d{1,10})(?:\.(\d{1,2}))?$/.exec(cleaned);
	if (!match) return null;
	const whole = Number(match[2]);
	const cents = Number((match[3] ?? '').padEnd(2, '0'));
	const value = whole * 1000 + cents * 10;
	return match[1] === '-' ? -value : value;
}
