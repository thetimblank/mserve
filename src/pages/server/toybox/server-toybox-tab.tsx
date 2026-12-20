import React from 'react';
import { CirclePause, Users } from 'lucide-react';
import EmptyState from '@/components/empty-state';
import { type SettingsGroup, type SettingsSection, SettingsLayout } from '@/components/settings/settings-layout';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import type { Server } from '@/data/servers';
import type { OnlinePlayer } from '@/lib/player-actions';
import {
	EMPTY_TOYBOX_LIVE_STATE,
	TOYBOX_GROUPS,
	getToyboxSectionActions,
	getVisibleToyboxSections,
	isToyboxActionSupported,
	type ToyboxAction,
	type ToyboxLiveState,
	type ToyboxSection,
} from '@/lib/toybox/actions';
import { resolveToyboxPins } from '@/lib/toybox/pins';
import { useToyboxPins } from '@/lib/toybox/toybox-store';
import { useOnlinePlayers } from '../hooks/use-online-players';
import { ToyboxActionCard } from './toybox-action-card';
import { useToyboxRunner } from './use-toybox-runner';

export const TOYBOX_OFFLINE_MESSAGE = 'Start the server to use the Toybox.';

const GROUPS: SettingsGroup[] = TOYBOX_GROUPS.map((group) => ({ id: group.id, title: group.title }));

/** Why an action can't run on this server or player, else `null`. */
export const resolveToyboxUnavailableReason = (
	action: ToyboxAction,
	version: string | null,
	player: OnlinePlayer | null,
): string | null => {
	if (!isToyboxActionSupported(action, version)) return `Needs Minecraft ${action.minVersion} or newer.`;
	if (action.needsPlayer && player) return action.unavailableFor?.(player) ?? null;
	return null;
};

const OfflineNotice: React.FC = () => (
	<div className='mb-6 flex items-center gap-3 rounded-lg border-2 bg-card px-4 py-3 text-sm dark:border-none dark:bg-secondary/40'>
		<CirclePause className='size-5 shrink-0 text-muted-foreground' />
		<p>
			{TOYBOX_OFFLINE_MESSAGE}{' '}
			<span className='text-muted-foreground'>You can still pin actions to the Overview.</span>
		</p>
	</div>
);

type Props = {
	server: Server;
	/** A lifecycle action is running: every action is disabled. */
	isBusy: boolean;
};

/**
 * The Toybox tab (game servers only): every action of the registry
 * (`lib/toybox/actions.ts`), grouped like the Settings tab with `#section`
 * deep links. Actions need the server online; pins work any time.
 */
const ServerToyboxTab: React.FC<Props> = ({ server, isBusy }) => {
	const isOnline = server.status === 'online';
	const version = server.stats.server_version ?? server.provider.minecraft_version ?? null;
	const { data, error, refresh } = useOnlinePlayers({
		directory: server.directory,
		enabled: isOnline,
		playersOnline: server.stats.players_online ?? null,
	});
	const runner = useToyboxRunner({ directory: server.directory, onSent: refresh });
	const { pins: loadedPins, setPinned } = useToyboxPins(server.directory);
	const pins = React.useMemo(() => new Set(resolveToyboxPins(loadedPins)), [loadedPins]);
	const live = React.useMemo<ToyboxLiveState>(
		() =>
			data ? { keepInventory: data.keepInventory, keepInventoryRule: data.keepInventoryRule } : EMPTY_TOYBOX_LIVE_STATE,
		[data],
	);

	const players = React.useMemo(() => data?.players ?? [], [data]);
	const [pickedName, setPickedName] = React.useState<string | null>(null);
	// The first player online is picked for you. A picked player who leaves stays
	// picked (with a note), so an action never lands on someone else.
	React.useEffect(() => {
		if (pickedName === null && players.length > 0) setPickedName(players[0].name);
	}, [pickedName, players]);
	const player = players.find((entry) => entry.name === pickedName) ?? null;
	const pickedPlayerLeft = pickedName !== null && player === null;

	const disabled = !isOnline || isBusy || runner.isSending;

	const renderCards = (actions: ToyboxAction[], target: OnlinePlayer | null, needsTarget: boolean) => (
		<div className='grid gap-3 @lg:grid-cols-2'>
			{actions.map((action) => (
				<ToyboxActionCard
					key={action.id}
					action={action}
					context={{ player: target, live }}
					disabled={disabled || (needsTarget && !target)}
					unavailableReason={resolveToyboxUnavailableReason(action, version, target)}
					pinned={pins.has(action.id)}
					pinsLoading={loadedPins === null}
					onPinnedChange={(pinned) => setPinned(action.id, pinned)}
					onRun={runner.run}
					onSetToggle={runner.setToggle}
				/>
			))}
		</div>
	);

	const renderPlayersSection = (actions: ToyboxAction[]) => (
		<div className='flex flex-col gap-4'>
			{isOnline &&
				(!data ? (
					<p className='text-sm text-muted-foreground'>
						{error ? `Could not read the player list. ${error}` : 'Loading players…'}
					</p>
				) : players.length === 0 ? (
					<EmptyState
						icon={<Users />}
						title='No one is online'
						description='Player actions work once someone joins.'
					/>
				) : (
					<div className='flex flex-col gap-2'>
						<Select value={player?.name ?? ''} onValueChange={setPickedName}>
							<SelectTrigger aria-label='Player' className='w-full max-w-xs'>
								<SelectValue placeholder='Pick a player' />
							</SelectTrigger>
							<SelectContent>
								{players.map((entry) => (
									<SelectItem key={entry.name} value={entry.name}>
										{entry.name}
									</SelectItem>
								))}
							</SelectContent>
						</Select>
						{pickedPlayerLeft && (
							<p className='text-sm text-muted-foreground'>{pickedName} left the server. Pick another player.</p>
						)}
					</div>
				))}
			{renderCards(actions, player, true)}
		</div>
	);

	const toSettingsSection = (section: ToyboxSection): SettingsSection => {
		const actions = getToyboxSectionActions(section.id);
		return {
			id: section.id,
			group: section.group,
			title: section.title,
			description: section.description,
			keywords: actions.flatMap((action) => [action.label, action.description]),
			render: () =>
				section.id === 'players' ? renderPlayersSection(actions) : renderCards(actions, null, false),
		};
	};

	return (
		<>
			<SettingsLayout
				groups={GROUPS}
				sections={getVisibleToyboxSections().map(toSettingsSection)}
				searchPlaceholder='Search Toybox...'
				banner={isOnline ? undefined : <OfflineNotice />}
			/>
			{runner.confirmDialog}
		</>
	);
};

export default ServerToyboxTab;
