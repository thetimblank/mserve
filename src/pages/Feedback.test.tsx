import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter } from 'react-router-dom';
import Feedback from './Feedback';

const report = vi.hoisted(() => ({ available: true, send: vi.fn() }));

vi.mock('@/lib/sentry', () => ({
	APP_VERSION: '1.2.3',
	PLATFORM: 'Linux',
	get isReportingAvailable() {
		return report.available;
	},
	scrubHomeDirs: (value: unknown) => value,
	sendUserReport: report.send,
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const renderPage = () =>
	render(
		<MemoryRouter>
			<Feedback />
		</MemoryRouter>,
	);

const type = (label: RegExp, value: string) =>
	fireEvent.change(screen.getByLabelText(label), { target: { value } });

describe('Feedback', () => {
	beforeEach(() => {
		report.available = true;
		report.send.mockReset();
	});

	it('sends the description, steps and email, then clears the text', async () => {
		report.send.mockResolvedValue('sent');
		renderPage();
		type(/What happened/, 'It broke');
		type(/Steps to reproduce/, '1. Click');
		type(/Email/, 'me@example.com');
		fireEvent.click(screen.getByRole('button', { name: 'Send bug report' }));

		expect(await screen.findByRole('status')).toHaveTextContent('Bug report sent');
		expect(report.send).toHaveBeenCalledWith({
			kind: 'bug',
			message: 'It broke\n\nSteps to reproduce:\n1. Click',
			email: 'me@example.com',
		});
		expect(screen.getByLabelText(/What happened/)).toHaveValue('');
	});

	it.each(['failed', 'rate-limited'])('keeps the text and offers a copy when the send is %s', async (result) => {
		report.send.mockResolvedValue(result);
		renderPage();
		type(/What happened/, 'It broke');
		fireEvent.click(screen.getByRole('button', { name: 'Send bug report' }));

		expect(await screen.findByRole('alert')).toHaveTextContent('not sent');
		expect(screen.queryByRole('status')).not.toBeInTheDocument();
		expect(screen.getByLabelText(/What happened/)).toHaveValue('It broke');
		expect(screen.getByRole('button', { name: 'Copy report' })).toBeEnabled();
	});

	it('does not send with an email that cannot be one', () => {
		renderPage();
		type(/What happened/, 'It broke');
		type(/Email/, 'me at example');
		fireEvent.click(screen.getByRole('button', { name: 'Send bug report' }));

		expect(screen.getByRole('alert')).toHaveTextContent('valid email');
		expect(report.send).not.toHaveBeenCalled();
	});

	it('links to the privacy policy', () => {
		renderPage();
		expect(screen.getByRole('link', { name: 'Privacy Policy' })).toHaveAttribute('href', '/settings#privacy');
	});

	it('offers a copy and Discord, and no send button, in a build without reporting', async () => {
		report.available = false;
		const writeText = vi.fn().mockResolvedValue(undefined);
		Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
		renderPage();
		type(/What happened/, 'It broke');

		expect(screen.queryByRole('button', { name: /^Send/ })).not.toBeInTheDocument();
		expect(screen.queryByLabelText(/Email/)).not.toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Join our Discord' })).toBeInTheDocument();
		fireEvent.click(screen.getByRole('button', { name: 'Copy report' }));

		expect(writeText).toHaveBeenCalledWith('mserve bug report (mserve 1.2.3 on Linux)\n\nIt broke');
		await waitFor(() => expect(screen.getByRole('button', { name: 'Copied' })).toBeInTheDocument());
	});
});
