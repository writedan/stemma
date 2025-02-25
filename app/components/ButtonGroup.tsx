import { useState, forwardRef, useImperativeHandle, useEffect } from 'react';
import { ToggleButtonGroup, ToggleButton, Tooltip, FormHelperText } from '@mui/material';
import LockIcon from '@mui/icons-material/Lock';
import QuestionMarkIcon from '@mui/icons-material/QuestionMark';

const orangeMain = '#ED6C02';
const orangeLight = 'rgba(237, 108, 2, 0.04)';
const orangeDark = '#C77700';

const ButtonGroup = forwardRef(({ updateValue, noControls = false, annotation, exclusive = false, children, ...props }, ref) => {
	const [value, setValue] = useState([]);

	const calculateValue = () => {
		return {
			private: value.includes('_locked'),
			unknown: value.includes('_unknown'),
			value: value.filter(v => v !== '_locked' && v!== '_unknown')
		};
	};

	useImperativeHandle(ref, () => ({
		getValue: () => (calculateValue())
	}));

	useEffect(() => {
		if (updateValue) updateValue(calculateValue());
	}, [value]);

	const handleChange = (event, newValue) => {
		if (!Array.isArray(newValue)) {
			newValue = newValue ? [newValue] : [];
		}

		if (JSON.stringify(newValue) === JSON.stringify(value)) {
			setValue([]);
			return;
		}

		const clicked = newValue.find(v => !value.includes(v));

		if (clicked === '_unknown') {
			setValue([clicked]);
			return;
		}

		if (value.includes('_unknown') && clicked) {
			setValue([clicked]);
			return;
		}

		let filteredValues = newValue.filter(v => v !== '_unknown');

		if (exclusive) {
			const hasLocked = filteredValues.includes('_locked');
			const nonLockedValues = filteredValues.filter(v => v !== '_locked');

			if (hasLocked) {
				if (nonLockedValues.length > 1) {
					setValue(['_locked', clicked]);
				} else {
					setValue(filteredValues);
				}
			} else {
				setValue([clicked]);
			}
		} else {
			setValue(filteredValues);
		}
	};

	const isLocked = value.includes('_locked');

	return (
		<>
			{annotation && (
				<FormHelperText
					sx={{
						marginTop: '4px',
						fontStyle: 'italic',
						color: 'text.secondary'
					}}
				>
					{annotation}
				</FormHelperText>
			)}

			<ToggleButtonGroup
				aria-label="Platform"
				value={value}
				onChange={handleChange}
				exclusive={false}
				color={"primary"}
				sx={{
					'& .MuiToggleButton-root': isLocked
						? {
								color: orangeMain,
								backgroundColor: orangeLight,
								'&.Mui-selected': {
									backgroundColor: orangeMain,
									color: 'white',
									'&:hover': {
										backgroundColor: orangeDark
									}
								}
						  }
						: {}
				}}
				{...props}
			>
				{children}

				{!noControls && (
					<>
						<ButtonGroup.Button tooltip={"I don't have this information"} value={"_unknown"}>
							<QuestionMarkIcon />
						</ButtonGroup.Button>

						<ButtonGroup.Button tooltip={"I request this information remain private"} value={"_locked"}>
							<LockIcon />
						</ButtonGroup.Button>
				</>
			)}
			</ToggleButtonGroup>
		</>
	);
});

ButtonGroup.Button = ({ tooltip, children, ...props }) => {
	return (
		<Tooltip title={tooltip}>
			<span>
				<ToggleButton {...props}>{children}</ToggleButton>
			</span>
		</Tooltip>
	);
};

export default ButtonGroup;
