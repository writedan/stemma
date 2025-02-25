import { useState, useEffect } from 'react';
import ButtonGroup from './ButtonGroup';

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
		<>
			<ButtonGroup noControls exclusive updateValue={handleChange} {...props}>
				<ButtonGroup.Button value={"yes"}>Yes</ButtonGroup.Button>
				<ButtonGroup.Button value={"no"}>No</ButtonGroup.Button>
			</ButtonGroup>

			{yesno === 'yes' && children && children.filter(child => child.type === YesNo.Yes)}
			{yesno === 'no' && children && children.filter(child => child.type === YesNo.No)}
		</>
	);
};

YesNo.Yes = ({children}) => children;
YesNo.No = ({children}) => children;

export default YesNo;
