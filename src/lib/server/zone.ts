/**
 * The time zone of the device each request comes from, for the whole of that request: what a page
 * writes (dates.ts), which day is today, and what coach-server is told (effect/sveltekit.ts).
 * hooks.server.ts finds it.
 */
import { AsyncLocalStorage } from 'node:async_hooks';
import { zoneFrom } from '#lib/dates.js';

const asking = new AsyncLocalStorage<string>();

/** The zone of the request being answered. */
export const requestZone = () => asking.getStore();
zoneFrom(requestZone);

/** Answers a request in `zone`. */
export const inZone = <A>(zone: string, answer: () => A): A => asking.run(zone, answer);
