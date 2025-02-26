import React, { useState, useEffect } from 'react';
import { Typography, Box, InputAdornment, Alert } from '@mui/material';
import TextField from './TextField';
import { parse, isValid, format } from 'date-fns';

const DatePicker = ({updateValue, label, annotation, ...props}) => {
  const [inputText, setInputText] = useState('');
  const [parsedDate, setParsedDate] = useState(null);
  const [error, setError] = useState('');
  const [showAlert, setShowAlert] = useState(false);
  const [isPrivate, setIsPrivate] = useState(false);
  const [isUnknown, setIsUnknown] = useState(false);

  useEffect(() => {
    if (updateValue) updateValue({
      private: isPrivate,
      unknown: isUnknown,
      value: parsedDate || inputText
    })
  }, [inputText, parsedDate, isPrivate, isUnknown]);

  const handleInputChange = (value) => {
    setIsPrivate(value['private']);
    setIsUnknown(value['unknown']);

    const { value: text, unknown } = value;
    setInputText(text);

    if (unknown) {
      setShowAlert(false);
      return;
    }
    
    if (!text) {
      setParsedDate(null);
      setError('');
      setShowAlert(false);
      return;
    }

    setShowAlert(true);
    
    try {
      const result = parseAmericanDate(text);
      if (result) {
        setParsedDate(result);
        setError('');
      } else {
        setParsedDate(null);
        setError('Unable to parse date');
      }
    } catch (err) {
      setParsedDate(null);
      setError(err.message);
    }
  };

  const parseAmericanDate = (text) => {
    // Clean the text and remove periods after month abbreviations
    let cleanText = text.trim().replace(/,/g, ' ').replace(/\s+/g, ' ');
    
    // Handle month abbreviations with periods (e.g., "Nov." -> "Nov")
    cleanText = cleanText.replace(/(\b[A-Za-z]{3,9})\.(\s|$|\d)/g, '$1$2');
    
    const formats = [
      'M/d/yyyy', 'MM/dd/yyyy', 
      'MMM d yyyy', 'MMMM d yyyy',
      'M-d-yyyy', 'MM-dd-yyyy',
      
      'd MMM yyyy', 'd MMMM yyyy',
      
      'MMM yyyy', 'MMMM yyyy',
      
      'yyyy'
    ];

    for (const format of formats) {
      const date = parse(cleanText, format, new Date());
      
      if (isValid(date)) {
        const result = {
          year: date.getFullYear()
        };
        
        if (format.includes('M')) {
          result.month = date.getMonth() + 1;
        }
        
        if (format.includes('d')) {
          result.day = date.getDate();
        }
        
        return result;
      }
    }
    
    if (/^\d{4}$/.test(cleanText)) {
      return { year: parseInt(cleanText, 10) };
    }
    
    const monthYearMatch = cleanText.match(/^(\d{1,2})[\/\-](\d{4})$/);
    if (monthYearMatch) {
      return {
        month: parseInt(monthYearMatch[1], 10),
        year: parseInt(monthYearMatch[2], 10)
      };
    }
    
    return null;
  };

  const formatParsedDate = (dateObj) => {
    if (!dateObj) return '';

    const { day, month, year } = dateObj;
    
    if (day && month) {
      const date = new Date(year, month - 1, day);
      return format(date, 'dd MMMM yyyy');
    } else if (month) {
      return format(new Date(year, month - 1, 1), 'MMMM yyyy');
    } else {
      return `Year ${year}`;
    }
  };

  const getStartAdornment = () => {
    if (!showAlert) return null;
    
    const alertStyle = {
      py: 0.25,
      height: '32px',
      minWidth: '120px',
      display: 'flex',
      alignItems: 'center',
      mb: 0,
      '& .MuiAlert-message': {
        p: 0,
        fontSize: '0.875rem',
        whiteSpace: 'nowrap',
        overflow: 'hidden',
        textOverflow: 'ellipsis'
      },
      '& .MuiAlert-icon': {
        fontSize: '1.25rem',
        p: 0,
        mr: 0.5
      }
    };
    
    if (error) {
      return (
        <InputAdornment position="start">
          <Alert severity="error" sx={alertStyle}>
            {error.length > 50 ? error.substring(0, 50) + '...' : error}
          </Alert>
        </InputAdornment>
      );
    } else if (parsedDate) {
      return (
        <InputAdornment position="start">
          <Alert severity="success" sx={alertStyle}>
            {formatParsedDate(parsedDate)}
          </Alert>
        </InputAdornment>
      );
    }
    
    return null;
  };

  return (
    <Box sx={{ width: '100%' }}>
      <TextField
        {...props}
        fullWidth
        label={label ?? "Enter a date (American format)"}
        updateValue={handleInputChange}
        margin="normal"
        sx={{
          '& .MuiInputBase-input': {
            pl: showAlert ? 2 : 0
          }
        }}
        InputProps={{
          startAdornment: getStartAdornment()
        }}
        annotation={annotation ?? "This field accepts year, year and month, and year, month, and day. Use the level of specificy you have the greatest certainty about."}
      />
    </Box>
  );
};

export default DatePicker;