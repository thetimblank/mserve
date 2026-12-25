import React from 'react';
import ReactDOM from 'react-dom/client';
import './index.css';
import { BrowserRouter, Navigate, Routes, Route } from 'react-router-dom';
import { invoke } from '@tauri-apps/api/core';
import Nav from './components/nav';
import Animations from './lib/animations/lazy';
import { ThemeProvider } from '@/components/theme-provider';
import { SidebarInset, SidebarProvider } from '@/components/ui/sidebar';
import { AppSidebar } from '@/components/app-sidebar';
import { ServersProvider } from './data/servers';
import { ServerUpdatesProvider } from './data/server-updates';
import { ServerRuntimeMonitor } from './components/server-runtime-monitor';
import { NetworksProvider } from './data/networks';
import { NetworkSyncProvider } from './data/network-sync';
import { UserProvider } from './data/user';
import { JavaRuntimesProvider } from './data/java-runtimes';
import { JavaDownloadProvider } from './data/java-download';
import Home from './pages/Home';
import AllServers from './pages/Servers';
import Settings from './pages/Settings';
import Server from './pages/Server';
import NetworkPage from './pages/Network';
import JavaGuide from './pages/JavaGuide';
import { Toaster } from './components/ui/sonner';
import Setup from './pages/Setup';
import MserveRepairDialog from '@/components/mserve-repair-dialog';
import { OnboardingOverlay } from '@/components/onboarding/onboarding-overlay';
import { CloseWarningDialog } from '@/components/close-warning-dialog';
import { AppUpdateNotifier } from '@/components/app-update-notifier';
import { UpdateRescueButton } from '@/components/update-rescue-button';
import { WhatsNewDialog } from '@/components/whats-new-dialog';
import { NativeContextMenu } from '@/components/native-context-menu';
import CreateServerPage from './pages/CreateServer';
import { CreateServerProvider } from './pages/create-server/CreateServerContext';
import Feedback from './pages/Feedback';
import { initSentry, reportError } from './lib/sentry';
import { DISCORD_INVITE_URL } from './lib/mserve-consts';
import { clearAppStorage, THEME_STORAGE_KEY } from './lib/local-storage';
import { SERVER_NETWORKS_PAGE_ENABLED } from './lib/features';


class AppErrorBoundary extends React.Component<{ children: React.ReactNode }, { error: Error | null }> {
	constructor(props: { children: React.ReactNode }) {
		super(props);
		this.state = { error: null };
	}

	static getDerivedStateFromError(error: Error) {
		return { error };
	}

	componentDidCatch(error: Error) {
		console.error('Application failed to render', error);
		reportError(error, { boundary: 'AppErrorBoundary' });
	}

	render() {
		if (!this.state.error) {
			return this.props.children;
		}

		return (
			<div className='flex h-svh w-full items-center justify-center bg-background px-6 text-foreground'>
				<div className='w-full max-w-xl rounded-3xl border-2 bg-card p-8 shadow-2xl'>
					<p className='text-sm font-bold text-muted-foreground uppercase'>
						mserve could not finish loading
					</p>
					<h1 className='mt-3 text-3xl font-semibold'>Sorry, this one's on us.</h1>
					<p className='mt-3 text-sm text-muted-foreground'>
						A rendering error occurred before the interface could open. This is usually caused by a
						browser-side module issue or incompatible local data.
						<br />
						If this keeps happening, tell us on Discord: {DISCORD_INVITE_URL}
					</p>
					<pre className='mt-4 max-h-56 overflow-auto rounded-md border-2 bg-muted/50 p-4 text-xs text-destructive'>
						{this.state.error.message}
					</pre>
					<div className='mt-6 flex flex-wrap gap-3'>
						<button
							type='button'
							className='rounded-xl bg-primary px-4 py-2 text-sm font-medium text-primary-foreground'
							onClick={() => window.location.reload()}>
							Reload app
						</button>
						<button
							type='button'
							className='rounded-xl border-2 px-4 py-2 text-sm font-medium'
							onClick={() => {
								clearAppStorage();
								window.location.reload();
							}}>
							Clear app data and reload [THIS CANNOT BE UNDONE]
						</button>
						<UpdateRescueButton />
					</div>
				</div>
			</div>
		);
	}
}

const RootLayout: React.FC = () => {
	return (
		<BrowserRouter>
			<NativeContextMenu />
			<Animations>
				<ThemeProvider defaultTheme='dark' storageKey={THEME_STORAGE_KEY}>
					<Toaster />
					<SidebarProvider className='h-svh overflow-hidden pt-10'>
						<UserProvider>
							<JavaRuntimesProvider>
								<ServersProvider>
									<ServerUpdatesProvider>
										<NetworksProvider>
											<NetworkSyncProvider>
												<CreateServerProvider>
													<JavaDownloadProvider>
														<ServerRuntimeMonitor />
														<MserveRepairDialog />
														<CloseWarningDialog />
														<AppUpdateNotifier />
														<WhatsNewDialog />
														<Nav />
														<AppSidebar />
														<OnboardingOverlay />
														<SidebarInset className='h-full min-h-0 overflow-hidden'>
															<Routes>
																<Route path='/' element={<Home />} />
																<Route path='/servers' element={<AllServers />} />
																<Route path='/setup' element={<Setup />} />
																<Route path='/java-guide' element={<JavaGuide />} />
																<Route
																	path='/network'
																	element={
																		SERVER_NETWORKS_PAGE_ENABLED ? (
																			<NetworkPage />
																		) : (
																			<Navigate to='/servers' replace />
																		)
																	}
																/>
																<Route path='/servers/new' element={<CreateServerPage />} />
																<Route path='/servers/:serverId/:tab?' element={<Server />} />
																<Route path='/feedback' element={<Feedback />} />
																<Route path='/settings' element={<Settings />} />
															</Routes>
														</SidebarInset>
													</JavaDownloadProvider>
												</CreateServerProvider>
											</NetworkSyncProvider>
										</NetworksProvider>
									</ServerUpdatesProvider>
								</ServersProvider>
							</JavaRuntimesProvider>
						</UserProvider>
					</SidebarProvider>
				</ThemeProvider>
			</Animations>
		</BrowserRouter>
	);
};

initSentry();

void invoke('complete_startup').catch(() => {
	// Ignore failures so startup does not block in browser-only contexts.
});

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
	<React.StrictMode>
		<AppErrorBoundary>
			<RootLayout />
		</AppErrorBoundary>
	</React.StrictMode>,
);
