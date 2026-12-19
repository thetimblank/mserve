import * as React from 'react';
import clsx from 'clsx';
import { Link } from 'react-router-dom';
import { ArrowRight, House, Plug, Router, Waypoints, type LucideIcon } from 'lucide-react';
import { HelpButton } from '@/components/help/help-button';
import type { HelpTopicId } from '@/components/help/help-topics';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { usePlayitAccount } from '@/hooks/use-playit-account';
import type { HostingChoice } from '@/lib/hosting-choice';
import { PlayitAccountStatus } from '@/pages/settings/settings-tunnel-section';
import { useCreateServer } from '../CreateServerContext';
import SlideShell from './SlideShell';

type ConnectOption = {
	id: HostingChoice;
	icon: LucideIcon;
	title: string;
	description: string;
	helpTopic: HelpTopicId;
};

const CONNECT_OPTIONS: readonly ConnectOption[] = [
	{
		id: 'tunnel',
		icon: Waypoints,
		title: 'Tunnel (playit.gg)',
		description: 'Works without touching your router.',
		helpTopic: 'tunneling',
	},
	{
		id: 'port-forward',
		icon: Router,
		title: 'Port forwarding',
		description: 'Friends join at your public IP. Your router forwards the port to this PC.',
		helpTopic: 'port-forwarding',
	},
	{
		id: 'local',
		icon: House,
		title: 'Only my network for now',
		description: 'Change this anytime in Settings > Network.',
		helpTopic: 'connecting',
	},
];

const linkClassName = 'font-medium text-foreground underline underline-offset-4';

/** The tunnel card's extra: link the playit.gg account now, or skip it. */
const TunnelDetails: React.FC = () => {
	const account = usePlayitAccount();
	const isWaiting = account.claimState.status === 'pending';

	if (account.claimed === null || account.claimed) return <PlayitAccountStatus account={account} />;

	return (
		<div className='space-y-3'>
			<p className='text-sm text-muted-foreground'>
				The tunnel needs a free playit.gg account, linked once for this install. You can skip this and
				link it later from the server page.
			</p>
			<Button type='button' size='sm' onClick={account.connectAccount} disabled={account.busy || isWaiting}>
				<Plug className='size-4' />
				Link playit.gg
			</Button>
			<PlayitAccountStatus account={account} />
		</div>
	);
};

/** The port forwarding card's extras: the UPnP checkbox and the manual guide. */
const PortForwardDetails: React.FC = () => {
	const { upnpAutoForward, setUpnpAutoForward } = useCreateServer();

	return (
		<div className='space-y-3'>
			<div className='flex items-start gap-3'>
				<Checkbox
					id='create-server-upnp'
					className='mt-0.5'
					aria-describedby='create-server-upnp-description'
					checked={upnpAutoForward}
					onCheckedChange={(checked) => setUpnpAutoForward(checked === true)}
				/>
				<div className='space-y-1'>
					<label htmlFor='create-server-upnp' className='cursor-pointer text-sm font-semibold'>
						Let mserve try UPnP automatically
					</label>
					<p id='create-server-upnp-description' className='text-sm text-muted-foreground'>
						Asks your router to forward the port while the server runs. Not every router allows it.
					</p>
				</div>
			</div>
			<Link to='/setup' className={clsx('text-sm', linkClassName)}>
				Manual setup guide
			</Link>
		</div>
	);
};

const ConnectCard: React.FC<{
	option: ConnectOption;
	selected: boolean;
	onSelect: () => void;
}> = ({ option, selected, onSelect }) => {
	const Icon = option.icon;
	return (
		<div
			className={clsx(
				'rounded-2xl border-2 transition-all',
				selected
					? 'border-primary bg-primary/5 ring-2 ring-primary/25'
					: 'border-border hover:border-muted-foreground/40 hover:bg-muted/40',
			)}>
			<div className='flex items-start gap-1 pr-3'>
				<button
					type='button'
					role='radio'
					aria-checked={selected}
					onClick={onSelect}
					className='flex flex-1 cursor-pointer items-start gap-3 p-4 text-left'>
					<span className='flex size-10 shrink-0 items-center justify-center rounded-xl bg-primary/10 text-primary'>
						<Icon className='size-5' />
					</span>
					<span>
						<span className='font-semibold'>{option.title}</span>
						<span className='block text-sm text-muted-foreground'>{option.description}</span>
					</span>
				</button>
				<HelpButton topic={option.helpTopic} className='mt-4' />
			</div>
			{selected && option.id !== 'local' && (
				<div className='px-4 pb-4 pl-17'>
					{option.id === 'tunnel' ? <TunnelDetails /> : <PortForwardDetails />}
				</div>
			)}
		</div>
	);
};

/**
 * "How will others connect?": tunnel, port forwarding, or only the local
 * network. Nothing is preselected; the pick is stored in mserve.json on create,
 * which then turns on UPnP or the tunnel (see `apply-hosting-choice.ts`).
 */
const SlideConnect: React.FC = () => {
	const { hostingChoice, setHostingChoice, continueToNext, clearError } = useCreateServer();

	return (
		<SlideShell
			title='How will others connect?'
			description='Pick how friends outside this PC reach your server. You can change it later.'
			helpTopic='connecting'
			actions={
				<Button type='button' onClick={continueToNext} disabled={!hostingChoice}>
					Continue <ArrowRight />
				</Button>
			}>
			<div role='radiogroup' aria-label='How others connect' className='space-y-3'>
				{CONNECT_OPTIONS.map((option) => (
					<ConnectCard
						key={option.id}
						option={option}
						selected={hostingChoice === option.id}
						onSelect={() => {
							setHostingChoice(option.id);
							clearError();
						}}
					/>
				))}
			</div>
			<p className='mt-4 text-center text-sm text-muted-foreground'>
				Not sure? The{' '}
				<Link to='/setup' className={linkClassName}>
					hosting setup
				</Link>{' '}
				walks you through every option.
			</p>
		</SlideShell>
	);
};

export default SlideConnect;
