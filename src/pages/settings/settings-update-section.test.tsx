import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';

import SettingsUpdateSection from './settings-update-section';

const renderSection = (props: Partial<Parameters<typeof SettingsUpdateSection>[0]> = {}) =>
	render(
		<SettingsUpdateSection
			currentVersion='3.8.0'
			isVersionReady
			updateMessage=''
			errorMessage={null}
			isCheckingUpdate={false}
			isInstallingUpdate={false}
			availableUpdateVersion={null}
			availableUpdateNotes={null}
			onCheckForUpdates={() => {}}
			onInstallUpdate={() => {}}
			liveServerNames={[]}
			{...props}
		/>,
	);

describe('SettingsUpdateSection release notes', () => {
	it('shows the notes of the installed version', () => {
		renderSection();
		expect(screen.getByText("What's new in 3.8.0")).toBeInTheDocument();
		expect(screen.getByText(/Toybox tab/)).toBeInTheDocument();
	});

	it('shows nothing for a version with no notes', () => {
		renderSection({ currentVersion: 'Web build' });
		expect(screen.queryByText(/What's/)).not.toBeInTheDocument();
	});

	it('shows the notes of an available update before installing it', () => {
		renderSection({
			currentVersion: 'Web build',
			availableUpdateVersion: '3.9.0',
			availableUpdateNotes: '### New\n- A shiny thing',
		});
		expect(screen.getByText("What's in 3.9.0")).toBeInTheDocument();
		expect(screen.getByRole('listitem')).toHaveTextContent('A shiny thing');
	});

	it('shows HTML in the notes as text', () => {
		const { container } = renderSection({
			currentVersion: 'Web build',
			availableUpdateVersion: '3.9.0',
			availableUpdateNotes: '- <img src=x onerror=alert(1)> [link](javascript:alert(1))',
		});
		expect(container.querySelector('img, a')).toBeNull();
		expect(screen.getByText('<img src=x onerror=alert(1)> [link](javascript:alert(1))')).toBeInTheDocument();
	});
});
