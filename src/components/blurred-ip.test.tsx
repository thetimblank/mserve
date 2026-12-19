import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { BlurredIp, IpRevealToggle } from './blurred-ip';

const Harness = () => {
	const [revealed, setRevealed] = React.useState(false);
	return (
		<div>
			<IpRevealToggle revealed={revealed} onRevealedChange={setRevealed} />
			<BlurredIp ip='203.0.113.7' revealed={revealed} />
		</div>
	);
};

describe('BlurredIp', () => {
	it('blurs the address and hides it from screen readers until revealed', () => {
		const { unmount } = render(<Harness />);

		const hidden = screen.getByText('203.0.113.7');
		expect(hidden).toHaveClass('blur-[5px]', 'select-none');
		expect(hidden).toHaveAttribute('aria-hidden');
		expect(screen.getByText('IP address hidden')).toBeInTheDocument();

		fireEvent.click(screen.getByRole('button', { name: 'Show IP addresses' }));
		expect(screen.getByText('203.0.113.7')).not.toHaveClass('blur-[5px]');
		expect(screen.queryByText('IP address hidden')).not.toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Hide IP addresses' })).toHaveAttribute('aria-pressed', 'true');

		// Leaving the page and coming back starts hidden again.
		unmount();
		render(<Harness />);
		expect(screen.getByText('IP address hidden')).toBeInTheDocument();
	});
});
