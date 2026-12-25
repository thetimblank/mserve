/**
 * Start-failure recovery, shared by the server page (`useServerRuntime`) and the
 * app-wide `ServerRuntimeMonitor` so a server recovers the same way wherever it
 * was started:
 *
 *  - a jar that rejects `--nogui`: switch it to bare `nogui` in mserve.json and
 *    retry once; if that is rejected too, drop the flag and retry once more;
 *  - a wrong-Java boot failure (automatic Java only): step down to the next
 *    installed runtime, then offer to download the recommended one, once;
 *  - pin the Java a step-down found, so the next start is instant.
 *
 * Console lines only flag the cause ({@link noteRecoveryOutput}); recovery acts
 * on the authoritative `crashed` state ({@link recoverFromBootCrash}), so a
 * server that merely warns and keeps running is left alone. It can wait (for the
 * startup Java scan or a download), so anything that makes the retry moot, such
 * as a stop or a newer start, must call {@link cancelBootRecovery}.
 */
import type { Server, ServerUpdate } from '@/data/servers';
import { planJavaFallback, resolveServerJavaExecutable } from '@/lib/java-resolution';
import type { JavaRuntimeInfo } from '@/lib/java-runtime-service';
import {
	hasDashedNoguiFlag,
	hasNoguiFlag,
	setServerCustomFlags,
	stripNoguiFlags,
	toBareNoguiFlags,
} from '@/lib/server-flags-service';
import { getErrorMessage, isJavaVersionError, isNoguiUnsupportedError } from '@/lib/utils';

/** Per-server bookkeeping for one start cycle (create a fresh one per start). */
export type StartRecovery = {
	everRunning: boolean;
	javaErrorFlagged: boolean;
	noguiErrorFlagged: boolean;
	noguiBareAttempted: boolean;
	noguiStripAttempted: boolean;
	javaDownloadOffered: boolean;
	attemptedMajors: number[];
	didFallback: boolean;
	/** The Java executable the current attempt was started with; `null` for a start nobody recorded (e.g. a wake). */
	executable: string | null;
};

type RecoveryServer = Pick<Server, 'id' | 'directory' | 'provider' | 'java_installation' | 'custom_flags'>;

export type RecoveryEnvironment = {
	globalDefault: string;
	/** The installed runtimes, once a detection in flight is done. */
	waitForRuntimes: () => Promise<JavaRuntimeInfo[]>;
	/** Offers to download a Java major; resolves `null` when the user declines. */
	ensureJava: (majorVersion: number) => Promise<JavaRuntimeInfo | null>;
	updateServer: (id: string, update: ServerUpdate) => void;
	/** A progress line for the user (terminal line or toast). */
	report: (message: string) => void;
};

export type RecoveryOutcome =
	| { kind: 'retry'; executablePath: string }
	| { kind: 'none' }
	| { kind: 'cancelled' }
	| { kind: 'failed'; message: string };

export const createStartRecovery = (
	executable: string | null = null,
	majorVersion: number | null = null,
): StartRecovery => ({
	everRunning: false,
	javaErrorFlagged: false,
	noguiErrorFlagged: false,
	noguiBareAttempted: false,
	noguiStripAttempted: false,
	javaDownloadOffered: false,
	attemptedMajors: majorVersion == null ? [] : [majorVersion],
	didFallback: false,
	executable,
});

const hasPinnedJava = (server: RecoveryServer) => (server.java_installation ?? '').trim() !== '';

/** Flags a boot failure's cause from one (ANSI-stripped) console line. */
export const noteRecoveryOutput = (recovery: StartRecovery, server: RecoveryServer, line: string) => {
	if (recovery.everRunning) return;
	// The jar rejects the flag whatever Java runs it, so this ignores a pin.
	if (isNoguiUnsupportedError(line)) recovery.noguiErrorFlagged = true;
	// A pinned Java is the user's explicit choice: never step it down.
	if (!hasPinnedJava(server) && isJavaVersionError(line)) recovery.javaErrorFlagged = true;
};

/**
 * A run that ended before the server came up, after printing a cause recovery
 * can act on, yet isn't `crashed`: some launchers exit with 0. A stop the user
 * asked for also ends `offline`, and is never a failed boot.
 */
export const hasFlaggedBootFailure = (
	recovery: StartRecovery,
	exit: { exitCode: number | null; stopRequested: boolean },
) =>
	!exit.stopRequested &&
	exit.exitCode === 0 &&
	!recovery.everRunning &&
	(recovery.javaErrorFlagged || recovery.noguiErrorFlagged);

/**
 * Records that the server came up. Returns the executable to pin when a
 * step-down was needed to find it, otherwise `null`.
 */
export const noteRecoveryOnline = (recovery: StartRecovery, server: RecoveryServer): string | null => {
	const pin = recovery.didFallback && !hasPinnedJava(server) ? recovery.executable : null;
	recovery.everRunning = true;
	recovery.javaErrorFlagged = false;
	recovery.noguiErrorFlagged = false;
	recovery.didFallback = false;
	recovery.attemptedMajors = [];
	return pin;
};

/** Recoveries still deciding, by server id. */
const pendingRecoveries = new Map<string, AbortController>();

/**
 * Drops a recovery that hasn't retried yet. Returns whether there was one, in
 * which case the server has no process: it crashed and wasn't started again.
 */
export const cancelBootRecovery = (serverId: string): boolean => {
	pendingRecoveries.get(serverId)?.abort();
	return pendingRecoveries.delete(serverId);
};

/**
 * Decides how to recover a run that ended in `crashed`. `retry` means start
 * again with `executablePath`; `none` means surface the crash; `failed` means
 * recovery was attempted but can't continue (show `message`); `cancelled` means
 * {@link cancelBootRecovery} was called meanwhile, so leave the server alone.
 */
export const recoverFromBootCrash = async (
	recovery: StartRecovery,
	server: RecoveryServer,
	env: RecoveryEnvironment,
): Promise<RecoveryOutcome> => {
	cancelBootRecovery(server.id);
	const pending = new AbortController();
	pendingRecoveries.set(server.id, pending);
	try {
		const outcome = await decideRecovery(recovery, server, env, pending.signal);
		return pending.signal.aborted ? { kind: 'cancelled' } : outcome;
	} finally {
		if (!pending.signal.aborted) pendingRecoveries.delete(server.id);
	}
};

const decideRecovery = async (
	recovery: StartRecovery,
	server: RecoveryServer,
	env: RecoveryEnvironment,
	signal: AbortSignal,
): Promise<RecoveryOutcome> => {
	if (recovery.everRunning) return { kind: 'none' };

	const flags = server.custom_flags ?? [];
	// Two steps, each at most once per chain: `--nogui` becomes bare `nogui`,
	// and only if that fails too is the flag dropped.
	const noguiStep =
		!recovery.noguiErrorFlagged || !hasNoguiFlag(flags)
			? null
			: !recovery.noguiBareAttempted && hasDashedNoguiFlag(flags)
				? 'bare'
				: !recovery.noguiStripAttempted
					? 'strip'
					: null;
	const javaStep = recovery.javaErrorFlagged && !hasPinnedJava(server);
	if (!noguiStep && !javaStep) return { kind: 'none' };

	const runtimes = await env.waitForRuntimes();
	if (signal.aborted) return { kind: 'cancelled' };

	if (!recovery.executable) {
		// Nobody recorded this start: assume the Java a caller would resolve.
		const resolution = resolveServerJavaExecutable({
			provider: server.provider,
			javaInstallation: server.java_installation,
			globalDefault: env.globalDefault,
			runtimes,
		});
		if (resolution.status === 'resolved') {
			recovery.executable = resolution.executablePath;
			if (resolution.majorVersion != null) recovery.attemptedMajors.push(resolution.majorVersion);
		}
	}

	if (noguiStep && recovery.executable) {
		recovery.noguiErrorFlagged = false;
		if (noguiStep === 'bare') recovery.noguiBareAttempted = true;
		else recovery.noguiStripAttempted = true;
		const nextFlags = noguiStep === 'bare' ? toBareNoguiFlags(flags) : stripNoguiFlags(flags);
		try {
			await setServerCustomFlags(server.directory, nextFlags);
		} catch (err) {
			return {
				kind: 'failed',
				message: getErrorMessage(
					err,
					noguiStep === 'bare'
						? "Failed to switch '--nogui' to 'nogui' in the server config."
						: "Failed to remove 'nogui' from the server config.",
				),
			};
		}
		env.updateServer(server.id, { custom_flags: nextFlags });
		if (signal.aborted) return { kind: 'cancelled' };
		env.report(
			noguiStep === 'bare'
				? "This server doesn't support '--nogui'. Trying 'nogui' instead..."
				: "This server doesn't support 'nogui'. Removed it and trying again...",
		);
		return { kind: 'retry', executablePath: recovery.executable };
	}

	if (javaStep) {
		recovery.javaErrorFlagged = false;
		const plan = planJavaFallback({
			provider: server.provider,
			globalDefault: env.globalDefault,
			runtimes,
			attemptedMajors: recovery.attemptedMajors,
		});
		if (plan.kind === 'retry') {
			recovery.attemptedMajors.push(plan.majorVersion);
			recovery.didFallback = true;
			recovery.executable = plan.executablePath;
			env.report(`That Java version was too old. Trying Java ${plan.majorVersion}...`);
			return { kind: 'retry', executablePath: plan.executablePath };
		}

		const requiredMajor = plan.requirement.recommendedMajor;
		if (!recovery.javaDownloadOffered) {
			recovery.javaDownloadOffered = true;
			env.report(`No installed Java worked. Trying to get Java ${requiredMajor}...`);
			const runtime = await env.ensureJava(requiredMajor);
			if (runtime) {
				recovery.attemptedMajors.push(runtime.majorVersion);
				recovery.didFallback = true;
				recovery.executable = runtime.executablePath;
				return { kind: 'retry', executablePath: runtime.executablePath };
			}
		}
		return {
			kind: 'failed',
			message: `No compatible Java runtime could start this server (needs Java ${requiredMajor}).`,
		};
	}

	return {
		kind: 'failed',
		message: `This server doesn't support '${noguiStep === 'bare' ? '--nogui' : 'nogui'}', but mserve found no Java to try again with. Install Java or choose one in the server's settings, then start the server.`,
	};
};
