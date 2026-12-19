import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';

import type { Server } from '@/data/servers';
import { createProvider } from '@/lib/server-provider';
import { mockInvoke } from '@/test/tauri-mock';

import { JavaProviderSettingsSection } from './java-provider-section';
import { TelemetryRconSettingsSection } from './telemetry-rcon-section';

const experience = { isBeginner: false, isAdvanced: false };
vi.mock('@/data/user', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/user')>()),
	useExperience: () => experience,
}));
vi.mock('@/data/java-download', () => ({ useJavaDownload: () => ({ ensureJava: vi.fn() }) }));
vi.mock('../java-runtime-select', () => ({ default: () => <div>runtime select</div> }));

vi.mock('./context', () => ({
	useEditServerSettings: () => ({
		server: { directory: 'C:/servers/Survival' },
		settingsForm: {
			provider: createProvider('paper'),
			java_installation: '',
			custom_flags: [],
			telemetry_host: '127.0.0.1',
			telemetry_port: 25565,
		},
		updateProvider: vi.fn(),
		updateSettingsField: vi.fn(),
		toggleSupportedTelemetry: vi.fn(),
		providerCommandSupport: { supportsTpsCommand: true, supportsVersionCommand: true },
		jdkVersionsDraft: '',
		setJdkVersionsDraft: vi.fn(),
		globalJavaDefault: 'java',
		javaRuntimes: [],
		effectiveJavaRuntimeLabel: null,
		customFlagsDraft: '',
		setCustomFlagsDraft: vi.fn(),
		runCommandPreview: 'java -jar server.jar',
		javaResolution: { status: 'resolved', pinned: false, requirement: { recommendedMajor: 21 } },
		settingsError: null,
		isFormLocked: false,
	}),
}));

const server = { directory: 'C:/servers/Survival' } as Server;

beforeEach(() => {
	experience.isBeginner = false;
	experience.isAdvanced = false;
	mockInvoke('get_server_rcon', () => true);
	mockInvoke('set_server_rcon', () => undefined);
});

describe('TelemetryRconSettingsSection', () => {
	it('shows the telemetry checkboxes and the RCON toggle together', () => {
		render(<TelemetryRconSettingsSection server={server} disabled={false} showRcon />);
		expect(screen.getByText('Supported telemetry')).toBeInTheDocument();
		expect(screen.getByRole('checkbox', { name: 'Let mserve use RCON' })).toBeInTheDocument();
	});

	it('hides the RCON toggle for a proxy', () => {
		render(<TelemetryRconSettingsSection server={server} disabled={false} showRcon={false} />);
		expect(screen.getByText('Supported telemetry')).toBeInTheDocument();
		expect(screen.queryByRole('checkbox', { name: 'Let mserve use RCON' })).not.toBeInTheDocument();
	});

	it('keeps the telemetry target (host and port) Advanced only', () => {
		const { unmount } = render(<TelemetryRconSettingsSection server={server} disabled={false} showRcon />);
		expect(screen.queryByLabelText('Telemetry host')).not.toBeInTheDocument();
		unmount();

		experience.isAdvanced = true;
		render(<TelemetryRconSettingsSection server={server} disabled={false} showRcon />);
		expect(screen.getByLabelText('Telemetry host')).toBeInTheDocument();
		expect(screen.getByLabelText('Telemetry port')).toBeInTheDocument();
	});

	it('no longer carries the provider grid', () => {
		experience.isAdvanced = true;
		render(<TelemetryRconSettingsSection server={server} disabled={false} showRcon />);
		expect(screen.queryByLabelText('Provider name')).not.toBeInTheDocument();
	});
});

describe('JavaProviderSettingsSection', () => {
	it('shows the Java runtime without the provider grid below Advanced', () => {
		render(
			<MemoryRouter>
				<JavaProviderSettingsSection />
			</MemoryRouter>,
		);
		expect(screen.getByText('Java runtime')).toBeInTheDocument();
		expect(screen.queryByText('Provider')).not.toBeInTheDocument();
		expect(screen.queryByLabelText('Provider name')).not.toBeInTheDocument();
	});

	it('adds the flags, start command and then the provider grid at Advanced', () => {
		experience.isAdvanced = true;
		render(
			<MemoryRouter>
				<JavaProviderSettingsSection />
			</MemoryRouter>,
		);
		const flags = screen.getByText('Extra launch flags');
		const provider = screen.getByText('Provider');
		expect(screen.getByText('Resolved start command preview')).toBeInTheDocument();
		expect(screen.getByLabelText('Minecraft version')).toBeInTheDocument();
		// The provider grid comes last.
		expect(flags.compareDocumentPosition(provider) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
	});
});
