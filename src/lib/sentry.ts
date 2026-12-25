import * as Sentry from '@sentry/react';
import { version } from '../../package.json';
import { AUTO_REPORTS_STORAGE_KEY, readStoredJson, writeStoredString } from './local-storage';
import { isWindows } from './platform';

// Sentry is opt-in via a build-time env var. A DSN is safe to embed in the
// shipped binary (it only permits *sending* events, not reading them), but we
// still keep it out of source so forks/CI can inject their own. When the DSN is
// absent (local dev without a `.env.local`, say) every helper below is a no-op,
// so nothing breaks and no events are sent.
const dsn = import.meta.env.VITE_SENTRY_DSN as string | undefined;

/** False in a build without a DSN: nothing can be sent from it. */
export const isReportingAvailable = Boolean(dsn);

export const APP_VERSION = version;
export const PLATFORM = isWindows ? 'Windows' : navigator.userAgent.includes('Mac') ? 'macOS' : 'Linux';

/** Read on every error, so the switch takes effect at once and before any React store loads. */
export const isAutoReportingEnabled = (): boolean => readStoredJson(AUTO_REPORTS_STORAGE_KEY) !== false;

export const setAutoReportingEnabled = (enabled: boolean): void =>
	writeStoredString(AUTO_REPORTS_STORAGE_KEY, JSON.stringify(enabled));

// Deep enough for any event; past it a value is dropped rather than sent unscrubbed.
const MAX_SCRUB_DEPTH = 12;

const mapStrings = (value: unknown, transform: (text: string) => string, depth = 0): unknown => {
	if (typeof value === 'string') return transform(value);
	if (!value || typeof value !== 'object') return value;
	if (depth >= MAX_SCRUB_DEPTH) return undefined;
	if (Array.isArray(value)) return value.map((item) => mapStrings(item, transform, depth + 1));
	return Object.fromEntries(
		Object.entries(value).map(([key, item]) => [transform(key), mapStrings(item, transform, depth + 1)]),
	);
};

// Error messages and breadcrumbs carry server directories and Java paths, which
// include the OS account name (`C:\Users\<name>`, `/home/<name>`). Replace it.
// A name with spaces is taken whole when a path separator or quote follows it,
// and otherwise with the capitalized words after it ("John Smith").
const HOME_DIR_PATTERN =
	/([A-Za-z]:[\\/]+[Uu]sers[\\/]+|\/home\/|\/Users\/)(?:[^\\/"\n\r\t:*?<>|]+(?=[\\/"'])|[^\\/"'\s:]+(?: [A-Z][^\\/"'\s:]*)*)/g;

export const scrubHomeDirs = <T,>(value: T): T =>
	mapStrings(value, (text) => text.replace(HOME_DIR_PATTERN, '$1~')) as T;

// Error text written by the app or a server can quote an address or a password.
// Loopback and 0.0.0.0 say nothing about the user, so they stay.
const IPV4_PATTERN = /\b(?!127\.|0\.0\.0\.0)(?:\d{1,3}\.){3}\d{1,3}\b/g;
// Anything with enough colons; `hideIpv6` tells an address from a time or a line number.
// No lookbehind: older WebKitGTK versions refuse to load a script that has one.
const IPV6_CANDIDATE = /(^|[^\w:.])((?:[\da-f]{0,4}:){2,7}(?:(?:\d{1,3}\.){3}\d{1,3}|[\da-f]{0,4}))(?![\w:])/gi;

const hideIpv6 = (match: string, before: string, address: string): string => {
	const isShortened = address.includes('::');
	const groups = address.split(':').length + (address.includes('.') ? 1 : 0);
	const isLocal = address === '::' || address === '::1';
	return !isLocal && (isShortened || groups === 8) ? `${before}<ip>` : match;
};

const SECRET_PATTERN = /((?:password|secret|token)["']?\s*[=:]\s*["']?)[^\s"',}]+/gi;

/** Exported for the tests. */
export const redact = <T,>(value: T): T =>
	mapStrings(value, (text) =>
		text.replace(SECRET_PATTERN, '$1<hidden>').replace(IPV6_CANDIDATE, hideIpv6).replace(IPV4_PATTERN, '<ip>'),
	) as T;

const sanitizeError = (event: Sentry.ErrorEvent): Sentry.ErrorEvent => {
	// The metadata holds the SDK's own objects, none of which are sent as they are.
	const { sdkProcessingMetadata, ...clean } = event;
	if (clean.extra) {
		// The SDK copies callback arguments and rejected objects here, whole.
		const extra = { ...clean.extra };
		delete extra.arguments;
		delete extra.__serialized__;
		clean.extra = redact(extra);
	}
	if (clean.message) clean.message = redact(clean.message);
	if (clean.breadcrumbs) clean.breadcrumbs = redact(clean.breadcrumbs);
	if (clean.exception?.values) {
		clean.exception = {
			values: clean.exception.values.map((item) => (item.value ? { ...item, value: redact(item.value) } : item)),
		};
	}
	return { ...scrubHomeDirs(clean), sdkProcessingMetadata };
};

/**
 * A user's report carries what they typed, the app version and the platform, and
 * none of what the SDK adds on its own (breadcrumbs, page address, user agent,
 * locale). `beforeSend` never runs for feedback, so this is an event processor.
 */
const sanitizeFeedback = (event: Sentry.Event): Sentry.Event => {
	const feedback = event.contexts?.feedback ?? {};
	const message = typeof feedback.message === 'string' ? scrubHomeDirs(feedback.message) : feedback.message;
	return {
		type: event.type,
		event_id: event.event_id,
		timestamp: event.timestamp,
		level: event.level,
		platform: event.platform,
		environment: event.environment,
		release: event.release,
		sdk: event.sdk,
		tags: event.tags,
		// The email is left as typed: the user gave it to be answered.
		contexts: { feedback: { ...feedback, message } },
	};
};

// The quota is shared by every install: each distinct error goes out once per
// run of the app, and a run sends only so many.
export const MAX_ERRORS_PER_RUN = 20;
const sentSignatures = new Set<string>();

const errorSignature = (event: Sentry.ErrorEvent): string => {
	const values = event.exception?.values;
	const error = values?.[values.length - 1];
	const frames = error?.stacktrace?.frames;
	const frame = frames?.[frames.length - 1];
	// Numbers vary between repeats (ports, ids, sizes).
	const text = (error?.value ?? event.message ?? '').replace(/\d+/g, '#');
	return `${error?.type}|${text}|${frame?.filename}:${frame?.lineno}:${frame?.colno}`;
};

const limitRepeats = (event: Sentry.ErrorEvent): Sentry.ErrorEvent | null => {
	const signature = errorSignature(event);
	if (sentSignatures.has(signature) || sentSignatures.size >= MAX_ERRORS_PER_RUN) return null;
	sentSignatures.add(signature);
	return event;
};

// Replaced or dropped: the console and DOM breadcrumbs would attach console
// output and element labels (which name servers), sessions would report every
// page visit, and the culture context adds the locale and time zone.
const DROPPED_INTEGRATIONS = ['Breadcrumbs', 'BrowserSession', 'CultureContext'];

/**
 * Initialise error reporting. Call once, as early as possible, before the app
 * renders. Safe to call when no DSN is configured (does nothing). `transport`
 * is for tests.
 */
export function initSentry(transport?: Sentry.BrowserOptions['transport']): void {
	if (!isReportingAvailable) {
		if (import.meta.env.DEV) {
			console.info('[sentry] VITE_SENTRY_DSN not set, so error reporting is disabled.');
		}
		return;
	}

	Sentry.init({
		dsn,
		release: `mserve@${APP_VERSION}`,
		// Tag events with dev/production so local noise can be filtered out.
		environment: import.meta.env.MODE,
		// Lightweight: crash/error reporting only. No performance tracing or
		// session replay — those add bundle weight and network chatter we don't
		// need for "simple tracking".
		tracesSampleRate: 0,
		// This app has no user accounts; don't collect IPs or other PII.
		sendDefaultPii: false,
		sendClientReports: false,
		maxValueLength: 1000,
		...(transport && { transport }),
		integrations: (defaults) => [
			...defaults.filter(({ name }) => !DROPPED_INTEGRATIONS.includes(name)),
			Sentry.breadcrumbsIntegration({ console: false, dom: false }),
			{
				name: 'MserveFeedbackPrivacy',
				processEvent: (event) => (event.type === 'feedback' ? sanitizeFeedback(event) : event),
			},
		],
		beforeSend: (event) => (isAutoReportingEnabled() ? limitRepeats(sanitizeError(event)) : null),
		beforeBreadcrumb: (breadcrumb) => scrubHomeDirs(redact(breadcrumb)),
	});
}

/**
 * Manually report a caught error (the React error boundary uses this). No-op
 * when Sentry is disabled, and dropped when automatic reports are off.
 */
export function reportError(error: unknown, context?: Record<string, unknown>): void {
	if (!isReportingAvailable) return;
	Sentry.captureException(error, context ? { extra: context } : undefined);
}

export type UserReport = { kind: 'bug' | 'feedback'; message: string; email?: string };
export type UserReportResult = 'sent' | 'rate-limited' | 'failed';

export const SEND_TIMEOUT_MS = 30_000;

/**
 * Sends a report the user wrote, whatever the automatic reports setting says.
 * `captureFeedback` only queues it, so this waits for the transport's answer:
 * a network failure or a rate limit it is already backing off from comes back
 * with no status code, and an event dropped on the way out never answers.
 */
export function sendUserReport({ kind, message, email }: UserReport): Promise<UserReportResult> {
	const client = Sentry.getClient();
	if (!client) return Promise.resolve('failed');

	return new Promise((resolve) => {
		let eventId = '';
		const finish = (result: UserReportResult) => {
			clearTimeout(timer);
			unsubscribe();
			resolve(result);
		};
		const unsubscribe = client.on('afterSendEvent', (event, response) => {
			if (event.event_id !== eventId) return;
			const status = response?.statusCode;
			if (status && status >= 200 && status < 300) finish('sent');
			else finish(status === 429 ? 'rate-limited' : 'failed');
		});
		const timer = setTimeout(() => finish('failed'), SEND_TIMEOUT_MS);
		eventId = Sentry.captureFeedback({ message, email, tags: { report: kind, platform: PLATFORM } });
	});
}
