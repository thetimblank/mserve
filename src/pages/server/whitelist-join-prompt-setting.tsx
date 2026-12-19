import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { AutoSaveIndicator } from '@/components/auto-save/auto-save-indicator';
import { SettingsRow } from '@/components/settings/settings-row';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { useServers, type Server } from '@/data/servers';
import { useAutoSave } from '@/hooks/use-auto-save';
import {
	normalizeWhitelistJoinPrompt,
	WHITELIST_JOIN_PROMPT_OPTIONS,
	type WhitelistJoinPrompt,
} from '@/lib/join-prompts';
import { getErrorMessage } from '@/lib/utils';

/**
 * The whitelist.json page's "Join prompt" setting (mserve.json
 * `whitelist_join_prompt`). It saves on its own through
 * `set_server_whitelist_join_prompt`, also while the server runs, and applies
 * at once: only the players panel reads it, so it is never pending.
 */
export const WhitelistJoinPromptSetting: React.FC<{ server: Server; disabled?: boolean }> = ({ server, disabled }) => {
	const { updateServer } = useServers();
	const saved = normalizeWhitelistJoinPrompt(server.whitelist_join_prompt);
	const [mode, setMode] = React.useState<WhitelistJoinPrompt>(saved);
	const lastSentRef = React.useRef<WhitelistJoinPrompt | null>(null);

	// Follow the saved value when it changes underneath (a sync from disk), but
	// not when it is our own save landing.
	React.useEffect(() => {
		if (lastSentRef.current === saved) {
			lastSentRef.current = null;
			return;
		}
		setMode(saved);
	}, [saved]);

	const { id: serverId, directory } = server;
	const save = async () => {
		const next = mode;
		lastSentRef.current = next;
		try {
			await invoke('set_server_whitelist_join_prompt', { directory, mode: next });
			updateServer(serverId, { whitelist_join_prompt: next });
		} catch (err) {
			lastSentRef.current = null;
			toast.error(getErrorMessage(err, 'Could not save the join prompt setting.'));
			throw err;
		}
	};

	const { status, retry } = useAutoSave({
		changeKey: mode,
		isDirty: mode !== saved,
		enabled: !disabled,
		save,
		onAbandoned: (err) =>
			toast.error(`The join prompt setting was not saved. ${getErrorMessage(err, 'The change could not be saved.')}`),
	});

	return (
		<>
			<AutoSaveIndicator status={status} onRetry={() => void retry()} />
			<SettingsRow
				title={<span id='whitelist-join-prompt-label'>Join prompt</span>}
				description='When someone who is not on the whitelist tries to join, the Players panel on the Overview shows their name with an Add to whitelist button. Applies right away, also while the server runs.'
				control={
					<Select
						value={mode}
						disabled={disabled}
						onValueChange={(value) => setMode(normalizeWhitelistJoinPrompt(value))}>
						<SelectTrigger className='w-52' aria-labelledby='whitelist-join-prompt-label'>
							<SelectValue />
						</SelectTrigger>
						<SelectContent>
							{WHITELIST_JOIN_PROMPT_OPTIONS.map((option) => (
								<SelectItem key={option.value} value={option.value}>
									{option.label}
								</SelectItem>
							))}
						</SelectContent>
					</Select>
				}
			/>
		</>
	);
};
