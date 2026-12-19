import React from 'react';

import { useExperience } from '@/data/user';

import { AdvancedPropertiesSection } from './advanced-properties-section';
import { FeaturedPropertyFields } from './featured-property-fields';
import { AdvancedModeDisclaimer, EditorError, EditorHeader, NetworkingDisclaimer } from './layout';
import { createVelocityTomlContent, inferTomlValueKind, parseVelocityEditorState } from './toml-config';
import type { PropertyValues, ServerConfigFileEditorProps, TomlRoot } from './types';
import { useManagedConfigFile } from './use-managed-config-file';
import { sameStringRecord } from './utils';

const VelocityTomlEditor: React.FC<ServerConfigFileEditorProps> = (props) => {
	const { definition } = props;
	const { isAdvanced } = useExperience();
	const [values, setValues] = React.useState<PropertyValues>({});
	const [originalValues, setOriginalValues] = React.useState<PropertyValues>({});
	const [root, setRoot] = React.useState<TomlRoot>({});
	const [content, setContent] = React.useState('');

	const isDirty = React.useMemo(() => !sameStringRecord(values, originalValues), [originalValues, values]);
	const featuredKeySet = React.useMemo(
		() => new Set(definition.featuredProperties.map((property) => property.key)),
		[definition.featuredProperties],
	);
	const advancedTomlKeys = React.useMemo(
		() => Object.keys(root).filter((key) => key !== 'servers' && !featuredKeySet.has(key)),
		[featuredKeySet, root],
	);

	const { isLocked, isPending, error, setError, reload, flush, retry, status } = useManagedConfigFile({
		...props,
		isDirty,
		snapshot: values,
		applyContent: (loaded) => {
			const nextState = parseVelocityEditorState(loaded, definition);
			setContent(loaded);
			setRoot(nextState.root);
			setValues(nextState.values);
			setOriginalValues(nextState.values);
		},
		buildContent: () =>
			createVelocityTomlContent({
				content,
				root,
				values,
				advancedKeys: advancedTomlKeys,
				featuredKeySet,
				definition,
			}),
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
				pending={isPending}
			/>
			<NetworkingDisclaimer definition={definition} />
			<AdvancedModeDisclaimer />
			<FeaturedPropertyFields
				properties={definition.featuredProperties}
				values={values}
				disabled={isLocked}
				onChange={updateValue}
			/>
			{isAdvanced && (
				<AdvancedPropertiesSection
					fileName={definition.fileName}
					keys={advancedTomlKeys}
					values={values}
					description='All non-featured velocity.toml settings stay editable here at the Advanced experience level.'
					disabled={isLocked}
					getKind={(key) => inferTomlValueKind(root[key])}
					onChange={updateValue}
				/>
			)}
			<EditorError message={error} />
		</div>
	);
};

export default VelocityTomlEditor;
