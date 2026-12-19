import type { ManagedConfigPropertyDefinition } from '@/lib/server-config-files';

import type { PropertyValues } from './types';
import PropertyField from './property-field';

/**
 * The featured fields of a config file. The MOTD is a plain field here (the
 * stored text); the editor with a preview lives in the Server List settings.
 */
export const FeaturedPropertyFields = ({
	properties,
	values,
	disabled,
	onChange,
	isPendingKey,
}: {
	properties: ManagedConfigPropertyDefinition[];
	values: PropertyValues;
	disabled: boolean;
	onChange: (key: string, nextValue: string) => void;
	/** Keys whose shown value applies on the next start (a "Pending" badge). */
	isPendingKey?: (key: string) => boolean;
}) => (
	<>
		{properties.map((property) => (
			<PropertyField
				key={property.key}
				property={property}
				value={values[property.key] ?? ''}
				onChange={(nextValue) => onChange(property.key, nextValue)}
				disabled={disabled}
				pending={isPendingKey?.(property.key) ?? false}
			/>
		))}
	</>
);
