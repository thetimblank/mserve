import React from 'react';
import { Link } from 'react-router-dom';

import { useExperience } from '@/data/user';
import { useServerRcon } from '@/pages/server/hooks/use-server-rcon';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';

import { AdvancedPropertiesSection } from './advanced-properties-section';
import { FeaturedPropertyFields } from './featured-property-fields';
import { AdvancedModeDisclaimer, EditorError, EditorHeader, NetworkingDisclaimer } from './layout';
import {
	createServerPropertiesContent,
	isMserveManagedPropertyKey,
	parseServerPropertiesEditorState,
} from './properties-config';
import type { PropertyValues, ServerConfigFileEditorProps } from './types';
import { useManagedConfigFile } from './use-managed-config-file';
import { createPropertyValues, sameStringRecord } from './utils';

/** Under each RCON key mserve manages: why it's locked, and where to turn that off. */
const MANAGED_RCON_NOTE = (
	<>
		mserve manages RCON and sets this on every start, so it is read-only here. To edit it, turn off{' '}
		<Link to={{ hash: 'telemetry-rcon' }} className='underline underline-offset-2 hover:text-foreground'>
			Let mserve use RCON
		</Link>{' '}
		in this server&apos;s Telemetry &amp; RCON settings.
	</>
);

const ServerPropertiesFileEditor: React.FC<ServerConfigFileEditorProps> = (props) => {
	const { definition } = props;
	const { isAdvanced } = useExperience();
	// Until the setting loads, treat RCON as managed (the default) so nothing
	// mserve would undo on start gets saved.
	const rconManaged = useServerRcon(props.serverDirectory).enabled ?? true;
	const { isPropertyPending } = usePendingSettings();
	const [values, setValues] = React.useState<PropertyValues>({});
	const [originalValues, setOriginalValues] = React.useState<PropertyValues>({});
	const [sourceValues, setSourceValues] = React.useState<Map<string, string>>(new Map());

	const isDirty = React.useMemo(() => !sameStringRecord(values, originalValues), [originalValues, values]);
	const featuredKeySet = React.useMemo(
		() => new Set(definition.featuredProperties.map((property) => property.key)),
		[definition.featuredProperties],
	);
	const advancedPropertyKeys = React.useMemo(
		() => Array.from(sourceValues.keys()).filter((key) => !featuredKeySet.has(key)),
		[featuredKeySet, sourceValues],
	);

	const { isLocked, error, setError, reload, flush, retry, status } = useManagedConfigFile({
		...props,
		isDirty,
		snapshot: values,
		applyContent: (content) => {
			const nextState = parseServerPropertiesEditorState(content, definition.featuredProperties);
			// A checkbox can't look "not set", so a boolean the file lacks shows the
			// server's default. createServerPropertiesContent leaves it out again.
			const booleans = definition.featuredProperties.filter((property) => property.type === 'boolean');
			const nextValues = { ...createPropertyValues(booleans, {}), ...nextState.values };
			setSourceValues(nextState.sourceValues);
			setValues(nextValues);
			setOriginalValues(nextValues);
		},
		buildContent: () => createServerPropertiesContent(sourceValues, values, definition, rconManaged),
	});

	const updateValue = React.useCallback(
		(key: string, nextValue: string) => {
			setValues((previous) => ({ ...previous, [key]: nextValue }));
			setError(null);
		},
		[setError],
	);

	return (
		<div className='space-y-8' onBlur={flush}>
			<EditorHeader
				status={status}
				onRetry={() => void retry()}
				onReload={reload}
				disabled={isLocked}
			/>
			<NetworkingDisclaimer definition={definition} />
			<AdvancedModeDisclaimer />
			<FeaturedPropertyFields
				properties={definition.featuredProperties}
				values={values}
				disabled={isLocked}
				onChange={updateValue}
				isPendingKey={isPropertyPending}
			/>
			{isAdvanced && (
				<AdvancedPropertiesSection
					fileName={definition.fileName}
					keys={advancedPropertyKeys}
					values={values}
					description={
						rconManaged
							? 'All non-featured server.properties entries stay editable here at the Advanced experience level, except the RCON settings mserve manages.'
							: 'All non-featured server.properties entries stay editable here at the Advanced experience level.'
					}
					disabled={isLocked}
					getKind={(_, value) => (value.includes('\n') || value.length > 120 ? 'multiline' : 'string')}
					onChange={updateValue}
					isReadOnlyKey={rconManaged ? isMserveManagedPropertyKey : undefined}
					readOnlyNote={MANAGED_RCON_NOTE}
					isPendingKey={isPropertyPending}
				/>
			)}
			<EditorError message={error} />
		</div>
	);
};

export default ServerPropertiesFileEditor;
