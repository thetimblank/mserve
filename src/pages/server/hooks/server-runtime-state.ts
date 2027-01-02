import { createStartRecovery, type StartRecovery } from '@/lib/server-start-recovery';

/** What the page tracks about the current run, outside React state. */
export type RuntimeState = {
	startAt: Date | null;
	lastOutputKey: string;
	lastOutputAt: number;
	/** Start-failure recovery for the current start cycle. */
	recovery: StartRecovery;
	/** Lifecycle events so far: one that arrives while the backend is asked is newer than the answer. */
	stateEvents: number;
};

export const initialRuntimeState = (): RuntimeState => ({
	startAt: null,
	lastOutputKey: '',
	lastOutputAt: 0,
	recovery: createStartRecovery(),
	stateEvents: 0,
});
