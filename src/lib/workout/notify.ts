/** Notifications about the workout, the parts that need no browser to be tested. */
import type { Live } from '#lib/server/plan.js';

/** What this browser has, as far as notifications need it. */
export type Browser = {
	userAgent: string;
	/** An iPad says it is a Mac, but no Mac has a touch screen. */
	touch: boolean;
	/** Opened over https, or on the computer that runs it. */
	secure: boolean;
	/** `Notification`. An iPhone has it only in an app on its Home Screen. */
	notifications: boolean;
	/** Service workers and Web Push. */
	push: boolean;
	/** Opened from its icon, without an address bar. */
	installed: boolean;
	blocked: boolean;
};

const apple = ({ userAgent, touch }: Pick<Browser, 'userAgent' | 'touch'>) =>
	/iPhone/.test(userAgent)
		? 'iPhone'
		: /iPad/.test(userAgent) || (/Macintosh/.test(userAgent) && touch)
			? 'iPad'
			: null;

/** Why notifications can't work here, in one sentence. Null when they can. */
export function whyNot(browser: Browser): string | null {
	const device = apple(browser);
	if (!browser.secure)
		return 'Notifications need the address of your coach that starts with https.';
	if (device && !browser.notifications && !browser.installed)
		return `On an ${device}, notifications only work in the app on your Home Screen. Open Coach from its icon.`;
	if (!browser.notifications || !browser.push) return "This browser can't get notifications.";
	if (browser.blocked)
		return device
			? `Notifications are off for Coach. Allow them in this ${device}'s Settings › Notifications › Coach.`
			: 'This browser blocks notifications from Coach. Allow them in its settings for this site.';
	return null;
}

/** What to call this browser in Settings › Devices: "iPhone", "Edge on Windows". */
export function browserName(browser: Pick<Browser, 'userAgent' | 'touch'>) {
	const device = apple(browser);
	if (device) return device;
	const first = (names: [RegExp, string][]) =>
		names.find(([pattern]) => pattern.test(browser.userAgent))?.[1];
	const name = first([
		[/Edg/, 'Edge'],
		[/Firefox/, 'Firefox'],
		[/Chrome/, 'Chrome'],
		[/Safari/, 'Safari']
	]);
	const system = first([
		[/Android/, 'Android'],
		[/Windows/, 'Windows'],
		[/Macintosh/, 'Mac'],
		[/Linux/, 'Linux']
	]);
	return [name ?? 'Browser', system].filter(Boolean).join(' on ');
}

/** Longer than one press takes off a rest, so the server hears of it before it is over. */
const SOON = 20_000;

/** Whether there is something to tell soon, which a screen that shows the workout needn't be told. */
export function dueSoon(live: Live | null, now: number) {
	if (!live || live.pause) return false;
	const { rest, pausesAt } = live;
	const times = [Date.parse(pausesAt)];
	if (rest) times.push(Date.parse(rest.startedAt) + rest.seconds * 1000);
	return times.some((at) => at > now && at - now <= SOON);
}
