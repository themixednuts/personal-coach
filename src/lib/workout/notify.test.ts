/** Where notifications can work, what a browser is called, and when a screen speaks up. */
import { assert, describe, it } from '@effect/vitest';
import { browserName, dueSoon, whyNot, type Browser } from './notify.js';

const iphone =
	'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1';
const mac =
	'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15';
const chrome =
	'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36';
const able: Browser = {
	userAgent: iphone,
	touch: true,
	secure: true,
	notifications: true,
	push: true,
	installed: true,
	blocked: false
};

describe('whyNot', () => {
	it('is nothing in the Home Screen app and in a browser on a computer', () => {
		assert.isNull(whyNot(able));
		assert.isNull(whyNot({ ...able, userAgent: chrome, touch: false, installed: false }));
	});

	it('sends a Safari tab on an iPhone or iPad to the Home Screen', () => {
		const tab = { ...able, notifications: false, installed: false };
		assert.include(whyNot(tab) ?? '', 'On an iPhone');
		assert.include(whyNot({ ...tab, userAgent: mac }) ?? '', 'On an iPad');
	});

	it('says what stands in the way elsewhere', () => {
		assert.include(whyNot({ ...able, secure: false, notifications: false }) ?? '', 'https');
		assert.include(whyNot({ ...able, push: false }) ?? '', "can't get");
		assert.include(whyNot({ ...able, blocked: true }) ?? '', "iPhone's Settings");
		assert.include(whyNot({ ...able, userAgent: chrome, blocked: true }) ?? '', 'for this site');
	});
});

describe('browserName', () => {
	it('names the device, or the browser and its system', () => {
		assert.strictEqual(browserName({ userAgent: iphone, touch: true }), 'iPhone');
		assert.strictEqual(browserName({ userAgent: mac, touch: true }), 'iPad');
		assert.strictEqual(browserName({ userAgent: mac, touch: false }), 'Safari on Mac');
		assert.strictEqual(browserName({ userAgent: chrome, touch: false }), 'Chrome on Windows');
		assert.strictEqual(
			browserName({ userAgent: `${chrome} Edg/147.0.0.0`, touch: true }),
			'Edge on Windows'
		);
		assert.strictEqual(browserName({ userAgent: '', touch: false }), 'Browser');
	});
});

describe('dueSoon', () => {
	const at = (time: string) => Date.parse(`2027-03-03T${time}Z`);
	const live = {
		rest: { startedAt: '2027-03-03T15:32:00Z', seconds: 60 },
		pause: null,
		pausesAt: '2027-03-03T15:38:00Z',
		lastSetAt: '2027-03-03T15:32:00Z',
		next: null
	};

	it('is the last 20 seconds before a rest is over or the workout pauses', () => {
		assert.isFalse(dueSoon(live, at('15:32:39')));
		assert.isTrue(dueSoon(live, at('15:32:40')));
		assert.isFalse(dueSoon(live, at('15:33:00')));
		assert.isTrue(dueSoon(live, at('15:37:50')));
		assert.isFalse(dueSoon({ ...live, rest: null }, at('15:32:50')));
	});

	it('is never in a paused or finished workout', () => {
		const pause = { at: '2027-03-03T15:32:30Z', byItself: false, left: false, idleSec: null };
		assert.isFalse(dueSoon({ ...live, pause }, at('15:32:50')));
		assert.isFalse(dueSoon(null, at('15:32:50')));
	});
});
