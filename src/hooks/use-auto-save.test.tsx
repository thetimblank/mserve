import React from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { AUTO_SAVE_DELAY_MS, isTextEntryElement, useAutoSave } from './use-auto-save';

/** A text field and a checkbox, saved the way the settings editors save them. */
type EditorProps = { save: (value: string) => Promise<void>; delayMs?: number | null; enabled?: boolean };

const Editor: React.FC<EditorProps> = ({ save, delayMs, enabled }) => {
	const [saved, setSaved] = React.useState('');
	const [text, setText] = React.useState('');
	const [checked, setChecked] = React.useState(false);
	const value = `${text}|${checked}`;
	const { status, flush, retry } = useAutoSave({
		changeKey: value,
		isDirty: value !== (saved || '|false'),
		delayMs,
		enabled,
		save: async () => {
			await save(value);
			setSaved(value);
		},
	});
	return (
		<div onBlur={flush}>
			<input aria-label='Name' value={text} onChange={(event) => setText(event.target.value)} />
			<input
				type='checkbox'
				aria-label='Enabled'
				checked={checked}
				onChange={(event) => setChecked(event.target.checked)}
			/>
			<button type='button'>Elsewhere</button>
			<button type='button' onClick={() => void retry()}>
				Retry
			</button>
			<span data-testid='status'>{status}</span>
		</div>
	);
};

const typeInto = (field: HTMLElement, value: string) => {
	act(() => field.focus());
	fireEvent.change(field, { target: { value } });
};

describe('useAutoSave', () => {
	beforeEach(() => {
		vi.useFakeTimers();
	});
	afterEach(() => {
		vi.useRealTimers();
	});

	it('saves typing after a pause, not on every keystroke', async () => {
		const save = vi.fn(async () => {});
		render(<Editor save={save} />);
		const name = screen.getByLabelText('Name');

		typeInto(name, 'N');
		typeInto(name, 'No');
		await act(() => vi.advanceTimersByTimeAsync(AUTO_SAVE_DELAY_MS - 100));
		typeInto(name, 'Notch');
		await act(() => vi.advanceTimersByTimeAsync(AUTO_SAVE_DELAY_MS - 100));
		expect(save).not.toHaveBeenCalled();

		await act(() => vi.advanceTimersByTimeAsync(200));
		expect(save.mock.calls).toEqual([['Notch|false']]);
		expect(screen.getByTestId('status')).toHaveTextContent('saved');
	});

	it('saves at once when the field loses focus', async () => {
		const save = vi.fn(async () => {});
		render(<Editor save={save} />);
		const name = screen.getByLabelText('Name');

		typeInto(name, 'Notch');
		await act(async () => screen.getByRole('button', { name: 'Elsewhere' }).focus());

		expect(save.mock.calls).toEqual([['Notch|false']]);
		// The pause that follows has nothing left to save.
		await act(() => vi.advanceTimersByTimeAsync(AUTO_SAVE_DELAY_MS * 2));
		expect(save).toHaveBeenCalledTimes(1);
	});

	it('saves a control (a checkbox) the moment it changes', async () => {
		const save = vi.fn(async () => {});
		render(<Editor save={save} />);

		await act(async () => fireEvent.click(screen.getByLabelText('Enabled')));

		expect(save.mock.calls).toEqual([['|true']]);
	});

	it('with no delay, waits for the blur however long the pause', async () => {
		const save = vi.fn(async () => {});
		render(<Editor save={save} delayMs={null} />);
		const name = screen.getByLabelText('Name');

		typeInto(name, 'No');
		await act(() => vi.advanceTimersByTimeAsync(AUTO_SAVE_DELAY_MS * 10));
		expect(save).not.toHaveBeenCalled();

		await act(async () => name.blur());
		expect(save.mock.calls).toEqual([['No|false']]);
	});

	it('never runs two saves at once: an edit made during one saves after it', async () => {
		let finish: () => void = () => {};
		const save = vi.fn(
			(value: string) =>
				new Promise<void>((resolve) => {
					if (value.startsWith('A|')) finish = resolve;
					else resolve();
				}),
		);
		render(<Editor save={save} />);
		const name = screen.getByLabelText('Name');

		typeInto(name, 'A');
		await act(async () => name.blur());
		typeInto(name, 'AB');
		await act(async () => name.blur());
		expect(save.mock.calls).toEqual([['A|false']]);

		await act(async () => finish());
		expect(save.mock.calls).toEqual([['A|false'], ['AB|false']]);
	});

	it('does not retry a failed save until the next edit', async () => {
		const save = vi.fn(async () => {
			throw new Error('invalid');
		});
		render(<Editor save={save} />);
		const name = screen.getByLabelText('Name');

		typeInto(name, 'bad');
		await act(async () => name.blur());
		expect(screen.getByTestId('status')).toHaveTextContent('failed');
		await act(async () => name.focus());
		await act(async () => name.blur());
		expect(save).toHaveBeenCalledTimes(1);

		typeInto(name, 'bad!');
		await act(async () => name.blur());
		expect(save).toHaveBeenCalledTimes(2);
	});
});

describe('useAutoSave when things go wrong', () => {
	it('tries a failed save again as it is when asked to', async () => {
		const save = vi.fn().mockRejectedValueOnce(new Error('file in use')).mockResolvedValue(undefined);
		render(<Editor save={save} />);

		await act(async () => fireEvent.click(screen.getByLabelText('Enabled')));
		expect(screen.getByTestId('status')).toHaveTextContent('failed');

		await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Retry' })));
		expect(save.mock.calls).toEqual([['|true'], ['|true']]);
		expect(screen.getByTestId('status')).toHaveTextContent('saved');
	});

	it('still runs a save asked for before the editor got locked', async () => {
		let finish: () => void = () => {};
		const save = vi.fn(
			(value: string) =>
				new Promise<void>((resolve) => {
					if (value === '|true') finish = resolve;
					else resolve();
				}),
		);
		const { rerender } = render(<Editor save={save} />);
		const name = screen.getByLabelText('Name');

		await act(async () => fireEvent.click(screen.getByLabelText('Enabled')));
		typeInto(name, 'Notch');
		await act(async () => name.blur());
		rerender(<Editor save={save} enabled={false} />);
		await act(async () => finish());

		expect(save.mock.calls).toEqual([['|true'], ['Notch|true']]);
	});

	it('saves an edit when the editor closes, also while locked', async () => {
		const save = vi.fn(async () => {});
		const { rerender, unmount } = render(<Editor save={save} />);

		typeInto(screen.getByLabelText('Name'), 'Notch');
		rerender(<Editor save={save} enabled={false} />);
		await act(async () => unmount());

		expect(save.mock.calls).toEqual([['Notch|false']]);
	});
});

describe('isTextEntryElement', () => {
	it('tells fields typed into from controls', () => {
		const make = (html: string) => {
			const host = document.createElement('div');
			host.innerHTML = html;
			return host.firstElementChild;
		};
		expect(isTextEntryElement(make('<input />'))).toBe(true);
		expect(isTextEntryElement(make('<input type="number" />'))).toBe(true);
		expect(isTextEntryElement(make('<textarea></textarea>'))).toBe(true);
		expect(isTextEntryElement(make('<span role="slider"></span>'))).toBe(true);
		expect(isTextEntryElement(make('<input type="checkbox" />'))).toBe(false);
		expect(isTextEntryElement(make('<button></button>'))).toBe(false);
		expect(isTextEntryElement(null)).toBe(false);
	});
});
