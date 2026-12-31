/** When the owner hears that the live timer runs low or doesn't work. */
import { assert, describe, it } from '@effect/vitest';
import { timerNote } from './lock-screen.js';

const timer = {
	on: true,
	addedAt: '2031-03-12T17:40:16.000Z',
	lastSentAt: null,
	problem: null,
	used: 12,
	limit: 250,
	simpleFrom: 30,
	resetsOn: '2031-04-01'
};
const note = (change: Partial<Parameters<typeof timerNote>[0]>) =>
	timerNote({ ...timer, ...change });

describe('timerNote', () => {
	it('is quiet while there are enough updates', () => {
		assert.isNull(note({}));
		assert.isNull(note({ used: 189 }));
		assert.isNull(note({ used: 5000, limit: null }));
	});

	it('says so before it shows less, then why it does, then that it stopped', () => {
		assert.include(note({ used: 190 }) ?? '', 'From 220 on, until Apr 1,');
		assert.include(note({ used: 220 }) ?? '', 'Until Apr 1 it only shows');
		assert.include(note({ used: 250 }) ?? '', 'comes back on Apr 1');
	});

	it('names what is wrong with it', () => {
		assert.include(note({ problem: 'refused' }) ?? '', 'a new one');
		assert.strictEqual(note({ problem: 'failed' }), "The last update didn't reach PushWard.");
	});
});
