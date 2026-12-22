/**
 * WebMCP adapter (tech design §5.2): the agent-exposed actions as `document.modelContext` tools.
 * Nothing here decides anything: schema, tier and confirmation come from the action layer
 * (`ActionExecutor` with origin `webmcp`), so a browser agent gets exactly the rules every other
 * caller gets. Owner-only actions are never registered.
 */
import { actions, jsonSchema, type ActionName } from '#lib/actions/catalog.js';
import type { ActionContext, Executor } from '#lib/actions/executor.js';
import type { ModelContextTool } from './detect.js';

export function buildTools(
	names: readonly ActionName[],
	context: ActionContext,
	executor: Executor
): ModelContextTool[] {
	return names
		.filter((name) => actions[name].exposure === 'agents')
		.map((name) => {
			const spec = actions[name];
			const write = spec.tier !== 'read';
			return {
				name,
				title: spec.title,
				description: spec.description,
				inputSchema: jsonSchema(spec.input),
				outputSchema: jsonSchema(spec.output),
				annotations: {
					readOnlyHint: !write,
					...(write ? { consequentialHint: true } : {}),
					...(spec.untrusted ? { untrustedContentHint: true } : {})
				},
				async execute(input, options) {
					const reply = await executor.run(name, input, {
						origin: 'webmcp',
						context,
						signal: options?.signal
					});
					// Undo is the owner's (a toast); the agent gets the result.
					const { undo: _undo, ...result } = reply;
					return result;
				}
			};
		});
}
