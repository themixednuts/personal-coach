import type { PageServerLoad } from './$types.js';

/** Settings > Apple Health > Shortcuts: the steps to build it by hand. */
export const load: PageServerLoad = (event) => ({ origin: event.url.origin });
