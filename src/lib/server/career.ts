import { CareerSummary, Lead, LeadRef, stages } from './contracts/career.js';
import { exec, get, segment, send } from './effect/http.js';

export { stages };
export type Stage = (typeof stages)[number];
export type Lead = typeof Lead.Type;
export type Strength = Lead['evidence'][number]['strength'];
export type Summary = typeof CareerSummary.Type;

/** Leads by stage, with what's due as of `today`. */
export const readSummary = (today: string) =>
	get(`/v1/career/summary?today=${today}`, CareerSummary);

const leadPath = (id: string, suffix = '') => `/v1/career/${segment(id)}${suffix}`;

export const readLead = (id: string) => get(leadPath(id), Lead);

/** The server keeps no step without a day. */
type NextStep = { text: string; dueOn: string; time: string | null };

export type NewLead = {
	requestId: string;
	company: string;
	role: string;
	stage: Stage;
	nextStep?: NextStep;
};

export const createLead = (input: NewLead) => send('POST', '/v1/career', input, LeadRef);

export type LeadChanges = {
	version: number;
	stage?: Stage;
	nextStep?: NextStep | null;
};

/** A stale version is a 409. */
export const updateLead = (id: string, changes: LeadChanges) =>
	send('PATCH', leadPath(id), changes, LeadRef);

/** Appends an activity line; returns the lead's new version. */
export const logLead = (id: string, input: { requestId: string; text: string }) =>
	send('POST', leadPath(id, '/log'), input, LeadRef);

/** Logs the lead's next step as done and clears it. A step that isn't `text` any more is a 409. */
export const completeStep = (id: string, input: { requestId: string; text: string }) =>
	send('POST', leadPath(id, '/done'), input, LeadRef);

/** Takes back the step finished with `requestId`; a newer next step is a 409. */
export const reopenStep = (
	id: string,
	input: { requestId: string; dueOn: string; time: string | null }
) => send('POST', leadPath(id, '/reopen'), input, LeadRef);

export const deleteLead = (id: string) => exec('DELETE', leadPath(id));

export const restoreLead = (id: string) => exec('POST', leadPath(id, '/restore'));

export const clearSamples = exec('POST', '/v1/career/sample/clear');
