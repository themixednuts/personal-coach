/**
 * Settings > Devices, the parts both sides share: names for the platforms, when a device was
 * paired and last used, and what became of a pairing code. No secret passes through here.
 */
import { fullDate } from './dates.js';

export const platforms = ['iphone', 'watch', 'windows', 'appleHealth', 'widget'] as const;
export type Platform = (typeof platforms)[number];

export type Device = {
	readonly id: string;
	readonly name: string;
	readonly platform: Platform;
	readonly pairedAt: string;
	/** To the minute; null until the device's first request. */
	readonly lastUsedAt: string | null;
};

/** What coach-server says now. `pairing` is the open code, without the code itself. */
export type DeviceList = {
	readonly devices: readonly Device[];
	readonly pairing: { readonly expiresAt: string; readonly attemptsLeft: number } | null;
	readonly canPair: boolean;
};

export const platformLabel: Record<Platform, string> = {
	iphone: 'iPhone',
	watch: 'Apple Watch',
	windows: 'Windows PC',
	appleHealth: 'Can only add Apple Health data',
	widget: 'Can only read what the widget shows'
};

/** A key made in Settings, not a device paired with a code. */
export const isKey = ({ platform }: Pick<Device, 'platform'>) =>
	platform === 'appleHealth' || platform === 'widget';

/** coach-server's limits: a code lasts 10 minutes, and five wrong tries lock it. */
export const codeLifetimeMs = 10 * 60_000;
export const codeTries = 5;

export type CodeState =
	| { kind: 'open'; attemptsLeft: number }
	/** Another window created a code, which replaced this one. */
	| { kind: 'replaced' }
	| { kind: 'paired'; device: Device }
	| { kind: 'expired' }
	| { kind: 'locked' }
	/** Closed early: locked, or cancelled in another window. coach-server doesn't say which. */
	| { kind: 'stopped' };

/**
 * What became of the code that expires at `expiresAt`. coach-server only says whether a code is
 * open, so the rest is worked out from the device list and the time. `lastAttemptsLeft` is the
 * last count seen while it was open: closing with one try left means the fifth try was wrong.
 */
export function codeState(
	expiresAt: string,
	list: DeviceList,
	now: number,
	lastAttemptsLeft: number | null = null
): CodeState {
	const expires = Date.parse(expiresAt);
	const created = expires - codeLifetimeMs;
	const device = list.devices.findLast((d) => {
		if (isKey(d)) return false;
		const paired = Date.parse(d.pairedAt);
		return paired >= created && paired <= expires;
	});
	if (list.pairing && list.pairing.expiresAt !== expiresAt && !device) return { kind: 'replaced' };
	if (list.pairing?.expiresAt === expiresAt && now < expires)
		return { kind: 'open', attemptsLeft: list.pairing.attemptsLeft };
	if (device) return { kind: 'paired', device };
	if (now >= expires) return { kind: 'expired' };
	return { kind: lastAttemptsLeft === 1 ? 'locked' : 'stopped' };
}

/** Time left as m:ss, rounded up so it reads 0:00 only when it's over. */
export function timeLeft(expiresAt: string, now: number) {
	const seconds = Math.max(0, Math.ceil((Date.parse(expiresAt) - now) / 1000));
	return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
}

export const pairedOn = (device: Device) =>
	`${isKey(device) ? 'Created' : 'Paired'} ${fullDate(device.pairedAt)}`;

/** "Last used 5 min ago", a date after a week, or plainly that it hasn't been used. */
export function lastUsed(device: Device, now: number) {
	if (!device.lastUsedAt) return 'Not used yet';
	const at = Date.parse(device.lastUsedAt);
	const minutes = Math.floor((now - at) / 60_000);
	if (minutes < 2) return 'Last used just now';
	if (minutes < 60) return `Last used ${minutes} min ago`;
	const hours = Math.floor(minutes / 60);
	if (hours < 24) return `Last used ${hours} h ago`;
	const days = Math.floor(hours / 24);
	if (days < 7) return `Last used ${days} ${days === 1 ? 'day' : 'days'} ago`;
	return `Last used ${fullDate(at)}`;
}
