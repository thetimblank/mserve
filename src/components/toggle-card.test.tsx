import React from 'react';
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { createPortal } from 'react-dom';
import { ToggleCard } from './toggle-card';

const Harness: React.FC<{
	initial?: boolean;
	disabled?: boolean;
	onChange?: (next: boolean) => void;
}> = ({ initial = false, disabled, onChange }) => {
	const [checked, setChecked] = React.useState(initial);
	return (
		<ToggleCard
			id='demo'
			title='Restart after a crash'
			description='Brings the server back up.'
			checked={checked}
			disabled={disabled}
			onCheckedChange={(next) => {
				setChecked(next);
				onChange?.(next);
			}}
			titleAddon={<button type='button'>Help</button>}>
			<input aria-label='Minutes' />
			<p>Extra content</p>
		</ToggleCard>
	);
};

const card = () => document.querySelector<HTMLElement>('[data-slot="toggle-card"]')!;

describe('ToggleCard click rules', () => {
	it('toggles when the card background is clicked', () => {
		const onChange = vi.fn();
		render(<Harness onChange={onChange} />);
		fireEvent.click(card());
		expect(onChange).toHaveBeenCalledExactlyOnceWith(true);
		expect(screen.getByRole('checkbox')).toBeChecked();
	});

	it.each(['Restart after a crash', 'Brings the server back up.'])('toggles once when "%s" is clicked', (text) => {
		const onChange = vi.fn();
		render(<Harness onChange={onChange} />);
		fireEvent.click(screen.getByText(text));
		expect(onChange).toHaveBeenCalledExactlyOnceWith(true);
	});

	it('toggles once when the checkbox itself is clicked', () => {
		const onChange = vi.fn();
		render(<Harness onChange={onChange} />);
		fireEvent.click(screen.getByRole('checkbox'));
		expect(onChange).toHaveBeenCalledExactlyOnceWith(true);
	});

	it('ignores clicks on the title addon', () => {
		const onChange = vi.fn();
		render(<Harness onChange={onChange} />);
		fireEvent.click(screen.getByRole('button', { name: 'Help' }));
		expect(onChange).not.toHaveBeenCalled();
	});

	it('ignores clicks inside the revealed children', () => {
		const onChange = vi.fn();
		render(<Harness initial onChange={onChange} />);
		fireEvent.click(screen.getByLabelText('Minutes'));
		fireEvent.click(screen.getByText('Extra content'));
		expect(onChange).not.toHaveBeenCalled();
		expect(screen.getByRole('checkbox')).toBeChecked();
	});

	it('ignores clicks inside a popup portaled out of the addon', () => {
		const onChange = vi.fn();
		render(
			<ToggleCard
				id='portal'
				title='Title'
				checked={false}
				onCheckedChange={onChange}
				titleAddon={createPortal(<p>Help slide text</p>, document.body)}
			/>,
		);
		fireEvent.click(screen.getByText('Help slide text'));
		expect(onChange).not.toHaveBeenCalled();
	});

	it('does nothing while disabled', () => {
		const onChange = vi.fn();
		render(<Harness disabled onChange={onChange} />);
		fireEvent.click(card());
		fireEvent.click(screen.getByText('Restart after a crash'));
		expect(onChange).not.toHaveBeenCalled();
	});
});
