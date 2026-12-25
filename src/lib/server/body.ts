/**
 * Body weight (`/v1/body/weight`) and Apple Health link state (`/v1/health/status`), Wave 1.1.
 */
import { HealthStatus, LoggedWeight, Weights } from './contracts/body.js';
import { exec, get, segment, send } from './effect/http.js';

export {
	readPrefKeys,
	recordsPrefKeys,
	writePrefKeys,
	type HealthStatus,
	type WeightEntry,
	type Weights,
	type WeightTrend
} from './contracts/body.js';

export const readWeights = (limit = 60) => get(`/v1/body/weight?limit=${limit}`, Weights);

/** Every reading there is, for a period of any length. */
export const readAllWeights = get('/v1/body/weight', Weights);

export const logWeight = (input: {
	requestId: string;
	weightLb: number;
	measuredAt?: string;
	note?: string;
}) => send('POST', '/v1/body/weight', { ...input, source: 'manual' }, LoggedWeight);

export const deleteWeight = (id: string) => exec('DELETE', `/v1/body/weight/${segment(id)}`);

export const restoreWeight = (id: string) => exec('POST', `/v1/body/weight/${segment(id)}/restore`);

export const readHealth = get('/v1/health/status', HealthStatus);

/** Saves the share preferences only; linking happens on the iPhone. A stale version is a 409. */
export const saveHealthPrefs = (
	input: Pick<HealthStatus, 'deviceId' | 'readPrefs' | 'writePrefs' | 'recordsPrefs' | 'version'>
) => exec('PUT', '/v1/health/status', input);
