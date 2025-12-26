import { useState, forwardRef, useImperativeHandle, useEffect } from 'react';
import { ToggleButtonGroup, ToggleButton, Tooltip, FormHelperText } from '@mui/material';
import LockIcon from '@mui/icons-material/Lock';
import QuestionMarkIcon from '@mui/icons-material/QuestionMark';
import BlockIcon from '@mui/icons-material/Block';

const orangeMain = '#ED6C02';
const orangeLight = 'rgba(237, 108, 2, 0.04)';
const orangeDark = '#C77700';
const redMain = '#D32F2F';
const redLight = 'rgba(211, 47, 47, 0.04)';
const redDark = '#B71C1C';

const ButtonGroup = forwardRef(({ updateValue, noControls = false, annotation, exclusive = false, children, ...props }, ref) => {
  const [value, setValue] = useState([]);

  const calculateValue = () => {
    return {
      datatype: 'multi',
      private: value.includes('_locked'),
      unknown: value.includes('_unknown'),
      refused: value.includes('_refused'),
      value: value.filter(v => v !== '_locked' && v !== '_unknown' && v !== '_refused')
    };
  };

  useImperativeHandle(ref, () => ({
    getValue: () => calculateValue()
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
    if (clicked === '_refused') {
      setValue([clicked]);
      return;
    }
    if (value.includes('_unknown') && clicked) {
      setValue([clicked]);
      return;
    }
    let filteredValues = newValue.filter(v => v !== '_unknown' && v !== '_refused');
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
  const isRefused = value.includes('_refused');

  // Create a combined array of children
  const allButtons = [
    ...(Array.isArray(children) ? children : [children])
  ];

  // Add control buttons if noControls is false
  if (!noControls) {
    allButtons.push(
      <ButtonGroup.Button key="_unknown" tooltip={"I don't have this information"} value={"_unknown"}>
        <QuestionMarkIcon />
      </ButtonGroup.Button>,
      <ButtonGroup.Button key="_refused" tooltip={"I will not provide this information"} value={"_refused"}>
        <BlockIcon sx={{ color: isRefused ? 'white' : 'rgba(0, 0, 0, 0.38)' }} />
      </ButtonGroup.Button>,
      <ButtonGroup.Button key="_locked" tooltip={"I request this information remain private"} value={"_locked"}>
        <LockIcon />
      </ButtonGroup.Button>,
    );
  }

  return (
    <>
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
            : isRefused
            ? {
                color: redMain,
                backgroundColor: redLight,
                '&.Mui-selected': {
                  backgroundColor: redMain,
                  color: 'white',
                  '&:hover': {
                    backgroundColor: redDark
                  }
                }
              }
            : {}
        }}
        {...props}
      >
        {allButtons}
      </ToggleButtonGroup>
      {annotation && (
        <FormHelperText
          sx={{
            marginTop: '0px',
            fontStyle: 'italic',
            color: 'text.secondary'
          }}
        >
          {annotation}
        </FormHelperText>
      )}
    </>
  );
});

ButtonGroup.Button = ({ tooltip, children, value, ...props }) => {
  if (!value) {
    throw new Error("ButtonGroup.Button value must be defined");
  }

  return (
    <Tooltip title={tooltip}>
      <span>
        <ToggleButton value={value} {...props}>
          {children}
        </ToggleButton>
      </span>
    </Tooltip>
  );
};

export default ButtonGroup;
