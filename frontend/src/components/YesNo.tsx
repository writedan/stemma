import { useState, useEffect } from 'react';
import Select from './Select';
import { Box } from '@mui/material';

const YesNo = ({ updateValue, children, ...props }) => {
	const [yesno, setYesno] = useState();

	const handleChange = (newValue) => {
		setYesno(newValue.value[0]);
	};

	useEffect(() => {
		updateValue({
			private: false,
			unknown: false,
			value: yesno
		});
	}, [yesno]);

	return (
		<Select updateValue={updateValue} noOther noControls {...props}>
			<Select.Item value={true}>Yes</Select.Item>
			<Select.Item value={false}>No</Select.Item>
		</Select>
	);
};

YesNo.Yes = ({ children }) => children;
YesNo.No = ({ children }) => children;

export default YesNo;
