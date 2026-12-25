import React from 'react';
import { Loader2, Plug, Waypoints } from 'lucide-react';

import { Button } from '@/components/ui/button';
import { usePlayitAccount, type PlayitAccount } from '@/hooks/use-playit-account';
import { isTunnelSetupPending } from '@/lib/hosting-choice';
import { PlayitAccountStatus } from '@/pages/settings/settings-tunnel-section';

import type { ServerTunnel } from './hooks/use-server-tunnel';

type TunnelSetupPromptProps = {
	tunnel: ServerTunnel;
	/**
	 * The playit.gg account, when the parent already drives one (pass it to avoid
	 * a second claim listener and its duplicate toasts). Mounted here otherwise.
	 */
	account?: PlayitAccount;
};

/**
 * "Link playit.gg to finish tunnel setup": shown when the user picked a tunnel in
 * the wizard but no playit.gg account was linked, until the tunnel is on or the
 * hosting choice moves elsewhere. Once the account is linked (here or anywhere
 * else), it turns the server's tunnel on, which ends the prompt. Self-contained,
 * so the server Overview and the Settings tunnel section can both mount it.
 */
export const TunnelSetupPrompt: React.FC<TunnelSetupPromptProps> = ({ tunnel, account }) => {
	if (!isTunnelSetupPending(tunnel)) return null;
	return account ? (
		<TunnelSetupPromptBody tunnel={tunnel} account={account} />
	) : (
		<TunnelSetupPromptWithAccount tunnel={tunnel} />
	);
};

const TunnelSetupPromptWithAccount: React.FC<{ tunnel: ServerTunnel }> = ({ tunnel }) => {
	const account = usePlayitAccount();
	return <TunnelSetupPromptBody tunnel={tunnel} account={account} />;
};

const TunnelSetupPromptBody: React.FC<{ tunnel: ServerTunnel; account: PlayitAccount }> = ({
	tunnel,
	account,
}) => {
	const { setEnabled } = tunnel;
	// One automatic attempt per mount: a failure leaves a retry button instead
	// of looping on the same error.
	const autoEnableTried = React.useRef(false);
	const [autoEnableFailed, setAutoEnableFailed] = React.useState(false);

	React.useEffect(() => {
		if (account.claimed !== true || autoEnableTried.current) return;
		autoEnableTried.current = true;
		void setEnabled(true).then((ok) => {
			if (!ok) setAutoEnableFailed(true);
		});
	}, [account.claimed, setEnabled]);

	const isWaiting = account.claimState.status === 'pending';

	if (account.claimed === null) return null;

	if (account.claimed) {
		return (
			<div className='flex w-full flex-wrap items-center gap-3 rounded-xl border-2 border-sky-500/40 bg-sky-500/10 p-3 text-sm'>
				<Waypoints className='size-4 shrink-0 text-sky-500' />
				<p className='flex-1 font-semibold'>
					{autoEnableFailed ? "The tunnel couldn't be turned on." : 'Finishing tunnel setup...'}
				</p>
				{autoEnableFailed ? (
					<Button
						size='sm'
						disabled={tunnel.busy}
						onClick={() => {
							setAutoEnableFailed(false);
							void setEnabled(true).then((ok) => setAutoEnableFailed(!ok));
						}}>
						Turn on tunnel
					</Button>
				) : (
					<Loader2 className='size-4 animate-spin text-muted-foreground' />
				)}
			</div>
		);
	}

	return (
		<div className='flex w-full flex-col gap-2 rounded-xl border-2 border-sky-500/40 bg-sky-500/10 p-3 text-sm'>
			<div className='flex flex-wrap items-center gap-3'>
				<Waypoints className='size-4 shrink-0 text-sky-500' />
				<div className='min-w-0 flex-1'>
					<p className='font-semibold'>Link playit.gg to finish tunnel setup</p>
					<p className='text-muted-foreground'>
						You picked a tunnel for this server. It turns on once a free playit.gg account is linked.
					</p>
				</div>
				<Button size='sm' onClick={account.connectAccount} disabled={account.busy || isWaiting}>
					<Plug className='size-4' />
					Link playit.gg
				</Button>
			</div>
			{(isWaiting || account.claimState.status === 'error') && <PlayitAccountStatus account={account} />}
		</div>
	);
};
