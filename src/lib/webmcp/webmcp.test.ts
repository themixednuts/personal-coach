/**
 * The WebMCP adapter (tech design §5.4): tools mirror the action catalog, with hints that match
 * each action's tier, and the layout's literal list is exactly the global actions.
 */
import { assert, describe, it } from '@effect/vitest';
import { actionNames, actions, agentActions, globalActions } from '#lib/actions/catalog.js';
import { createExecutor } from '#lib/actions/executor.js';
import { buildTools } from './adapter.js';
import { globalToolNames } from './use.svelte.js';

const executor = createExecutor({
	call: async () => ({ ok: true, message: 'Done.', undo: { tool: 'x', input: {}, label: 'Undo' } }),
	confirm: async () => true,
	done: () => {},
	newId: () => '6f2b7d4e-1c2a-4b8e-9f00-aa11bb22cc33'
});
const tools = Object.fromEntries(buildTools(actionNames, {}, executor).map((t) => [t.name, t]));

describe('WebMCP adapter', () => {
	it('the layout registers exactly the global actions', () => {
		assert.deepStrictEqual([...globalToolNames].sort(), [...globalActions].sort());
	});

	it('owner-only actions are never registered', () => {
		assert.deepStrictEqual(Object.keys(tools).sort(), [...agentActions].sort());
	});

	it('reads are read-only; writes are consequential and take a requestId; untrusted output is marked', () => {
		for (const name of agentActions) {
			const tool = tools[name];
			const write = actions[name].tier !== 'read';
			assert.strictEqual(tool.annotations?.readOnlyHint, !write, name);
			if (write) {
				assert.isTrue(tool.annotations?.consequentialHint, name);
				assert.property((tool.inputSchema as { properties: object }).properties, 'requestId', name);
			}
			assert.strictEqual(!!tool.annotations?.untrustedContentHint, actions[name].untrusted, name);
			assert.strictEqual(
				(tool.inputSchema as { additionalProperties?: boolean }).additionalProperties,
				false,
				name
			);
		}
	});

	it('the agent gets the result, never the Undo meant for the owner', async () => {
		const result = (await tools.log_body_weight.execute({ weightLb: 180 })) as Record<
			string,
			unknown
		>;
		assert.isTrue(result.ok as boolean);
		assert.notProperty(result, 'undo');
	});
});
