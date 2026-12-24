import { fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { readSummary, stages, type Stage } from '#lib/server/career.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad, type ActionProblem } from '#lib/server/effect/sveltekit.js';
import { today } from '#lib/server/nutrition.js';
import type { Actions, PageServerLoad } from './$types.js';

const isStage = (value: unknown): value is Stage => stages.includes(value as Stage);

export const load: PageServerLoad = async (event) => {
	const { url, depends } = event;
	depends('coach:career');
	const day = today();
	const summary = await runLoad(event, readSummary(day), {
		unavailable: 'Leads unavailable. Reload to try again.'
	});
	const filter = url.searchParams.get('stage');
	return {
		summary,
		today: day,
		leadId: url.searchParams.get('lead'),
		filter: filter === 'due' || isStage(filter) ? filter : 'all',
		deleted: url.searchParams.get('deleted'),
		requestId: crypto.randomUUID()
	};
};

const leadPage = (id: string) => `/career?lead=${encodeURIComponent(id)}`;
const text = (form: FormData, key: string) => String(form.get(key) ?? '').trim();
const version = (form: FormData) => Number(form.get('version')) || 0;

/** 409 shows the latest; 422 and 404 say what the server said; anything else is the fallback. */
const message = (problem: ActionProblem, fallback: string) =>
	problem.status === 409
		? 'This lead changed. Showing the latest.'
		: problem.status === 422 || problem.status === 404
			? problem.message
			: fallback;

type Event = Parameters<Actions[string]>[0];

/**
 * Runs one Career action through the action layer. Enhanced submits stay on the page; plain
 * form posts land back on the lead.
 */
const onLead = (
	event: Event,
	id: string,
	name: Parameters<typeof invokeAction>[0],
	input: object,
	fallback: string,
	redirectEnhanced = false
) =>
	runAction(event, Effect.as(invokeAction(name, input, { context: owner }), { ok: true, id }), {
		redirectTo: () => leadPage(id),
		redirectEnhanced,
		failure: (problem) => ({ id, message: message(problem, fallback) })
	});

export const actions: Actions = {
	create: async (event) => {
		const form = await event.request.formData();
		const company = text(form, 'company');
		const role = text(form, 'role');
		const next = text(form, 'next');
		const dueOn = text(form, 'dueOn');
		const draft = { company, role, next, dueOn: dueOn || today() };
		if (!company || !role)
			return fail(422, { create: { ...draft, message: 'Add the company and the role.' } });
		return runAction(
			event,
			Effect.map(
				invokeAction(
					'add_career_lead',
					{
						company,
						role,
						...(next ? { next } : {}),
						...(next && dueOn ? { dueOn } : {}),
						...requestIdOf(form)
					},
					{ context: owner }
				),
				(result) => ({ id: String(result.id) })
			),
			{
				redirectTo: (result) => leadPage(result.id),
				redirectEnhanced: true,
				failure: (problem) => ({
					create: { ...draft, message: message(problem, "Couldn't add the lead. Try again.") }
				})
			}
		);
	},

	stage: async (event) => {
		const form = await event.request.formData();
		const id = text(form, 'id');
		const stage = form.get('stage');
		if (!isStage(stage)) return fail(422, { id, message: 'Choose a stage.' });
		return onLead(
			event,
			id,
			'set_career_stage',
			{ leadId: id, version: version(form), stage },
			"Couldn't change the stage."
		);
	},

	next: async (event) => {
		const form = await event.request.formData();
		const id = text(form, 'id');
		const next = text(form, 'text');
		const dueOn = text(form, 'dueOn');
		const time = text(form, 'time');
		return onLead(
			event,
			id,
			'set_career_next_step',
			{
				leadId: id,
				version: version(form),
				...(next ? { text: next } : {}),
				...(next && dueOn ? { dueOn } : {}),
				...(next && time ? { time } : {})
			},
			"Couldn't save the next step."
		);
	},

	/** Takes a finished step back, by the request that finished it. */
	reopen: async (event) => {
		const form = await event.request.formData();
		const id = text(form, 'id');
		const time = text(form, 'time');
		return runAction(
			event,
			Effect.as(
				invokeAction(
					'reopen_career_step',
					{
						leadId: id,
						dueOn: text(form, 'dueOn'),
						...(time ? { time } : {}),
						...requestIdOf(form)
					},
					{ context: owner }
				),
				{ ok: true, id }
			),
			{
				redirectTo: () => leadPage(id),
				failure: (problem) => ({
					id,
					message:
						problem.status === 409
							? 'This lead has a newer next step. Its activity still shows the one you did.'
							: message(problem, "Couldn't undo that.")
				})
			}
		);
	},

	/** Ticks off the next step: logs it and clears it. */
	done: async (event) => {
		const form = await event.request.formData();
		const id = text(form, 'id');
		return onLead(
			event,
			id,
			'complete_career_step',
			{ leadId: id, text: text(form, 'text') || 'Next step', ...requestIdOf(form) },
			"Couldn't log the step."
		);
	},

	log: async (event) => {
		const form = await event.request.formData();
		const id = text(form, 'id');
		const entry = text(form, 'text');
		if (!entry) return fail(422, { id, message: 'Write the update first.' });
		return onLead(
			event,
			id,
			'add_career_log',
			{ leadId: id, text: entry, ...requestIdOf(form) },
			"Couldn't log the update."
		);
	},

	delete: async (event) => {
		const id = text(await event.request.formData(), 'id');
		return runAction(
			event,
			Effect.as(invokeAction('delete_career_lead', { leadId: id }, { context: owner }), {
				deleted: id
			}),
			{
				redirectTo: () => `/career?deleted=${encodeURIComponent(id)}`,
				redirectEnhanced: true,
				failure: () => ({ id, message: "Couldn't delete the lead." })
			}
		);
	},

	restore: async (event) => {
		const id = text(await event.request.formData(), 'id');
		return onLead(
			event,
			id,
			'restore_career_lead',
			{ leadId: id },
			"Couldn't restore the lead.",
			true
		);
	},

	/** The owner's own button press is the confirmation for this confirm-tier action. */
	clearSamples: (event) =>
		runAction(
			event,
			Effect.as(invokeAction('clear_sample_leads', {}, { context: owner, confirmed: true }), {
				cleared: true
			}),
			{
				redirectTo: () => '/career',
				redirectEnhanced: true,
				failure: () => ({ message: "Couldn't clear the sample leads." })
			}
		)
};
