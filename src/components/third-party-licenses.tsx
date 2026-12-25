import React from 'react';
import { ChevronRight } from 'lucide-react';
import { Spinner } from '@/components/ui/spinner';
import { loadThirdPartyLicenses, type ThirdPartyLicense } from '@/lib/third-party-licenses';

const License: React.FC<{ license: ThirdPartyLicense }> = ({ license: { license, packages, text } }) => {
	// The full texts are long: each is rendered only once opened.
	const [isOpen, setIsOpen] = React.useState(false);
	return (
		<li>
			<details className='group' onToggle={(event) => setIsOpen(event.currentTarget.open)}>
				<summary className='flex cursor-pointer list-none items-start gap-2 rounded-md py-2 hover:text-foreground'>
					<ChevronRight aria-hidden className='mt-0.5 size-4 shrink-0 transition-transform group-open:rotate-90' />
					<span className='min-w-0 flex-1 wrap-anywhere text-foreground'>
						{packages.map(({ name, version }) => `${name}${version && ` ${version}`}`).join(', ')}
					</span>
					<span className='max-w-48 shrink-0 text-right text-xs leading-5 text-muted-foreground'>{license}</span>
				</summary>
				{isOpen && (
					<div className='space-y-3 pb-4 pl-6'>
						<ul className='flex flex-wrap gap-x-4 gap-y-1 text-xs'>
							{packages.map(
								({ name, version, url }) =>
									url && (
										<li key={`${name} ${version}`}>
											{/* The opener plugin sends `_blank` links to the system browser. */}
											<a href={url} target='_blank' rel='noreferrer' className='underline underline-offset-4'>
												{name} source
											</a>
										</li>
									),
							)}
						</ul>
						<pre className='max-h-96 overflow-auto rounded-md bg-muted p-4 text-xs whitespace-pre-wrap wrap-anywhere'>
							{text}
						</pre>
					</div>
				)}
			</details>
		</li>
	);
};

/** What mserve ships that others made, with each one's license text. */
export const ThirdPartyLicenses: React.FC = () => {
	const [licenses, setLicenses] = React.useState<ThirdPartyLicense[] | 'failed' | null>(null);

	React.useEffect(() => {
		let isCurrent = true;
		loadThirdPartyLicenses().then(
			(loaded) => isCurrent && setLicenses(loaded),
			() => isCurrent && setLicenses('failed'),
		);
		return () => {
			isCurrent = false;
		};
	}, []);

	if (licenses === null) return <Spinner />;
	if (licenses === 'failed') {
		return <p className='text-sm text-muted-foreground'>The list could not be loaded. Restart mserve and try again.</p>;
	}
	return (
		<ul className='text-sm text-muted-foreground'>
			{licenses.map((license, index) => (
				<License key={index} license={license} />
			))}
		</ul>
	);
};
