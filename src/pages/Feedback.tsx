import React from 'react';
import { m } from 'motion/react';
import { Link } from 'react-router-dom';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Bug, Check, Copy, Lightbulb, MessageCircle, Send } from 'lucide-react';
import { toast } from 'sonner';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { Label } from '@/components/ui/label';
import { SegmentedControl, type SegmentedControlOption } from '@/components/ui/segmented-control';
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard';
import { DISCORD_INVITE_URL } from '@/lib/mserve-consts';
import {
	APP_VERSION,
	PLATFORM,
	type UserReportResult,
	isReportingAvailable,
	scrubHomeDirs,
	sendUserReport,
} from '@/lib/sentry';

type FeedbackMode = 'bug' | 'feedback';

const FEEDBACK_MODE_OPTIONS: SegmentedControlOption<FeedbackMode>[] = [
	{ value: 'bug', label: 'Report a Bug', icon: Bug },
	{ value: 'feedback', label: 'Share Feedback', icon: Lightbulb },
];

// Together these stay under the 4096 characters Sentry keeps of a message.
const MAX_DESCRIPTION_LENGTH = 2500;
const MAX_STEPS_LENGTH = 1500;

const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

const SEND_ERRORS: Record<Exclude<UserReportResult, 'sent'>, string> = {
	failed: 'Your report was not sent. You may be offline, something may be blocking the connection, or too many reports were sent recently. Your text is still here: try again later, or copy it to Discord.',
	'rate-limited':
		'Your report was not sent because too many reports are arriving right now. Your text is still here: try again later, or copy it to Discord.',
};

const buildReportMessage = (description: string, steps: string): string =>
	[description.trim(), steps.trim() && `Steps to reproduce:\n${steps.trim()}`].filter(Boolean).join('\n\n');

const Feedback: React.FC = () => {
	const [mode, setMode] = React.useState<FeedbackMode>('bug');
	const [description, setDescription] = React.useState('');
	const [steps, setSteps] = React.useState('');
	const [email, setEmail] = React.useState('');
	const [isSending, setIsSending] = React.useState(false);
	const [outcome, setOutcome] = React.useState<{ sent: boolean; text: string } | null>(null);
	const [isEmailInvalid, setIsEmailInvalid] = React.useState(false);
	const { copied, copy } = useCopyToClipboard();

	const isBug = mode === 'bug';
	const hasText = Boolean(description.trim());
	const message = buildReportMessage(description, isBug ? steps : '');
	const hasFailed = outcome?.sent === false;

	const handleModeChange = (next: FeedbackMode) => {
		setMode(next);
		setOutcome(null);
	};

	const handleSend = async () => {
		const address = email.trim();
		if (address && !EMAIL_PATTERN.test(address)) {
			setIsEmailInvalid(true);
			return;
		}
		setOutcome(null);
		setIsSending(true);
		const result = await sendUserReport({ kind: mode, message, email: address || undefined }).catch(
			(): UserReportResult => 'failed',
		);
		setIsSending(false);
		if (result === 'sent') {
			const text = isBug ? 'Bug report sent. Thank you!' : 'Feedback sent. Thank you!';
			setDescription('');
			// Feedback mode leaves the steps out, so they were not sent.
			if (isBug) setSteps('');
			setOutcome({ sent: true, text });
			toast.success(text);
		} else {
			setOutcome({ sent: false, text: SEND_ERRORS[result] });
			toast.error('Your report was not sent.');
		}
	};

	// Meant for a public channel, so home folder names go here too.
	const handleCopy = () => {
		const title = isBug ? 'bug report' : 'feedback';
		copy(scrubHomeDirs(`mserve ${title} (mserve ${APP_VERSION} on ${PLATFORM})\n\n${message}`));
	};
	const handleOpenDiscord = () => void openUrl(DISCORD_INVITE_URL);

	return (
		<main className='h-full px-12 py-18 w-full overflow-y-auto app-scroll-area'>
			<div className='flex flex-col max-w-3xl'>
				<m.h1
					initial={{ y: 50, opacity: 0 }}
					whileInView={{ y: 0, opacity: 1 }}
					transition={{ type: 'spring', duration: 0.5, bounce: 0 }}
					className='text-3xl flex gap-5 items-center font-black mb-2 w-fit'>
					Feedback &amp; Bug Reports
				</m.h1>
				<m.p
					initial={{ y: 50, opacity: 0 }}
					whileInView={{ y: 0, opacity: 1 }}
					transition={{ type: 'spring', duration: 0.5, delay: 0.05, bounce: 0 }}
					className='text-muted-foreground mb-6'>
					{isReportingAvailable
						? 'Found a bug or have an idea? Send it to the developer from here, or come chat with us on Discord.'
						: 'Found a bug or have an idea? Write it down, copy it, and paste it into our Discord.'}
				</m.p>

				<div className='space-y-6'>
					<m.div
						initial={{ scale: 0.75, y: 10, opacity: 0 }}
						whileInView={{ scale: 1, y: 0, opacity: 1 }}
						transition={{ type: 'spring', duration: 0.5, bounce: 0 }}
						className='w-fit'>
						<SegmentedControl
							aria-label='Feedback type'
							value={mode}
							onValueChange={handleModeChange}
							options={FEEDBACK_MODE_OPTIONS}
						/>
					</m.div>

					<m.div
						key={mode}
						initial={{ scale: 0.75, y: 10, opacity: 0 }}
						whileInView={{ scale: 1, y: 0, opacity: 1 }}
						transition={{ type: 'spring', duration: 0.5, delay: 0.05, bounce: 0 }}>
						<Card className='border-none bg-secondary/60'>
							<CardHeader>
								<CardTitle className='flex items-center gap-2'>
									{isBug ? <Bug className='w-5 h-5' /> : <Lightbulb className='w-5 h-5' />}
									{isBug ? 'Report a Bug' : 'Share Feedback'}
								</CardTitle>
								<CardDescription>
									{isBug
										? 'Tell us what went wrong. The more detail, the better.'
										: 'Suggest a feature, an improvement, or just tell us what you think.'}
								</CardDescription>
							</CardHeader>
							<CardContent className='space-y-4'>
								<div className='space-y-2'>
									<Label htmlFor='feedback-description'>{isBug ? 'What happened?' : 'Your feedback'}</Label>
									<Textarea
										id='feedback-description'
										value={description}
										onChange={(e) => setDescription(e.target.value)}
										disabled={isSending}
										maxLength={MAX_DESCRIPTION_LENGTH}
										placeholder={
											isBug
												? 'Describe the bug: what you expected vs. what actually happened.'
												: 'What would make mserve better for you?'
										}
										className='min-h-28'
									/>
								</div>

								{isBug && (
									<div className='space-y-2'>
										<Label htmlFor='feedback-steps'>
											Steps to reproduce <span className='text-muted-foreground font-normal'>(optional)</span>
										</Label>
										<Textarea
											id='feedback-steps'
											value={steps}
											onChange={(e) => setSteps(e.target.value)}
											disabled={isSending}
											maxLength={MAX_STEPS_LENGTH}
											placeholder={'1. Go to…\n2. Click…\n3. See the error'}
											className='min-h-24'
										/>
									</div>
								)}

								{isReportingAvailable && (
									<div className='space-y-2'>
										<Label htmlFor='feedback-email'>
											Email{' '}
											<span className='text-muted-foreground font-normal'>(optional, only to reply to you)</span>
										</Label>
										<Input
											id='feedback-email'
											type='email'
											value={email}
											onChange={(e) => {
												setEmail(e.target.value);
												setIsEmailInvalid(false);
											}}
											disabled={isSending}
											aria-invalid={isEmailInvalid}
											placeholder='you@example.com'
											className='max-w-sm'
										/>
										{isEmailInvalid && (
											<p role='alert' className='text-sm text-destructive'>
												Enter a valid email address, or leave it empty.
											</p>
										)}
									</div>
								)}

								{outcome && (
									<p
										role={outcome.sent ? 'status' : 'alert'}
										className={outcome.sent ? 'text-sm' : 'text-sm text-destructive'}>
										{outcome.text}
									</p>
								)}

								<div className='flex flex-wrap gap-3 pt-1'>
									{isReportingAvailable && (
										<Button onClick={() => void handleSend()} disabled={isSending || !hasText}>
											<Send className='w-4 h-4' />
											{isSending ? 'Sending…' : isBug ? 'Send bug report' : 'Send feedback'}
										</Button>
									)}
									{(!isReportingAvailable || hasFailed) && (
										<Button
											variant={isReportingAvailable ? 'secondary' : 'default'}
											onClick={handleCopy}
											disabled={!hasText}>
											{copied ? <Check className='w-4 h-4' /> : <Copy className='w-4 h-4' />}
											{copied ? 'Copied' : 'Copy report'}
										</Button>
									)}
									<Button variant='secondary' onClick={handleOpenDiscord}>
										<MessageCircle className='w-4 h-4' />
										Join our Discord
									</Button>
								</div>
								<p className='text-xs text-muted-foreground'>
									{isReportingAvailable
										? `Reports go privately to the developer through Sentry. Attached: what you typed above (your email only if you enter one), your app version (${APP_VERSION}) and your platform (${PLATFORM}). Home folder names mserve recognizes in your text are replaced with ~.`
										: `This build of mserve can't send reports from inside the app. The copied report holds your text, your app version (${APP_VERSION}) and your platform (${PLATFORM}). Other Discord members can read what you post there.`}{' '}
									<Link to='/settings#privacy' className='text-foreground underline underline-offset-4'>
										Privacy Policy
									</Link>
								</p>
							</CardContent>
						</Card>
					</m.div>
				</div>
			</div>
		</main>
	);
};

export default Feedback;
