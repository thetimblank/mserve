import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { EllipsisVertical, ShieldCheck, User, Users } from 'lucide-react';
import { toast } from 'sonner';
import EmptyState from '@/components/empty-state';
import { Button } from '@/components/ui/button';
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { buildBannedEntries, type BannedEntry, type OnlinePlayer } from '@/lib/player-actions';
import { buildWhitelistAddCommand } from '@/lib/console-events';
import { dismissJoinPrompt, useJoinPrompts } from '@/lib/join-prompt-store';
import { normalizeWhitelistJoinPrompt, type WhitelistJoinPrompt } from '@/lib/join-prompts';
import { isToyboxActionSupported, type ToyboxAction, type ToyboxLiveState } from '@/lib/toybox/actions';
import { buildPardonCommand } from '@/lib/toybox/commands';
import { buildCustomButtonAction } from '@/lib/toybox/custom-buttons';
import { getPinnedToyboxActions } from '@/lib/toybox/pins';
import { useToyboxPins } from '@/lib/toybox/toybox-store';
import { cn } from '@/lib/utils';
import { useOnlinePlayers } from './hooks/use-online-players';
import { BannedList } from './banned-list';
import { JoinPromptList } from './join-prompt-list';
import { getServerContentTabUrl } from './server-content-tabs';
import type { ToyboxRun } from './toybox/toybox-controls';
import { OpenToyboxLink, ToyboxPlayerMenuItems, ToyboxWorldPanel } from './toybox/toybox-overview';
import { useToyboxLiveState } from './toybox/use-toybox-live-state';
import { useToyboxRunner } from './toybox/use-toybox-runner';
import { useToyboxSchedules } from './toybox/use-toybox-schedules';

type PlayerRowProps = {
	serverId: string;
	player: OnlinePlayer;
	actions: readonly ToyboxAction[];
	live: ToyboxLiveState;
	disabled: boolean;
	onRun: ToyboxRun;
};

const PlayerRow: React.FC<PlayerRowProps> = ({ serverId, player, actions, live, disabled, onRun }) => (
	<li className='flex items-center gap-3 py-2'>
		<span className='flex size-7 shrink-0 items-center justify-center rounded-lg bg-secondary text-muted-foreground [&_svg]:size-4'>
			<User />
		</span>
		<div className='min-w-0 flex-1'>
			<p className='truncate text-sm font-medium'>{player.name}</p>
			{player.isOp && (
				<p className='flex items-center gap-1 text-xs text-muted-foreground'>
					<ShieldCheck className='size-3' />
					Operator
				</p>
			)}
		</div>
		<DropdownMenu>
			<DropdownMenuTrigger asChild>
				<Button variant='ghost' size='icon-sm' disabled={disabled} aria-label={`Actions for ${player.name}`}>
					<EllipsisVertical />
				</Button>
			</DropdownMenuTrigger>
			<DropdownMenuContent align='end' className='w-52'>
				<ToyboxPlayerMenuItems serverId={serverId} player={player} actions={actions} live={live} onRun={onRun} />
			</DropdownMenuContent>
		</DropdownMenu>
	</li>
);

type Props = {
	directory: string;
	/** For the links to the whitelist.json settings page and the Toybox. */
	serverId: string;
	/** mserve.json `whitelist_join_prompt`; unset reads as `until-handled`. */
	whitelistJoinPrompt?: WhitelistJoinPrompt;
	/** The server's Minecraft version, to hide commands it doesn't know. */
	minecraftVersion: string | null;
	/** The live player count from telemetry; a change refreshes the list. */
	playersOnline: number | null;
	/** A lifecycle action is running: every action is disabled. */
	isBusy: boolean;
	className?: string;
};

/**
 * The overview's right column (every experience tier), shown for an online
 * game server (proxies have no player list here). The Players panel: who is
 * online with a menu of their pinned Toybox actions, who tried to join without
 * being on the whitelist, and who is banned by name or IP (with Unban). Under
 * it the Toybox - World panel: the pinned actions that need no player. The
 * actions come from the Toybox registry (`lib/toybox/actions.ts`), which
 * refuses unsafe names and text; the pins from `.mserve-toybox.json`.
 */
const ServerPlayersPanel: React.FC<Props> = ({
	directory,
	serverId,
	whitelistJoinPrompt,
	minecraftVersion,
	playersOnline,
	isBusy,
	className,
}) => {
	const { data, error, refresh } = useOnlinePlayers({ directory, enabled: true, playersOnline });
	const joinPrompts = useJoinPrompts(directory, normalizeWhitelistJoinPrompt(whitelistJoinPrompt));
	const { pins } = useToyboxPins(directory);
	// The custom buttons, for the pinned ones (`custom:<id>`).
	const { data: saved } = useToyboxSchedules(directory);
	const customActions = React.useMemo(
		() => (saved?.customButtons ?? []).map(buildCustomButtonAction),
		[saved],
	);

	// Nothing pinned shows until the pins have loaded, so a server without the
	// defaults never flashes them.
	const pinnedFor = React.useCallback(
		(needsPlayer: boolean) =>
			getPinnedToyboxActions(pins ?? [], { needsPlayer }, customActions).filter((action) =>
				isToyboxActionSupported(action, minecraftVersion),
			),
		[customActions, minecraftVersion, pins],
	);
	const playerActions = React.useMemo(() => pinnedFor(true), [pinnedFor]);
	const worldActions = React.useMemo(() => pinnedFor(false), [pinnedFor]);
	// Only the pinned rules are read (none: no call at all).
	const { live, refresh: refreshLive } = useToyboxLiveState({
		directory,
		enabled: true,
		version: minecraftVersion,
		actions: worldActions,
	});
	const runner = useToyboxRunner({
		directory,
		onSent: () => {
			refresh();
			refreshLive();
		},
	});
	const disabled = isBusy || runner.isSending;

	const handleUnban = (entry: BannedEntry) => {
		if (entry.kind === 'player') {
			void runner.sendCommand(
				buildPardonCommand(entry.name),
				`Unbanned ${entry.name}. They can join again.`,
			);
			return;
		}
		void runner.runInvoke(async () => {
			await invoke('pardon_player_ip', { directory, ip: entry.ip });
			toast.success(entry.name ? `Unbanned ${entry.name}'s IP address.` : 'Unbanned the IP address.');
		}, 'Could not unban the IP address.');
	};

	const handleAddJoinPromptToWhitelist = async (player: string) => {
		if (
			await runner.sendCommand(
				buildWhitelistAddCommand(player),
				`Added ${player} to the whitelist. Ask them to join again.`,
			)
		) {
			dismissJoinPrompt(directory, player);
		}
	};

	const players = data?.players ?? [];
	const playerNames = React.useMemo(() => (data ? data.players.map((player) => player.name) : null), [data]);
	const banned = React.useMemo(() => buildBannedEntries(data?.banned, data?.ipBans), [data]);

	return (
		<section
			className={cn(
				'flex flex-col rounded-xl border-2 bg-card dark:border-none dark:bg-secondary/40',
				className,
			)}>
			<div className='flex items-center justify-between gap-4 border-b-2 px-6 py-3 dark:border-background/60'>
				<h3 className='text-xs font-semibold uppercase tracking-wide text-muted-foreground'>Players</h3>
				<div className='flex items-center gap-3'>
					{data && (
						<span className='text-xs text-muted-foreground tabular-nums'>
							{data.online} / {data.max}
						</span>
					)}
					<OpenToyboxLink serverId={serverId} section='players' />
				</div>
			</div>

			<JoinPromptList
				prompts={joinPrompts.prompts}
				now={joinPrompts.now}
				whitelistUrl={`${getServerContentTabUrl(serverId, 'settings')}#whitelist-json`}
				disabled={disabled}
				onAdd={(player) => void handleAddJoinPromptToWhitelist(player)}
				onDismiss={(player) => dismissJoinPrompt(directory, player)}
			/>

			<div className='px-6'>
				{!data ? (
					<p className='py-6 text-sm text-muted-foreground'>
						{error ? `Could not read the player list. ${error}` : 'Loading players…'}
					</p>
				) : players.length === 0 ? (
					<EmptyState
						icon={<Users />}
						title='No one is online'
						description='Players show up here when they join.'
					/>
				) : (
					<ul className='max-h-96 divide-y-2 overflow-y-auto app-scroll-area'>
						{players.map((player) => (
							<PlayerRow
								key={player.name}
								serverId={serverId}
								player={player}
								actions={playerActions}
								live={live}
								disabled={disabled}
								onRun={runner.run}
							/>
						))}
					</ul>
				)}
			</div>

			<BannedList entries={banned} disabled={disabled} onUnban={handleUnban} />

			{pins !== null && (
				<ToyboxWorldPanel
					serverId={serverId}
					actions={worldActions}
					live={live}
					disabled={disabled}
					nobodyOnline={data?.players.length === 0}
					players={playerNames}
					onRun={runner.run}
					onSetToggle={runner.setToggle}
				/>
			)}

			{runner.confirmDialog}
		</section>
	);
};

export default React.memo(ServerPlayersPanel);
