import React from 'react';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { TooltipProvider } from '@/components/ui/tooltip';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { CreateServerProvider, useCreateServer } from '../CreateServerContext';
import { CREATE_SERVER_SLIDE_INDEX } from '../create-server-flow';
import SlideConnect from './SlideConnect';

vi.mock('sonner', () => ({ toast: { error: vi.fn(), success: vi.fn() } }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));
vi.mock('@/data/servers', () => ({ useServers: () => ({ servers: [], addServer: vi.fn() }) }));
vi.mock('@/data/user', () => ({
	useUser: () => ({
		user: { servers_root_path: 'C:/servers', java_installation_default: '' },
		updateUserField: vi.fn(),
	}),
}));
vi.mock('@/data/java-runtimes', () => ({ useJavaRuntimes: () => ({ runtimes: [], waitForRuntimes: vi.fn() }) }));
vi.mock('@/hooks/use-storage-recommendation', () => ({
	useStorageRecommendation: () => ({ recommendation: null }),
}));

beforeAll(() => {
	// SlideShell animates with `whileInView`, which jsdom has no observer for.
	globalThis.IntersectionObserver ??= class {
		observe() {}
		unobserve() {}
		disconnect() {}
		takeRecords() {
			return [];
		}
	} as unknown as typeof IntersectionObserver;
});

/** Shows the wizard state the slide writes, next to the slide. */
const Probe: React.FC = () => {
	const { hostingChoice, upnpAutoForward, slide } = useCreateServer();
	return (
		<output data-testid='probe'>
			{JSON.stringify({ hostingChoice, upnpAutoForward, slide })}
		</output>
	);
};

const readProbe = () =>
	JSON.parse(screen.getByTestId('probe').textContent ?? '{}') as {
		hostingChoice: string | null;
		upnpAutoForward: boolean;
		slide: number;
	};

const renderSlide = (claimed: boolean) => {
	mockInvoke('get_playit_status', () => ({ claimed }));
	return render(
		<MemoryRouter>
			<TooltipProvider>
				<CreateServerProvider>
					<SlideConnect />
					<Probe />
				</CreateServerProvider>
			</TooltipProvider>
		</MemoryRouter>,
	);
};

const continueButton = () => screen.getByRole('button', { name: /continue/i });

describe('SlideConnect', () => {
	it('preselects nothing and unlocks Continue once a card is picked', () => {
		renderSlide(false);
		for (const radio of screen.getAllByRole('radio')) {
			expect(radio).toHaveAttribute('aria-checked', 'false');
		}
		expect(continueButton()).toBeDisabled();

		fireEvent.click(screen.getByRole('radio', { name: /only my network/i }));
		expect(continueButton()).toBeEnabled();
		expect(readProbe().hostingChoice).toBe('local');
		expect(screen.getByText('Change this anytime in Settings > Network.')).toBeInTheDocument();

		fireEvent.click(continueButton());
		expect(readProbe().slide).not.toBe(CREATE_SERVER_SLIDE_INDEX.intro);
	});

	it('offers to link playit.gg for a tunnel without an account', async () => {
		renderSlide(false);
		fireEvent.click(screen.getByRole('radio', { name: /tunnel/i }));
		expect(readProbe().hostingChoice).toBe('tunnel');

		const link = await screen.findByRole('button', { name: /link playit\.gg/i });
		// Linking can be skipped: Continue is already open.
		expect(continueButton()).toBeEnabled();

		mockInvoke('start_playit_claim', () => 'https://playit.gg/claim/abc');
		fireEvent.click(link);
		await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('start_playit_claim', undefined));
	});

	it('shows no link button when the account is already linked', async () => {
		renderSlide(true);
		fireEvent.click(screen.getByRole('radio', { name: /tunnel/i }));
		expect(await screen.findByText('Connected.')).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: /link playit\.gg/i })).toBeNull();
	});

	it('defaults the UPnP checkbox on for port forwarding and links the manual guide', () => {
		renderSlide(false);
		fireEvent.click(screen.getByRole('radio', { name: /port forwarding/i }));
		const upnp = screen.getByRole('checkbox', { name: /let mserve try upnp automatically/i });
		expect(upnp).toBeChecked();
		expect(screen.getByRole('link', { name: /manual setup guide/i })).toHaveAttribute('href', '/setup');

		fireEvent.click(upnp);
		expect(readProbe()).toMatchObject({ hostingChoice: 'port-forward', upnpAutoForward: false });
	});
});
