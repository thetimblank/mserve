import * as Sentry from '@sentry/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { version } from '../../package.json';
import { redact, scrubHomeDirs } from './sentry';

describe('scrubHomeDirs', () => {
	it('replaces the account name in Windows, Linux and macOS home paths', () => {
		const event = {
			message: 'Failed to read C:\\Users\\alex\\mserve\\servers\\survival\\mserve.json',
			extra: { java: '/home/alex/.jdks/temurin-21/bin/java', mac: '/Users/alex/servers' },
		};
		expect(scrubHomeDirs(event)).toEqual({
			message: 'Failed to read C:\\Users\\~\\mserve\\servers\\survival\\mserve.json',
			extra: { java: '/home/~/.jdks/temurin-21/bin/java', mac: '/Users/~/servers' },
		});
	});

	it('leaves other paths alone', () => {
		expect(scrubHomeDirs({ message: 'D:\\servers\\lobby' })).toEqual({ message: 'D:\\servers\\lobby' });
	});

	it('replaces the whole of an account name with spaces or an apostrophe', () => {
		expect(scrubHomeDirs('C:\\Users\\Alex Smith\\mserve')).toBe('C:\\Users\\~\\mserve');
		expect(scrubHomeDirs("open \"c:/users/O'Brien\" failed")).toBe('open "c:/users/~" failed');
		expect(scrubHomeDirs('/home/alex is missing\nsee /var/log')).toBe('/home/~ is missing\nsee /var/log');
		// Nothing after the name to mark where it ends.
		expect(scrubHomeDirs('no access to C:\\Users\\John Smith')).toBe('no access to C:\\Users\\~');
		expect(scrubHomeDirs('/home/alex: permission denied')).toBe('/home/~: permission denied');
	});
});

describe('redact', () => {
	it.each([
		['refused 2001:db8::5', 'refused <ip>'],
		['[2001:db8::5]:25565 timed out', '[<ip>]:25565 timed out'],
		['at 2001:0db8:85a3:0000:0000:8a2e:0370:7334.', 'at <ip>.'],
		['fe80::1%eth0, ::ffff:203.0.113.7', '<ip>%eth0, <ip>'],
		['server-ip=2a00:1450::', 'server-ip=<ip>'],
		['203.0.113.7:25565', '<ip>:25565'],
	])('hides the address in "%s"', (text, expected) => {
		expect(redact(text)).toBe(expected);
	});

	it.each([
		'[12:34:56] Done (3.2s)!',
		'listening on [::1]:25565 and [::]:25565',
		'std::fs::read failed in mserve_lib::app::support',
		'http://tauri.localhost/assets/main.js:12:34',
		'at main.js:12:34 (12:34)',
		'mac aa:bb:cc:dd:ee:ff',
		'2026-12-25T06:05:01Z',
	])('leaves "%s" alone', (text) => {
		expect(redact(text)).toBe(text);
	});
});

// Sent envelopes go to a mocked request function behind the SDK's own transport,
// so its rate limiting and error handling run and nothing leaves the machine.
describe('reporting with a DSN', () => {
	type Response = {
		statusCode: number;
		headers?: { 'x-sentry-rate-limits': string | null; 'retry-after': string | null };
	};

	const requests: string[] = [];
	let respond: () => Promise<Response>;
	let sentry: typeof import('./sentry');

	const transport: Sentry.BrowserOptions['transport'] = (options) =>
		Sentry.createTransport(options, (request) => {
			requests.push(String(request.body));
			return respond();
		});

	/** A fresh launch: the flood guard and the transport's rate limits start empty. */
	const launch = async () => {
		vi.resetModules();
		sentry = await import('./sentry');
		sentry.initSentry(transport);
	};

	const sentEvents = async () => {
		await Sentry.flush(1000);
		return requests.map((body) => JSON.parse(body.split('\n')[2]));
	};

	beforeEach(async () => {
		requests.length = 0;
		respond = async () => ({ statusCode: 200 });
		localStorage.clear();
		Sentry.getIsolationScope().clear();
		Sentry.getCurrentScope().clear();
		vi.stubEnv('VITE_SENTRY_DSN', 'https://public@o0.ingest.sentry.io/1');
		await launch();
	});

	afterEach(() => vi.unstubAllEnvs());

	it('sends nothing on its own at launch', async () => {
		expect(await sentEvents()).toEqual([]);
	});

	it('tags an error with the release and keeps private data off it', async () => {
		const button = document.body.appendChild(document.createElement('button'));
		button.setAttribute('aria-label', 'Stop Survival');
		button.click();
		console.log('[Server] console-line-of-Survival');

		sentry.reportError(
			new Error('C:\\Users\\alex\\x refused 203.0.113.7, rcon.password=hunter2 (local 127.0.0.1)'),
		);
		const [event] = await sentEvents();

		expect(event.release).toBe(`mserve@${version}`);
		expect(event.exception.values[0].value).toBe(
			'C:\\Users\\~\\x refused <ip>, rcon.password=<hidden> (local 127.0.0.1)',
		);
		expect(requests[0]).not.toMatch(/Survival|hunter2|alex|203\.0\.113\.7/);
		expect(event.contexts.culture).toBeUndefined();
		button.remove();
	});

	it('drops a rejected object the SDK would attach whole', async () => {
		Sentry.captureException({ serverName: 'Survival', password: 'hunter2' });
		await sentEvents();

		expect(requests).toHaveLength(1);
		expect(requests[0]).not.toMatch(/Survival|hunter2/);
	});

	it("sends a user's report with only what they typed, the version and the platform", async () => {
		sentry.reportError(new Error('earlier failure in Survival'));
		Sentry.addBreadcrumb({ message: 'breadcrumb-about-Survival' });
		requests.length = 0;
		await Sentry.flush(1000);
		requests.length = 0;

		const result = await sentry.sendUserReport({
			kind: 'bug',
			message: 'It broke in /home/alex/servers',
			email: 'alex@example.com',
		});
		const [event] = await sentEvents();

		expect(result).toBe('sent');
		expect(event.type).toBe('feedback');
		expect(event.release).toBe(`mserve@${version}`);
		expect(event.tags).toEqual({ report: 'bug', platform: sentry.PLATFORM });
		expect(event.contexts.feedback).toEqual({
			message: 'It broke in /home/~/servers',
			contact_email: 'alex@example.com',
		});
		expect(Object.keys(event.contexts).sort()).toEqual(['feedback', 'trace']);
		for (const key of ['breadcrumbs', 'request', 'user', 'extra']) expect(event[key]).toBeUndefined();
		expect(requests[0]).not.toMatch(/Survival/);
	});

	it('stops automatic reports at once and at the next launch, but not reports sent by hand', async () => {
		sentry.setAutoReportingEnabled(false);
		sentry.reportError(new Error('while switched off'));
		expect(await sentEvents()).toEqual([]);

		await launch();
		sentry.reportError(new Error('after a restart'));
		expect(await sentEvents()).toEqual([]);

		expect(await sentry.sendUserReport({ kind: 'feedback', message: 'still works' })).toBe('sent');

		sentry.setAutoReportingEnabled(true);
		requests.length = 0;
		sentry.reportError(new Error('switched back on'));
		expect(await sentEvents()).toHaveLength(1);
	});

	it('sends a repeating error once', async () => {
		for (let port = 25565; port < 25600; port++) {
			sentry.reportError(new Error(`port ${port} is taken`));
		}
		expect(await sentEvents()).toHaveLength(1);
	});

	it('caps how many different errors one run sends', async () => {
		for (let index = 0; index < sentry.MAX_ERRORS_PER_RUN + 10; index++) {
			sentry.reportError(new Error(`failure ${'x'.repeat(index + 1)}`));
		}
		expect(await sentEvents()).toHaveLength(sentry.MAX_ERRORS_PER_RUN);
	});

	it.each([
		['offline or blocked', () => Promise.reject(new TypeError('Failed to fetch'))],
		['refused', async () => ({ statusCode: 403 })],
		['a server error', async () => ({ statusCode: 500 })],
	])('reports a send that was %s as failed', async (_case, response) => {
		respond = response;
		expect(await sentry.sendUserReport({ kind: 'bug', message: 'hello' })).toBe('failed');
	});

	it('reports a rate limit, and the sends held back by it, as not sent', async () => {
		respond = async () => ({ statusCode: 429, headers: { 'x-sentry-rate-limits': null, 'retry-after': '60' } });
		expect(await sentry.sendUserReport({ kind: 'bug', message: 'first' })).toBe('rate-limited');

		respond = async () => ({ statusCode: 200 });
		expect(await sentry.sendUserReport({ kind: 'bug', message: 'second' })).toBe('failed');
		expect(requests).toHaveLength(1);
	});
});
