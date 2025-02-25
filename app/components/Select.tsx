import { useState, useEffect } from 'react';
import { Select as MUSelect, InputLabel, MenuItem } from '@mui/material';

const Select = ({updateValue, defaultValue = undefined, label = undefined, children, ...props}) => {
	const [value, setValue] = useState(defaultValue);

	const handleChange = (event) => {
		setValue(event.target.value);
	};

	useEffect(() => {
		if (updateValue) updateValue({value});
	}, [value]);

	return (
		<>
			{label && (
				<InputLabel>{label}</InputLabel>
			)}

			<MUSelect value={value} label={label} onChange={handleChange} {...props}>
				{children}
			</MUSelect>
		</>
	);
};

Select.MenuItem = ({children, ...props}) => {
	return (
		<MenuItem {...props}>
			{children}
		</MenuItem>
	);
}

export default Select;