import React, { useState, useEffect, forwardRef, useImperativeHandle } from 'react';
import { Select as MUSelect, InputLabel, MenuItem, FormControl, IconButton, Box, FormHelperText, Tooltip, OutlinedInput, InputAdornment } from '@mui/material';
import TextField from './TextField';
import LockIcon from '@mui/icons-material/Lock';
import QuestionMarkIcon from '@mui/icons-material/QuestionMark';
import BlockIcon from '@mui/icons-material/Block';

const orangeMain = '#ED6C02';
const orangeLight = 'rgba(237, 108, 2, 0.04)';
const orangeDark = '#C77700';
const redMain = '#D32F2F';
const redLight = 'rgba(211, 47, 47, 0.04)';
const redDark = '#B71C1C';

const Select = forwardRef(({ noOther = false, noControls = false, updateValue, defaultValue = undefined, label = undefined, children, width = "100%", annotation, ...props }, ref) => {
  const [value, setValue] = useState(defaultValue !== undefined ? defaultValue : '');
  const [isLocked, setIsLocked] = useState(false);
  const [isUnknown, setIsUnknown] = useState(false);
  const [isRefused, setIsRefused] = useState(false);
  const [customValue, setCustomValue] = useState();

  const calculateValue = () => {
    return customValue ? customValue : {
      datatype: 'string',
      private: isLocked,
      unknown: isUnknown,
      refused: isRefused,
      value: isUnknown ? '' : value === '_other' ? customValue : value
    };
  };

  useImperativeHandle(ref, () => ({
    getValue: () => calculateValue()
  }));

  const handleChange = (event) => {
    if (isUnknown) {
      setIsUnknown(false);
    }
    setValue(event.target.value);
  };

  const handleCustomValueChange = (event) => {
    setCustomValue(event.target.value);
  };

  const handleLockClick = () => {
    setIsLocked(!isLocked);
    if (!isLocked) {
      setIsUnknown(false);
      setIsRefused(false);
    }
  };

  const handleUnknownClick = () => {
    setIsUnknown(!isUnknown);
    if (!isUnknown) {
      setIsLocked(false);
      setIsRefused(false);
      setValue('');
    }
  };

  const handleRefusedClick = () => {
    setIsRefused(!isRefused);
    if (!isRefused) {
      setIsLocked(false);
      setIsUnknown(false);
      setValue('')
    }
  };

  useEffect(() => {
    if (updateValue) updateValue(calculateValue());
  }, [value, isLocked, isUnknown, isRefused, customValue, updateValue]);

  return (
    <>
      <FormControl sx={{ width }}>
        {label && <InputLabel>{label}</InputLabel>}
        <MUSelect
          value={value}
          onChange={handleChange}
          disabled={isUnknown || isRefused}

          input={
            <OutlinedInput
              startAdornment={
                isLocked ? (
                  <InputAdornment position="start">
                    <LockIcon sx={{ color: orangeMain }} fontSize="small" />
                  </InputAdornment>
                ) : isUnknown ? (
                  <InputAdornment position="start">
                    <QuestionMarkIcon color="action" fontSize="small" />
                  </InputAdornment>
                ) : isRefused ? (
                  <InputAdornment position="start">
                    <BlockIcon sx={{ color: redMain }} fontSize="small" />
                  </InputAdornment>
                ) : null
              }
              endAdornment={
                !noControls && (
                  <Box sx={{ display: 'flex', alignItems: 'center', gap: 0, marginRight: 2 }}>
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

                    <Tooltip title="I will not provide this information">
                      <IconButton
                        onClick={handleRefusedClick}
                        sx={{
                          backgroundColor: isRefused ? redLight : 'transparent',
                          '&:hover': { backgroundColor: isRefused ? redDark : '' }
                        }}
                      >
                        <BlockIcon sx={{ color: isRefused ? redMain : 'rgba(0, 0, 0, 0.38)' }} />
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
                  </Box>
                )
              }
              label={label}
              sx={{
                '& .MuiSelect-icon': {
                  display: 'none',
                },
                paddingRight: '0px !important',
                backgroundColor: isLocked ? orangeLight : isUnknown ? 'rgba(0, 0, 0, 0.04)' : isRefused ? redLight : 'transparent',
                '& fieldset': {
                  borderColor: isLocked ? orangeMain : isUnknown ? 'action.disabled' : isRefused ? redMain : 'inherit',
                  borderWidth: (isLocked || isUnknown || isRefused) ? 2 : 1,
                },
                '&:hover fieldset': {
                  borderColor: isLocked ? orangeDark : isUnknown ? 'action.active' : isRefused ? redDark : '',
                },
                '&.Mui-focused fieldset': {
                  borderColor: isLocked ? orangeMain : isUnknown ? 'action.active' : isRefused ? redMain : '',
                }
              }}
            />
          }
          {...props}
        >
          {children}
          {!noOther && <MenuItem value="_other">Other</MenuItem>}
        </MUSelect>
      </FormControl>

      {value === '_other' && (
        <TextField
          placeholder="Please specify"
          value={customValue}
          updateValue={setCustomValue}
          sx={{ width, marginTop: 1 }}
        />
      )}

      {annotation && (
        <FormHelperText sx={{ marginTop: '0px', fontStyle: 'italic', color: 'text.secondary' }}>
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
