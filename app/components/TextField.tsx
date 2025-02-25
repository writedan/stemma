import React, { useState, forwardRef, useImperativeHandle, useEffect } from 'react';
import { TextField as MUTextField, Tooltip, IconButton, InputAdornment, FormHelperText } from '@mui/material';
import LockIcon from '@mui/icons-material/Lock';
import QuestionMarkIcon from '@mui/icons-material/QuestionMark';

const TextField = forwardRef(({ updateValue, noControls = false, annotation, ...props }, ref) => {
  const [isPrivate, setIsPrivate] = useState(false);
  const [isUnknown, setIsUnknown] = useState(false);
  const [value, setValue] = useState('');
  const [isFocused, setIsFocused] = useState(false);

  const calculateValue = () => {
    return {
      private: isPrivate,
      unknown: isUnknown,
      value
    };
  };

  useImperativeHandle(ref, () => ({
    getValue: () => (calculateValue())
  }));

  useEffect(() => {
    if (updateValue) updateValue(calculateValue());
  }, [value, isPrivate, isUnknown]);
  
  const handlePrivateClick = () => {
    setIsPrivate(!isPrivate);
    setIsUnknown(false);
  };
  
  const handleUnknownClick = () => {
    setIsUnknown(!isUnknown);
    setIsPrivate(false);
  };

  const handleFocus = () => {
    setIsFocused(true);
  };

  const handleBlur = () => {
    setIsFocused(false);
  };

  const orangeMain = '#ED6C02';
  const orangeLight = 'rgba(237, 108, 2, 0.04)'; 
  const orangeDark = '#C77700';

  return (
    <div>
      <MUTextField
        {...props}
        disabled={isUnknown}
        type="text"
        id="outlined-suffix-shrink"
        placeholder={isUnknown ? "I don't have this information" : props.placeholder}
        onFocus={handleFocus}
        onBlur={handleBlur}
        InputProps={{
          startAdornment: isPrivate ? (
            <InputAdornment position="start">
              <LockIcon sx={{ color: orangeMain }} fontSize="small" />
            </InputAdornment>
          ) : isUnknown ? (
            <InputAdornment position="start">
              <QuestionMarkIcon color="action" fontSize="small" />
            </InputAdornment>
          ) : null,
          endAdornment: !noControls ? (
            <>
              <Tooltip title="I don't have this information">
                <span>
                  <IconButton 
                    onClick={handleUnknownClick}
                    sx={{
                      backgroundColor: isUnknown ? 'rgba(0, 0, 0, 0.08)' : 'transparent',
                      '&:hover': { backgroundColor: isUnknown ? 'rgba(0, 0, 0, 0.12)' : '' }
                    }}
                  >
                    <QuestionMarkIcon color={isUnknown ? 'action' : 'disabled'} />
                  </IconButton>
                </span>
              </Tooltip>
              
              <Tooltip title="I request this information remain private">
                <span>
                  <IconButton 
                    onClick={handlePrivateClick}
                    sx={{
                      backgroundColor: isPrivate ? 'rgba(237, 108, 2, 0.08)' : 'transparent',
                      '&:hover': { backgroundColor: isPrivate ? 'rgba(237, 108, 2, 0.12)' : '' }
                    }}
                  >
                    <LockIcon sx={{ color: isPrivate ? orangeMain : 'rgba(0, 0, 0, 0.38)' }} />
                  </IconButton>
                </span>
              </Tooltip>
            </>
          ) : null,
          ...props.InputProps
        }}
        variant="outlined"
        fullWidth
        value={isUnknown ? "" : value}
        onChange={(e) => setValue(e.target.value)}
        sx={{
          '& .MuiOutlinedInput-root': {
            backgroundColor: isPrivate ? orangeLight : isUnknown ? 'rgba(0, 0, 0, 0.04)' : 'transparent',
            '& fieldset': {
              borderColor: isPrivate ? orangeMain : isUnknown ? 'action.disabled' : 'inherit',
              borderWidth: (isPrivate || isUnknown) ? 2 : 1,
            },
            '&:hover fieldset': {
              borderColor: isPrivate ? orangeDark : isUnknown ? 'action.active' : '',
            },
            '&.Mui-focused fieldset': {
              borderColor: isPrivate ? orangeMain : isUnknown ? 'action.active' : '',
            }
          },
          ...props.sx
        }}
      />
      {annotation && isFocused && (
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
    </div>
  );
});

export default TextField;