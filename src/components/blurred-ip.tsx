import { Eye, EyeOff } from 'lucide-react';

import { Button } from '@/components/ui/button';
import { cn } from '@/lib/utils';

/**
 * Shows an IP address blurred unless `revealed`, so it can't be read off a
 * screenshot or a stream. Keep the `revealed` state in the page component (it is
 * off by default and resets when the page unmounts) and pair it with an
 * {@link IpRevealToggle} in the section header. Used by the banned-ips.json table
 * and the Players panel.
 */
export const BlurredIp = ({ ip, revealed, className }: { ip: string; revealed: boolean; className?: string }) => {
	if (revealed) {
		return <span className={cn('font-mono', className)}>{ip}</span>;
	}
	return (
		<span className={cn('inline-block', className)} data-ip-hidden=''>
			<span aria-hidden className='font-mono blur-[5px] select-none'>
				{ip}
			</span>
			<span className='sr-only'>IP address hidden</span>
		</span>
	);
};

/** The eye button that shows or hides every {@link BlurredIp} in a section. */
export const IpRevealToggle = ({
	revealed,
	onRevealedChange,
	className,
}: {
	revealed: boolean;
	onRevealedChange: (revealed: boolean) => void;
	className?: string;
}) => {
	const label = revealed ? 'Hide IP addresses' : 'Show IP addresses';
	return (
		<Button
			type='button'
			variant='ghost'
			size='icon-xs'
			aria-label={label}
			aria-pressed={revealed}
			title={label}
			onClick={() => onRevealedChange(!revealed)}
			className={cn('text-muted-foreground hover:text-foreground', className)}>
			{revealed ? <EyeOff /> : <Eye />}
		</Button>
	);
};
