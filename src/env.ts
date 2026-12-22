import { defineEnvVars } from '@sveltejs/kit/env';

export const variables = defineEnvVars({
	COACH_API_URL: {
		schema(value) {
			const url = new URL(value ?? 'http://127.0.0.1:4330');
			if (
				(url.protocol !== 'http:' && url.protocol !== 'https:') ||
				url.username ||
				url.password ||
				url.pathname !== '/' ||
				url.search ||
				url.hash
			) {
				throw new Error('COACH_API_URL must be an HTTP origin without credentials.');
			}
			return url.origin;
		}
	},
	/** Optional shared secret sent to coach-server as `X-Coach-Internal-Token`. */
	COACH_INTERNAL_TOKEN: {
		schema(value) {
			return value?.trim() || '';
		}
	}
});
