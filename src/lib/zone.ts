import { isZone } from './dates.js';

/**
 * The cookie in which a device keeps its time zone. It is marked until the server has seen it:
 * `new:` on a device's first visit, `moved:` when the device is somewhere else than before. Only
 * a device that moved says where the owner is: a computer at home doesn't bring them back.
 */
export const zoneCookie = 'coach-zone';

export type DeviceZone = { zone: string; mark: 'new' | 'moved' | null };

export const writeZoneCookie = ({ zone, mark }: DeviceZone) => (mark ? `${mark}:${zone}` : zone);

export function readZoneCookie(value: string | undefined): DeviceZone | null {
	const [, mark, zone] = /^(?:(new|moved):)?([\w+/-]{1,64})$/.exec(value ?? '') ?? [];
	if (!zone || !isZone(zone)) return null;
	return { zone, mark: (mark as 'new' | 'moved' | undefined) ?? null };
}

/** "Buenos Aires" of `America/Argentina/Buenos_Aires`. */
export const placeOf = (zone: string) => (zone.split('/').at(-1) ?? zone).replaceAll('_', ' ');
