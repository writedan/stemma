import React, { useState, useEffect, forwardRef, useImperativeHandle } from 'react';
import { Select as MUSelect, InputLabel, MenuItem, FormControl, IconButton, Box, FormHelperText, Tooltip } from '@mui/material';
import LockIcon from '@mui/icons-material/Lock';
import QuestionMarkIcon from '@mui/icons-material/QuestionMark';

const orangeMain = '#ED6C02';
const orangeLight = 'rgba(237, 108, 2, 0.04)';
const orangeDark = '#C77700';

const Select = forwardRef(({ noControls = false, updateValue, defaultValue = undefined, label = undefined, children, width = "200px", annotation, ...props }, ref) => {
  const [value, setValue] = useState(defaultValue !== undefined ? defaultValue : '');
  const [isLocked, setIsLocked] = useState(false);
  const [isUnknown, setIsUnknown] = useState(false);
  
  const calculateValue = () => {
    return {
      private: isLocked,
      unknown: isUnknown,
      value: isUnknown ? '' : value
    };
  };

  useImperativeHandle(ref, () => ({
    getValue: () => calculateValue()
  }));
  
  const handleChange = (event) => {
    // Only clear the unknown state, preserve the locked/private state
    if (isUnknown) {
      setIsUnknown(false);
    }
    setValue(event.target.value);
  };
  
  const handleLockClick = () => {
    if (isLocked) {
      setIsLocked(false);
    } else {
      setIsLocked(true);
      setIsUnknown(false);
    }
  };
  
  const handleUnknownClick = () => {
    if (isUnknown) {
      setIsUnknown(false);
    } else {
      setIsUnknown(true);
      setIsLocked(false);
      setValue('');
    }
  };
  
  useEffect(() => {
    if (updateValue) updateValue(calculateValue());
  }, [value, isLocked, isUnknown, updateValue]);
  
  return (
    <>
      <Box sx={{ display: 'flex', alignItems: 'flex-start', gap: 1 }}>
        <FormControl 
          sx={{ 
            width,
            '& .MuiOutlinedInput-root': isLocked ? {
              color: orangeMain,
              '& fieldset': {
                borderColor: orangeMain,
              },
              '&:hover fieldset': {
                borderColor: orangeMain,
              },
              '&.Mui-focused fieldset': {
                borderColor: orangeMain,
              },
            } : {}
          }}
        >
          {label && (
            <InputLabel>{label}</InputLabel>
          )}
          <MUSelect 
            value={value} 
            label={label} 
            onChange={handleChange}
            disabled={isUnknown}
            {...props}
          >
            {children}
          </MUSelect>
        </FormControl>
        
        {!noControls && (
          <>
            <Tooltip title="I don't have this information">
			  <IconButton 
			    onClick={handleUnknownClick}
			    sx={{
			      backgroundColor: isUnknown ? 'rgba(0, 0, 0, 0.08)' : 'transparent',
			      '&:hover': { backgroundColor: isUnknown ? 'rgba(0, 0, 0, 0.12)' : '' }
			    }}
			  >
			    <QuestionMarkIcon sx={{ color: isUnknown ? 'action.active' : 'rgba(0, 0, 0, 0.38)' }} />
			  </IconButton>
			</Tooltip>

			<Tooltip title="I request this information remain private">
			  <IconButton 
			    onClick={handleLockClick}
			    sx={{
			      backgroundColor: isLocked ? 'rgba(237, 108, 2, 0.08)' : 'transparent',
			      '&:hover': { backgroundColor: isLocked ? 'rgba(237, 108, 2, 0.12)' : '' }
			    }}
			  >
			    <LockIcon sx={{ color: isLocked ? orangeMain : 'rgba(0, 0, 0, 0.38)' }} />
			  </IconButton>
			</Tooltip>

          </>
        )}
      </Box>
      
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
    </>
  );
});

Select.Item = ({ value, children, ...props }) => {
  return (
    <MenuItem value={value} {...props}>
      {children}
    </MenuItem>
  );
};

export default Select;