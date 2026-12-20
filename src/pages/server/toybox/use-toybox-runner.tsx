import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import {
	AlertDialog,
	AlertDialogAction,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { isValidPlayerName } from '@/lib/console-events';
import type {
	ToyboxAction,
	ToyboxLiveState,
	ToyboxNumberAction,
	ToyboxRunContext,
	ToyboxToggleAction,
} from '@/lib/toybox/actions';
import { getErrorMessage } from '@/lib/utils';

// ops.json / whitelist.json / banned-ips.json are written a moment after the command runs.
const REFRESH_AFTER_ACTION_MS = 1000;

const UNSAFE_ACTION_MESSAGE = 'That action could not be sent safely.';

type Pending = { action: ToyboxAction; context: ToyboxRunContext; resolve: (sent: boolean) => void };

type Args = {
	directory: string;
	/** Called a moment after an action went out, to re-read what it changed. */
	onSent?: () => void;
};

/**
 * Runs Toybox actions on one server. Commands go through `send_server_command`
 * (stdin when mserve started the server, else its RCON session), an IP ban
 * through `ban_player_ip`. An action with `confirm` asks first: render
 * `confirmDialog` once in the tree.
 */
export const useToyboxRunner = ({ directory, onSent }: Args) => {
	const [isSending, setIsSending] = React.useState(false);
	const [pending, setPending] = React.useState<Pending | null>(null);
	// The dialog's close also fires when its confirm button is clicked: the ref
	// tells a cancel from a confirm already handled.
	const pendingRef = React.useRef<Pending | null>(null);
	const onSentRef = React.useRef(onSent);
	onSentRef.current = onSent;

	const scheduleRefresh = React.useCallback(() => {
		if (onSentRef.current) window.setTimeout(() => onSentRef.current?.(), REFRESH_AFTER_ACTION_MS);
	}, []);

	/** Sends a console command (or several, in order); `success` is the toast once they went out. */
	const sendCommand = React.useCallback(
		async (command: string | readonly string[] | null, success: string): Promise<boolean> => {
			const commands = typeof command === 'string' ? [command] : (command ?? []);
			if (commands.length === 0 || commands.some((line) => !line)) {
				toast.error(UNSAFE_ACTION_MESSAGE);
				return false;
			}
			setIsSending(true);
			try {
				for (const line of commands) await invoke('send_server_command', { directory, command: line });
				toast.success(success);
				scheduleRefresh();
				return true;
			} catch (err) {
				toast.error(getErrorMessage(err, 'The server did not take the command.'));
				return false;
			} finally {
				setIsSending(false);
			}
		},
		[directory, scheduleRefresh],
	);

	/** Runs a backend command that isn't a console line (IP bans); `failure` is the fallback error. */
	const runInvoke = React.useCallback(
		async (work: () => Promise<void>, failure: string): Promise<boolean> => {
			setIsSending(true);
			try {
				await work();
				scheduleRefresh();
				return true;
			} catch (err) {
				toast.error(getErrorMessage(err, failure));
				return false;
			} finally {
				setIsSending(false);
			}
		},
		[scheduleRefresh],
	);

	const banIp = React.useCallback(
		(player: string | undefined): Promise<boolean> => {
			if (!player || !isValidPlayerName(player)) {
				toast.error(UNSAFE_ACTION_MESSAGE);
				return Promise.resolve(false);
			}
			return runInvoke(async () => {
				const added = await invoke<string[] | null>('ban_player_ip', { directory, player });
				if (added && added.length > 0) {
					toast.success(`Banned ${player}'s IP address.`);
				} else {
					// Already banned, or the server took the command without a reply.
					toast.info(
						`Sent the IP ban for ${player}, but no new IP ban showed up. Their address may already be banned.`,
					);
				}
			}, `Could not ban ${player}'s IP address.`);
		},
		[directory, runInvoke],
	);

	const execute = React.useCallback(
		(action: ToyboxAction, context: ToyboxRunContext): Promise<boolean> => {
			switch (action.kind) {
				case 'command':
					return sendCommand(action.build(context), action.describe(context));
				case 'ban-ip':
					return banIp(context.player?.name);
				case 'toggle':
				case 'number':
					// A live value has a value: it runs through `setToggle` / `setNumber`.
					return Promise.resolve(false);
			}
		},
		[banIp, sendCommand],
	);

	/** Runs an action, after its confirm dialog when it has one. Resolves with whether it went out. */
	const run = React.useCallback(
		(action: ToyboxAction, context: ToyboxRunContext): Promise<boolean> => {
			if (!action.confirm) return execute(action, context);
			pendingRef.current?.resolve(false);
			return new Promise<boolean>((resolve) => {
				const next = { action, context, resolve };
				pendingRef.current = next;
				setPending(next);
			});
		},
		[execute],
	);

	const setToggle = React.useCallback(
		(action: ToyboxToggleAction, value: boolean, live: ToyboxLiveState) =>
			sendCommand(action.build(value, live), action.describe(value)),
		[sendCommand],
	);

	const setNumber = React.useCallback(
		(action: ToyboxNumberAction, value: number, live: ToyboxLiveState) =>
			sendCommand(action.build(value, live), action.describe(value)),
		[sendCommand],
	);

	const close = () => {
		pendingRef.current = null;
		setPending(null);
	};

	const handleConfirm = () => {
		const confirmed = pendingRef.current;
		close();
		if (confirmed) void execute(confirmed.action, confirmed.context).then(confirmed.resolve);
	};

	const handleOpenChange = (open: boolean) => {
		if (open) return;
		pendingRef.current?.resolve(false);
		close();
	};

	const confirm = pending?.action.confirm;
	const confirmDialog = (
		<AlertDialog open={pending !== null} onOpenChange={handleOpenChange}>
			<AlertDialogContent>
				<AlertDialogHeader>
					<AlertDialogTitle>{pending && confirm?.title(pending.context)}</AlertDialogTitle>
					<AlertDialogDescription>{confirm?.description}</AlertDialogDescription>
				</AlertDialogHeader>
				<AlertDialogFooter>
					<AlertDialogCancel>Cancel</AlertDialogCancel>
					<AlertDialogAction
						variant={pending?.action.destructive ? 'destructive' : 'default'}
						onClick={handleConfirm}>
						{confirm?.confirmLabel}
					</AlertDialogAction>
				</AlertDialogFooter>
			</AlertDialogContent>
		</AlertDialog>
	);

	return { isSending, run, setToggle, setNumber, sendCommand, runInvoke, confirmDialog };
};
