import { Effect, Schema } from 'effect';
import {
	readHealth,
	readPrefKeys,
	readWeights,
	recordsPrefKeys,
	saveHealthPrefs,
	writePrefKeys
} from '#lib/server/body.js';
import { CoachValidationError, whenAvailable } from '#lib/server/effect/errors.js';
import { decodeRequest, readForm, textField } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { readGoal } from '#lib/server/goals.js';
import { readReceived } from '#lib/server/health.js';
import { trainProgress } from '#lib/server/plan.js';
import type { Actions, PageServerLoad } from './$types.js';

/** Train · Body: weight readings and trend, the goal weight, and Apple Health's share choices. */
export const load: PageServerLoad = async (event) => {
	event.depends('coach:body');
	// Each part renders its own "unavailable" state; a contract mismatch fails the page.
	const [goal, weights, health, mail, progress] = await runLoad(
		event,
		Effect.all(
			[
				whenAvailable(readGoal),
				whenAvailable(readWeights()),
				whenAvailable(readHealth),
				whenAvailable(readReceived),
				whenAvailable(trainProgress)
			],
			{ concurrency: 'unbounded' }
		)
	);
	return {
		goalWeight: goal?.goal.weightLb ?? null,
		goalKnown: goal !== null,
		/** Whether it comes closer, in the server's words. */
		toGoal: progress?.weight ?? null,
		weights,
		health,
		/** When a weight last came from Apple Health. */
		weightReceivedAt: mail?.received.find((r) => r.kind === 'weight')?.receivedAt ?? null,
		requestId: crypto.randomUUID()
	};
};

const weightMessage = 'Enter a weight between 1 and 1500 lb.';
const WeighForm = Schema.Struct({ weightLb: textField, requestId: textField });
const IdForm = Schema.Struct({ id: Schema.NonEmptyString });

/** Pounds, one decimal ("81,4" reads as 81.4). */
const pounds = (raw: string) => {
	const value = Number(raw);
	return raw && Number.isFinite(value) && value >= 1 && value <= 1500
		? Effect.succeed(Math.round(value * 10) / 10)
		: Effect.fail(
				new CoachValidationError({ message: weightMessage, fields: { weightLb: weightMessage } })
			);
};

export const actions: Actions = {
	/** Log weight (StWeigh); when defaults to now. */
	weigh: (event) => {
		let raw = '';
		return runAction(
			event,
			Effect.gen(function* () {
				const form = yield* decodeRequest(WeighForm)(event.request);
				raw = form.weightLb.replace(',', '.').trim();
				const weightLb = yield* pounds(raw);
				const result = yield* invokeAction(
					'log_body_weight',
					{
						weightLb,
						...(/^[0-9a-f-]{36}$/i.test(form.requestId) ? { requestId: form.requestId } : {})
					},
					{ context: owner }
				);
				return { logged: { id: String(result.id), weightLb: Number(result.weightLb) } };
			}),
			{
				redirectTo: () => '/train/body',
				failure: (problem) => ({
					weigh: {
						value: raw,
						message:
							problem.status === 422 || problem.status === 409
								? problem.message
								: "Couldn't save the weight. Try again."
					}
				})
			}
		);
	},

	removeWeight: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { id } = yield* decodeRequest(IdForm)(event.request);
				yield* invokeAction('remove_body_weight', { id }, { context: owner });
				return { removed: id };
			}),
			{
				redirectTo: () => '/train/body',
				failure: () => ({ reading: "Couldn't remove the reading. Try again." })
			}
		),

	restoreWeight: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { id } = yield* decodeRequest(IdForm)(event.request);
				yield* invokeAction('restore_body_weight', { id }, { context: owner });
				return { restored: id };
			}),
			{
				redirectTo: () => '/train/body',
				failure: () => ({ reading: "Couldn't bring the reading back. Try again." })
			}
		),

	/** What Personal Coach may read and write once the iPhone links Apple Health. */
	health: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const form = yield* readForm(event.request);
				const current = yield* readHealth;
				const pick = <K extends readonly string[]>(group: string, keys: K) =>
					Object.fromEntries(keys.map((k) => [k, form.getAll(group).includes(k)])) as Record<
						K[number],
						boolean
					>;
				yield* saveHealthPrefs({
					deviceId: current.deviceId,
					readPrefs: pick('read', readPrefKeys),
					writePrefs: pick('write', writePrefKeys),
					recordsPrefs: pick('records', recordsPrefKeys),
					version: Number(form.get('version'))
				});
				return { saved: true as const };
			}),
			{
				redirectTo: () => '/train/body#health',
				failure: (problem) => ({
					message:
						problem.status === 409
							? 'Apple Health settings changed elsewhere. Showing the latest.'
							: problem.status === 422
								? problem.message
								: "Couldn't save Apple Health settings. Try again."
				})
			}
		)
};
