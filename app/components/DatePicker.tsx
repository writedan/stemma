import React, { useState, useEffect } from 'react';
import Select from './Select';
import { DatePicker as MUDatePicker } from '@mui/x-date-pickers/DatePicker';
import { TextField, InputLabel, FormControl, FormHelperText, Tooltip, IconButton } from '@mui/material';
import { LocalizationProvider } from '@mui/x-date-pickers';
import { AdapterDateFns } from '@mui/x-date-pickers/AdapterDateFnsV3';
import LockIcon from '@mui/icons-material/Lock';
import QuestionMarkIcon from '@mui/icons-material/QuestionMark';

const DatePicker = ({updateValue, annotation, ...props}) => {
  const [selectedDate, setSelectedDate] = useState(new Date());
  const [dateLevel, setDateLevel] = useState('day');
  const [isPrivate, setIsPrivate] = useState(false);
  const [isUnknown, setIsUnknown] = useState(false);

  const handleLevelChange = ({value}) => {
    setDateLevel(value);
  };

  useEffect(() => {
    updateValue({
      selectedDate,
      dateLevel,
      private: isPrivate,
      unknown: isUnknown
    });
  }, [selectedDate, dateLevel, isPrivate, isUnknown]);

  // Define orange color palette
  const orangeMain = '#ED6C02';
  const orangeLight = 'rgba(237, 108, 2, 0.04)'; 
  const orangeDark = '#C77700';

  const getViews = () => {
    switch (dateLevel) {
      case 'month':
        return ['year', 'month'];
      case 'year':
        return ['year'];
      default:
        return ['year', 'month', 'day'];
    }
  };

  const handlePrivateClick = () => {
    setIsPrivate(!isPrivate);
    setIsUnknown(false);
  };
  
  const handleUnknownClick = () => {
    setIsUnknown(!isUnknown);
    setIsPrivate(false);
  };

  return (
    <div>
      <div style={{ display: 'flex', alignItems: 'center' }}>
        <FormControl 
          style={{ width: '200px', marginRight: '16px' }}
          disabled={isUnknown}
          sx={{
            // Apply orange styling when isPrivate is true
            '& .MuiInputLabel-root': {
              color: isPrivate ? orangeMain : 'inherit'
            },
            '& .MuiOutlinedInput-root': {
              '& fieldset': {
                borderColor: isPrivate ? orangeMain : 'inherit'
              },
              '&:hover fieldset': {
                borderColor: isPrivate ? orangeDark : 'inherit'
              },
              '&.Mui-focused fieldset': {
                borderColor: isPrivate ? orangeMain : 'inherit'
              },
              backgroundColor: isPrivate ? orangeLight : 'inherit'
            }
          }}
        >
          <InputLabel 
            sx={{ 
              color: isPrivate ? orangeMain : 'inherit'
            }}
          >
            Level of Specificity
          </InputLabel>
          <Select 
            defaultValue={dateLevel} 
            updateValue={handleLevelChange} 
            label={"Level of Specificity"}
            disabled={isUnknown}
          >
            <Select.MenuItem value="day">Day</Select.MenuItem>
            <Select.MenuItem value="month">Month/Year</Select.MenuItem>
            <Select.MenuItem value="year">Year</Select.MenuItem>
          </Select>
        </FormControl>
        
        <MUDatePicker
          label="Select Date"
          value={selectedDate}
          onChange={(newValue) => setSelectedDate(newValue)}
          views={getViews()}
          disabled={isUnknown}
          sx={{
            '& .MuiInputLabel-root': {
              color: isPrivate ? orangeMain : 'inherit'
            },
            '& .MuiOutlinedInput-root': {
              '& fieldset': {
                borderColor: isPrivate ? orangeMain : 'inherit'
              },
              '&:hover fieldset': {
                borderColor: isPrivate ? orangeDark : 'inherit'
              },
              '&.Mui-focused fieldset': {
                borderColor: isPrivate ? orangeMain : 'inherit'
              },
              backgroundColor: isPrivate ? orangeLight : 'inherit'
            }
          }}
          renderInput={(params) => <TextField {...params} />}
        />
        
        <FormControl 
          style={{ marginLeft: '16px' }}>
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
        </FormControl>
      </div>
      
      {annotation && (
        <FormHelperText 
          sx={{ 
            marginTop: '-7px',
            fontStyle: 'italic',
            color: 'text.secondary'
          }}
        >
          {annotation}
        </FormHelperText>
      )}
    </div>
  );
};

export default DatePicker;