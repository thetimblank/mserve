import { createStartRecovery, type StartRecovery } from '@/lib/server-start-recovery';

/** What the page tracks about the current run, outside React state. */
export type RuntimeState = {
	startAt: Date | null;
	lastOutputKey: string;
	lastOutputAt: number;
	/** Start-failure recovery for the current start cycle. */
	recovery: StartRecovery;
	/** A lifecycle event arrived after the startup snapshot was requested. */
	stateEventSeen: boolean;
};

export const initialRuntimeState = (): RuntimeState => ({
	startAt: null,
	lastOutputKey: '',
	lastOutputAt: 0,
	recovery: createStartRecovery(),
	stateEventSeen: false,
});
