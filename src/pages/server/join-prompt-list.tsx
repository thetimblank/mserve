import React from 'react';
import { Link } from 'react-router-dom';
import { ShieldX, UserPlus, X } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { isJoinPromptPulsing, type JoinPrompt } from '@/lib/join-prompts';
import { cn } from '@/lib/utils';

type Props = {
	prompts: readonly JoinPrompt[];
	/** For the pulse: the clock the prompts were filtered with. */
	now: number;
	/** The whitelist.json settings page. */
	whitelistUrl: string;
	disabled: boolean;
	onAdd: (player: string) => void;
	onDismiss: (player: string) => void;
};

/**
 * The players panel's "tried to join (not whitelisted)" rows. A new or
 * repeated attempt pulses its row in the accent color for a few seconds; with
 * reduced motion the highlight shows without the pulse.
 */
export const JoinPromptList: React.FC<Props> = ({ prompts, now, whitelistUrl, disabled, onAdd, onDismiss }) => {
	if (prompts.length === 0) return null;
	return (
		<div className='border-b-2 px-6 py-2 dark:border-background/60'>
			<ul aria-live='polite' aria-label='Join attempts' className='divide-y-2'>
				{prompts.map((prompt) => {
					const pulsing = isJoinPromptPulsing(prompt, now);
					return (
						<li key={prompt.player.toLowerCase()} className='relative py-2' data-pulsing={pulsing || undefined}>
							{pulsing && (
								// Keyed by the attempt, so a repeat restarts the pulse.
								<span
									key={prompt.lastAt}
									aria-hidden
									data-testid='join-prompt-pulse'
									className='pointer-events-none absolute inset-y-0.5 -inset-x-3 rounded-lg bg-accent/20 motion-safe:animate-pulse'
								/>
							)}
							<div className='relative flex items-start gap-3'>
								<span
									className={cn(
										'flex size-7 shrink-0 items-center justify-center rounded-lg [&_svg]:size-4',
										'bg-accent/15 text-accent',
									)}>
									<ShieldX />
								</span>
								<div className='min-w-0 flex-1'>
									<p className='text-sm'>
										<span className='font-medium break-all'>{prompt.player}</span> tried to join (not
										whitelisted)
										{prompt.attempts > 1 && (
											<span className='ml-1.5 text-xs text-muted-foreground tabular-nums'>
												×{prompt.attempts}
											</span>
										)}
									</p>
									<div className='mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1'>
										<Button
											size='sm'
											variant='secondary'
											disabled={disabled}
											onClick={() => onAdd(prompt.player)}>
											<UserPlus />
											Add to whitelist
										</Button>
										<Link
											to={whitelistUrl}
											className='text-xs text-muted-foreground underline underline-offset-4 hover:text-foreground'>
											Whitelist
										</Link>
									</div>
								</div>
								<Button
									variant='ghost'
									size='icon-xs'
									aria-label={`Dismiss ${prompt.player}`}
									title='Dismiss'
									onClick={() => onDismiss(prompt.player)}
									className='text-muted-foreground hover:text-foreground'>
									<X />
								</Button>
							</div>
						</li>
					);
				})}
			</ul>
		</div>
	);
};
