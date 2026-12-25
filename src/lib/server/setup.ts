import { Setup } from './contracts/setup.js';
import { get, send } from './effect/http.js';

export type { Question } from './contracts/setup.js';

export type Mark = 'answered' | 'skipped' | 'dismissed';

/** What setup asks and where each question stands. The answers are in the plan and the goals. */
export const readSetup = get('/v1/setup', Setup);

/** Marks what the plan and the goals can't show. Null forgets a mark. */
export const markSetup = (marks: Record<string, Mark | null>) =>
	send('POST', '/v1/setup/marks', { marks }, Setup);
