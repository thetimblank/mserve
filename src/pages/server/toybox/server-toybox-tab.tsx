import React from 'react';
import { CirclePause, Users } from 'lucide-react';
import { Link } from 'react-router-dom';
import EmptyState from '@/components/empty-state';
import { type SettingsGroup, type SettingsSection, SettingsLayout } from '@/components/settings/settings-layout';
import type { Server } from '@/data/servers';
import type { OnlinePlayer } from '@/lib/player-actions';
import {
	TOYBOX_GROUPS,
	getToyboxGamerules,
	getToyboxSectionActions,
	getToyboxSectionUrl,
	getVisibleToyboxSections,
	groupToyboxCards,
	isToyboxActionSupported,
	type ToyboxAction,
	type ToyboxSection,
} from '@/lib/toybox/actions';
import { resolveToyboxPins } from '@/lib/toybox/pins';
import { useToyboxPins } from '@/lib/toybox/toybox-store';
import { useOnlinePlayers } from '../hooks/use-online-players';
import { ToyboxActionCard } from './toybox-action-card';
import { ToyboxAnnouncementsEditor } from './toybox-announcements-editor';
import { ToyboxCustomButtonsSection } from './toybox-custom-buttons-section';
import { ToyboxPlayerPicker, useDefaultPickedPlayer } from './toybox-player-picker';
import { ToyboxTimersSection } from './toybox-timers-section';
import { useToyboxLiveState } from './use-toybox-live-state';
import { useToyboxRunner } from './use-toybox-runner';
import { useToyboxCountdowns, useToyboxSchedules } from './use-toybox-schedules';

export const TOYBOX_OFFLINE_MESSAGE = 'Start the server to use the Toybox.';

/** Search terms for what a section's editors hold. */
const EDITOR_KEYWORDS: Partial<Record<ToyboxSection['id'], string[]>> = {
	messages: ['announcement', 'repeat', 'recurring'],
	timers: ['countdown', 'timer', 'schedule', 'daily', 'restart', 'backup', 'boss bar', 'random', 'fun event'],
	fun: ['random event'],
	'custom-buttons': ['custom', 'button', 'command', 'macro'],
};

const GROUPS: SettingsGroup[] = TOYBOX_GROUPS.map((group) => ({ id: group.id, title: group.title }));

/** Every action the tab shows, for the game rules it reads. */
const TOYBOX_TAB_ACTIONS = getVisibleToyboxSections().flatMap((section) => getToyboxSectionActions(section.id));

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
			<span className='text-muted-foreground'>
				You can still pin actions to the Overview and edit announcements, timers and schedules.
			</span>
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
	const {
		live,
		rulesRead,
		error: liveError,
		refresh: refreshLive,
	} = useToyboxLiveState({
		directory: server.directory,
		enabled: isOnline,
		version,
		actions: TOYBOX_TAB_ACTIONS,
	});
	const runner = useToyboxRunner({
		directory: server.directory,
		onSent: () => {
			refresh();
			refreshLive();
		},
	});
	const { pins: loadedPins, error: pinsError, setPinned } = useToyboxPins(server.directory);
	const pins = React.useMemo(() => new Set(resolveToyboxPins(loadedPins)), [loadedPins]);

	const players = React.useMemo(() => data?.players ?? [], [data]);
	const playerNames = React.useMemo(() => (data ? data.players.map((entry) => entry.name) : null), [data]);
	const [pickedName, setPickedName] = React.useState<string | null>(null);
	// The first player online is picked for you. A picked player who leaves stays
	// picked (with a note), so an action never lands on someone else.
	useDefaultPickedPlayer(players, pickedName, setPickedName);
	const player = players.find((entry) => entry.name === pickedName) ?? null;

	const schedules = useToyboxSchedules(server.directory);
	const { countdowns, setCountdowns } = useToyboxCountdowns(server.directory, isOnline);

	// Sending is kept apart: a card that is itself the control only ignores clicks
	// meanwhile, so it doesn't dim or lose the keyboard focus.
	const unavailable = !isOnline || isBusy;

	// Only a list that was read counts: without RCON the list is unknown, and @a commands still go out over stdin.
	const nobodyOnline = data?.players.length === 0;

	const renderCards = (actions: ToyboxAction[], target: OnlinePlayer | null, needsTarget: boolean) => (
		<div className='flex flex-col gap-3'>
			{groupToyboxCards(actions).map((group) => (
				<div key={group[0].id} className='grid gap-3 @lg:grid-cols-2'>
					{group.map((action) => (
						<ToyboxActionCard
							key={action.id}
							action={action}
							context={{ player: target, live, players: playerNames }}
							players={players}
							disabled={
								unavailable || (action.needsPlayersOnline === true && nobodyOnline) || (needsTarget && !target)
							}
							sending={runner.isSending}
							rulesRead={rulesRead}
							unavailableReason={resolveToyboxUnavailableReason(action, version, target)}
							pinned={pins.has(action.id)}
							pinsLoading={loadedPins === null}
							onPinnedChange={(pinned) => setPinned(action.id, pinned)}
							onRun={runner.run}
							onSetToggle={runner.setToggle}
							onSetNumber={runner.setNumber}
						/>
					))}
				</div>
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
					<ToyboxPlayerPicker players={players} value={pickedName} onChange={setPickedName} label='Player' />
				))}
			{renderCards(actions, player, true)}
		</div>
	);

	const renderEveryoneSection = (actions: ToyboxAction[]) => (
		<div className='flex flex-col gap-4'>
			{isOnline && data && nobodyOnline && (
				<EmptyState icon={<Users />} title='No one is online' description='These actions work once someone joins.' />
			)}
			{renderCards(actions, null, false)}
		</div>
	);

	/** The editors of the saved announcements, timers and schedules, once they have loaded. */
	const renderEditors = (render: (data: NonNullable<typeof schedules.data>) => React.ReactNode) => {
		if (schedules.error) {
			return <p className='text-sm text-muted-foreground'>{schedules.error}</p>;
		}
		if (!schedules.data) return <p className='text-sm text-muted-foreground'>Loading…</p>;
		return (
			<>
				{schedules.data.unsupported > 0 && (
					<p className='text-sm text-muted-foreground'>
						{schedules.data.unsupported} saved {schedules.data.unsupported === 1 ? 'entry was' : 'entries were'} made
						by a newer mserve and {schedules.data.unsupported === 1 ? 'is' : 'are'} kept but not shown or run.
					</p>
				)}
				{render(schedules.data)}
			</>
		);
	};

	const renderTimersSection = () =>
		renderEditors((data) => (
			<ToyboxTimersSection
				directory={server.directory}
				timers={data.timers}
				schedules={data.schedules}
				customButtons={data.customButtons}
				save={schedules.save}
				countdowns={countdowns}
				onCountdownsChange={setCountdowns}
				canStart={isOnline && !isBusy}
				version={version}
			/>
		));

	const renderMessagesSection = (actions: ToyboxAction[]) => (
		<div className='flex flex-col gap-8'>
			{renderCards(actions, null, false)}
			{renderEditors((data) => (
				<ToyboxAnnouncementsEditor announcements={data.announcements} save={schedules.save} version={version} />
			))}
		</div>
	);

	const renderFunSection = (actions: ToyboxAction[]) => (
		<div className='flex flex-col gap-4'>
			{isOnline && data && nobodyOnline && (
				<EmptyState icon={<Users />} title='No one is online' description='These actions work once someone joins.' />
			)}
			{renderCards(actions, null, false)}
			<p className='text-sm text-muted-foreground'>
				For a surprise every few minutes, add a schedule that runs a random fun event in{' '}
				<Link className='underline underline-offset-2 hover:text-foreground' to={getToyboxSectionUrl(server.id, 'timers')}>
					Timers &amp; schedules
				</Link>
				.
			</p>
		</div>
	);

	const renderCustomButtonsSection = () =>
		renderEditors((saved) => (
			<ToyboxCustomButtonsSection
				buttons={saved.customButtons}
				save={schedules.save}
				players={data ? data.players : null}
				live={live}
				canRun={!unavailable && !runner.isSending}
				onRun={runner.run}
				pins={pins}
				pinsLoading={loadedPins === null}
				onPinnedChange={setPinned}
			/>
		));

	const toSettingsSection = (section: ToyboxSection): SettingsSection => {
		const actions = getToyboxSectionActions(section.id);
		return {
			id: section.id,
			group: section.group,
			title: section.title,
			description: section.description,
			keywords: [
				...actions.flatMap((action) => [action.label, action.description ?? '', ...(action.keywords ?? [])]),
				...(EDITOR_KEYWORDS[section.id] ?? []),
			],
			render: () => {
				if (section.id === 'players') return renderPlayersSection(actions);
				if (section.id === 'everyone') return renderEveryoneSection(actions);
				if (section.id === 'messages') return renderMessagesSection(actions);
				if (section.id === 'timers') return renderTimersSection();
				if (section.id === 'fun') return renderFunSection(actions);
				if (section.id === 'custom-buttons') return renderCustomButtonsSection();
				const readsRules = getToyboxGamerules(actions).length > 0;
				return (
					<div className='flex flex-col gap-4'>
						{isOnline && readsRules && liveError && (
							<p className='text-sm text-muted-foreground'>Could not read the game rules. {liveError}</p>
						)}
						{renderCards(actions, null, false)}
					</div>
				);
			},
		};
	};

	return (
		<>
			<SettingsLayout
				groups={GROUPS}
				sections={getVisibleToyboxSections().map(toSettingsSection)}
				searchPlaceholder='Search Toybox...'
				banner={
					isOnline && !pinsError ? undefined : (
						<>
							{!isOnline && <OfflineNotice />}
							{pinsError && (
								<p role='alert' className='mb-6 text-sm text-destructive'>
									{pinsError} Pins can't be changed until it can be read again.
								</p>
							)}
						</>
					)
				}
			/>
			{runner.confirmDialog}
		</>
	);
};

export default ServerToyboxTab;
