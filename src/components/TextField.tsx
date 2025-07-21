import React, { useState, forwardRef, useImperativeHandle, useEffect } from 'react';
import { TextField as MUTextField, Tooltip, IconButton, InputAdornment, FormHelperText } from '@mui/material';
import LockIcon from '@mui/icons-material/Lock';
import QuestionMarkIcon from '@mui/icons-material/QuestionMark';
import BlockIcon from '@mui/icons-material/Block';

const TextField = forwardRef(({ updateValue, noControls = false, annotation, defaultValue = '', label, lines = 1, ...props }, ref) => {
  const [isPrivate, setIsPrivate] = useState(false);
  const [isUnknown, setIsUnknown] = useState(false);
  const [isRefused, setIsRefused] = useState(false);
  const [value, setValue] = useState(defaultValue || '');

  const calculateValue = () => {
    return {
      datatype: 'string',
      private: isPrivate,
      unknown: isUnknown,
      refused: isRefused,
      value
    };
  };

  useImperativeHandle(ref, () => ({
    getValue: () => (calculateValue()),
    setValue
  }));

  useEffect(() => {
    if (updateValue) updateValue(calculateValue());
  }, [value, isPrivate, isUnknown, isRefused]);
  
  const handlePrivateClick = () => {
    setIsPrivate(!isPrivate);
    setIsUnknown(false);
    setIsRefused(false);
  };
  
  const handleUnknownClick = () => {
    setIsUnknown(!isUnknown);
    setIsPrivate(false);
    setIsRefused(false);
  };
  
  const handleRefusedClick = () => {
    setIsRefused(!isRefused);
    setIsPrivate(false);
    setIsUnknown(false);
  };

  const orangeMain = '#ED6C02';
  const orangeLight = 'rgba(237, 108, 2, 0.04)'; 
  const orangeDark = '#C77700';
  const redMain = '#D32F2F';
  const redLight = 'rgba(211, 47, 47, 0.04)';
  const redDark = '#B71C1C';

  return (
    <div>
      <MUTextField
        {...props}
        disabled={isUnknown || isRefused}
        type="text"
        placeholder={isUnknown ? "I don't have this information" : isRefused ? "I will not provide this information" : props.placeholder}
        label={label}
        minRows={lines}
        multiline={lines > 1}
        InputProps={{
          startAdornment: isPrivate ? (
            <InputAdornment position="start">
              <LockIcon sx={{ color: orangeMain, fontSize: '20px' }} />
            </InputAdornment>
          ) : isUnknown ? (
            <InputAdornment position="start">
              <QuestionMarkIcon color="action" sx={{ fontSize: '20px' }} />
            </InputAdornment>
          ) : isRefused ? (
            <InputAdornment position="start">
              <BlockIcon sx={{ color: redMain, fontSize: '20px' }} />
            </InputAdornment>
          ) : null,
          endAdornment: !noControls ? (
            lines > 1 ? (
              <InputAdornment 
                position="end"
                sx={{
                  alignSelf: 'flex-start',
                  marginTop: '8px'
                }}
              >
                <div style={{ display: 'flex', flexDirection: 'row' }}>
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

                  <Tooltip title="I will not provide this information">
                    <span>
                      <IconButton 
                        onClick={handleRefusedClick}
                        sx={{
                          backgroundColor: isRefused ? redLight : 'transparent',
                          '&:hover': { backgroundColor: isRefused ? redDark : '' }
                        }}
                      >
                        <BlockIcon sx={{ color: isRefused ? redMain : 'rgba(0, 0, 0, 0.38)' }} />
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
                </div>
              </InputAdornment>
            ) : (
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

                <Tooltip title="I will not provide this information">
                  <span>
                    <IconButton 
                      onClick={handleRefusedClick}
                      sx={{
                        backgroundColor: isRefused ? redLight : 'transparent',
                        '&:hover': { backgroundColor: isRefused ? redDark : '' }
                      }}
                    >
                      <BlockIcon sx={{ color: isRefused ? redMain : 'rgba(0, 0, 0, 0.38)' }} />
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
            )
          ) : null,
          ...props.InputProps
        }}
        variant="outlined"
        fullWidth
        value={isUnknown ? "I don't have this information" : isRefused ? "I will not provide this information" : value}
        onChange={(e) => setValue(e.target.value)}
        sx={{
          '& .MuiOutlinedInput-root': {
            backgroundColor: isPrivate ? orangeLight : isUnknown ? 'rgba(0, 0, 0, 0.04)' : isRefused ? redLight : 'transparent',
            ...(lines > 1 && { alignItems: 'flex-start' }),
            '& fieldset': {
              borderColor: isPrivate ? orangeMain : isUnknown ? 'action.disabled' : isRefused ? redMain : 'inherit',
              borderWidth: (isPrivate || isUnknown || isRefused) ? 2 : 1,
            },
            '&:hover fieldset': {
              borderColor: isPrivate ? orangeDark : isUnknown ? 'action.active' : isRefused ? redDark : '',
            },
            '&.Mui-focused fieldset': {
              borderColor: isPrivate ? orangeMain : isUnknown ? 'action.active' : isRefused ? redMain : '',
            }
          },
          ...props.sx
        }}
      />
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
    </div>
  );
});

export default TextField;