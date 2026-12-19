import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { isNetworkBackend, type SecurityFinding } from '@/lib/server-security-audit';
import { forgetCriticalCount, scanServerSecurity } from '@/lib/server-security-scan';
import type { Server } from '@/data/servers';
import { useNetworks } from '@/data/networks';
import { getErrorMessage } from '@/lib/utils';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import { PENDING_SAVE_MESSAGE } from '@/lib/pending-settings';

/**
 * Reads the server's `server.properties` (and `whitelist.json` count), runs the
 * pure audit rules (`lib/server-security-scan`), and exposes `applyPropertyUpdates`
 * for one-click fixes, which writes back through the comment-preserving
 * `apply_server_properties` backend command. server.properties is read at boot, so a fix made
 * while the server runs is staged for its next start (the audit reads the staged values).
 */
export const useSecurityAudit = (server: Server) => {
	const [findings, setFindings] = React.useState<SecurityFinding[]>([]);
	const [isLoading, setIsLoading] = React.useState(true);
	const [isApplying, setIsApplying] = React.useState(false);
	const { refresh: refreshPending } = usePendingSettings();

	const directory = server.directory;
	const ram = server.ram;
	const ramMode = server.ram_mode;
	// The live heap cap while running (auto RAM picks it at each start).
	const heapMaxGb = server.stats.heap_max_gb ?? null;
	const { networks } = useNetworks();
	const behindProxy = isNetworkBackend(server.id, networks);

	const refresh = React.useCallback(async () => {
		setIsLoading(true);
		try {
			setFindings(
				await scanServerSecurity(
					{ directory, ram, ram_mode: ramMode, stats: { heap_max_gb: heapMaxGb } },
					behindProxy,
				),
			);
		} catch (err) {
			toast.error(getErrorMessage(err, 'Could not run the security audit.'));
			setFindings([]);
		} finally {
			setIsLoading(false);
		}
	}, [directory, ram, ramMode, heapMaxGb, behindProxy]);

	React.useEffect(() => {
		void refresh();
	}, [refresh]);

	/** Writes a set of property updates, then re-audits. */
	const applyPropertyUpdates = React.useCallback(
		async (updates: { key: string; value: string }[], successMessage: string) => {
			if (updates.length === 0) return;
			setIsApplying(true);
			try {
				const outcome = await invoke<{ staged: boolean } | undefined>('apply_server_properties', {
					payload: { directory, updates },
				});
				// The dashboard's "Could use a look" feed re-reads on its next visit.
				forgetCriticalCount(directory);
				toast.success(outcome?.staged ? `${successMessage} ${PENDING_SAVE_MESSAGE}` : successMessage);
				await Promise.all([refresh(), refreshPending()]);
			} catch (err) {
				toast.error(getErrorMessage(err, 'Could not apply the fix.'));
			} finally {
				setIsApplying(false);
			}
		},
		[directory, refresh, refreshPending],
	);

	/** Applies every property-based fix across the current findings in one write. */
	const applyAllRecommended = React.useCallback(async () => {
		const updates = new Map<string, string>();
		for (const finding of findings) {
			if (finding.fix?.kind === 'properties') {
				for (const update of finding.fix.updates) updates.set(update.key, update.value);
			}
		}
		const merged = [...updates.entries()].map(([key, value]) => ({ key, value }));
		await applyPropertyUpdates(merged, 'Applied all recommended security fixes.');
	}, [findings, applyPropertyUpdates]);

	return { findings, isLoading, isApplying, applyPropertyUpdates, applyAllRecommended };
};
