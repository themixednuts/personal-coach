/**
 * Drift gate against coach-core's action registry (tech-design-voice §2.1, task VA-1/VA-3):
 * `cargo run -p coach-core --bin emit-actions` writes `contracts/actions.schema.json`, and every
 * agent action's Effect Schema here must match it: same fields, required set, enums and bounds.
 * Skipped (not passed) until the server checks that file in with its actions (the current file
 * is an empty placeholder).
 *
 * Normalization ("the wire form"):
 * - a write's `requestId` counts as required (the executor and `invokeAction` always fill it;
 *   agents may leave it out of their own input);
 * - descriptions and titles are ignored; only the contract is compared.
 * Rust-only actions waiting for their web mirror (Money, tier-4 drafts) are listed, not failed.
 */
import { assert, describe, it } from '@effect/vitest';
import { actionNames, actions, jsonSchema, type ActionName } from './catalog.js';

type Json = Record<string, unknown>;

const emitted = import.meta.glob<Json>('/contracts/actions.schema.json', {
	eager: true,
	import: 'default'
})['/contracts/actions.schema.json'];

/** The Rust registry's tools, by name, whatever the document's top-level layout. */
function rustTools(doc: Json): Map<string, Json> {
	const tools = new Map<string, Json>();
	const add = (name: unknown, schema: unknown) => {
		if (typeof name === 'string' && schema && typeof schema === 'object')
			tools.set(name, schema as Json);
	};
	const list = (doc.actions ?? doc.tools) as unknown;
	if (Array.isArray(list))
		for (const entry of list as Json[])
			add(entry.name, entry.inputSchema ?? entry.input ?? entry.schema);
	else if (list && typeof list === 'object')
		for (const [name, entry] of Object.entries(list as Json))
			add(name, (entry as Json).inputSchema ?? (entry as Json).input ?? entry);
	const defs = (doc.$defs ?? doc.definitions) as Json | undefined;
	if (!tools.size && defs) for (const [name, schema] of Object.entries(defs)) add(name, schema);
	return tools;
}

/** The web schema less the fields coach-core hasn't added yet. */
const withoutAhead = (name: string, schema: Json): Json => {
	const ahead = webAhead.fields[name];
	if (!ahead) return schema;
	const props = { ...(schema.properties as Json) };
	for (const field of ahead) delete props[field];
	return {
		...schema,
		properties: props,
		required: ((schema.required as string[] | undefined) ?? []).filter((f) => !ahead.includes(f))
	};
};

const bounds = [
	'minimum',
	'maximum',
	'exclusiveMinimum',
	'exclusiveMaximum',
	'multipleOf',
	'minLength',
	'maxLength',
	'pattern',
	'enum',
	'const',
	'format'
];

/** Field → its contract (type, enum, bounds), recursively, plus the required set. */
function normalize(schema: Json, write = false): Json {
	const props = (schema.properties ?? {}) as Record<string, Json>;
	const required = new Set((schema.required as string[] | undefined) ?? []);
	if (write && 'requestId' in props) required.add('requestId');
	const field = (s: Json): Json => {
		const variant = (s.anyOf ?? s.oneOf) as Json[] | undefined;
		if (variant)
			return {
				anyOf: variant
					.map(field)
					.map((v) => JSON.stringify(v))
					.sort()
			};
		const out: Json = { type: s.type };
		// `format: uuid` is the contract; Effect also spells it out as a pattern.
		const uuid = s.format === 'uuid';
		// Effect states an integer's safe range; Rust leaves it implicit.
		const implicit = (key: string) =>
			(key === 'maximum' && s[key] === Number.MAX_SAFE_INTEGER) ||
			(key === 'minimum' && s[key] === Number.MIN_SAFE_INTEGER);
		for (const key of bounds)
			if (key in s && !(uuid && key === 'pattern') && !implicit(key))
				out[key] = Array.isArray(s[key]) ? [...(s[key] as unknown[])].sort() : s[key];
		if (s.type === 'object') return { ...out, ...normalize(s) };
		if (s.type === 'array' && s.items) out.items = field(s.items as Json);
		return out;
	};
	return {
		fields: Object.fromEntries(
			Object.entries(props)
				.map(([k, v]) => [k, field(v)])
				.sort(([a], [b]) => String(a).localeCompare(String(b)))
		),
		required: [...required].sort(),
		additionalProperties: schema.additionalProperties ?? true
	};
}

/**
 * Web-ahead: actions and fields the web added that coach-core's registry doesn't list yet. Tell
 * the server session; drop each entry once `emit-actions` has it. Empty since 10 Dec (2B): the
 * registry has the four Wave 2A owner actions and `add_pantry_item.price`.
 */
const webAhead = {
	actions: new Set<string>(),
	fields: {} as Record<string, string[]>
};

/** Rust-only names that wait for their web mirror; anything else Rust-only fails. */
const pending = new Set([
	'get_budget_month',
	'list_budget_transactions',
	'add_transaction',
	'assign_money',
	'move_money',
	'review_cooking_estimate',
	'propose_grocery_price_observation'
]);

const tools = emitted ? rustTools(emitted) : new Map<string, Json>();

// The checked-in placeholder (`{}`) has no actions yet: that counts as not emitted.
describe.skipIf(tools.size === 0)(
	'action registry matches coach-core (contracts/actions.schema.json)',
	() => {
		for (const name of actionNames)
			it(name, () => {
				if (webAhead.actions.has(name) && !tools.has(name)) return;
				const rust = tools.get(name);
				assert.isDefined(rust, `${name} is in the web catalog but not in coach-core's registry`);
				const write = actions[name as ActionName].tier !== 'read';
				assert.deepStrictEqual(
					normalize(withoutAhead(name, jsonSchema(actions[name].input)), write),
					normalize(rust!, write)
				);
			});

		it('every coach-core action has a web mirror (or is waiting for one)', () => {
			const missing = [...tools.keys()].filter(
				(name) => !(actionNames as readonly string[]).includes(name) && !pending.has(name)
			);
			assert.deepStrictEqual(missing, []);
		});
	}
);
