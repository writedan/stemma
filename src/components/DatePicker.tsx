import React, { useState, useEffect } from 'react';
import { Box, Chip, InputAdornment } from '@mui/material';
import TextField from './TextField';
import { parse, isValid, format } from 'date-fns';
import LockIcon from '@mui/icons-material/Lock';
import ButtonGroup from './ButtonGroup';

const DatePicker = ({ updateValue, label, annotation, ...props }) => {
  const [inputText, setInputText] = useState('');
  const [parsedDate, setParsedDate] = useState(null);
  const [error, setError] = useState('');
  const [showChip, setShowChip] = useState(false);
  const [isPrivate, setIsPrivate] = useState(false);
  const [isUnknown, setIsUnknown] = useState(false);
  const [isRefused, setIsRefused] = useState(false);
  const [isCirca, setIsCirca] = useState(false);

  const orangeMain = '#ED6C02';
  const orangeLight = 'rgba(237, 108, 2, 0.04)'; 
  const orangeDark = '#C77700';

  useEffect(() => {
    const dateValue = parsedDate;
    if (dateValue?.year < 100 && dateValue?.month) {
      dateValue.year += 1900;
    }

    if (updateValue) updateValue({
      datatype: 'date',
      private: isPrivate,
      unknown: isUnknown,
      refused: isRefused,
      value: {
        date: dateValue,
        text: inputText,
        approximate: isCirca
      },
    });
  }, [inputText, parsedDate, isPrivate, isUnknown, isRefused, isCirca]);

  const handleInputChange = (value) => {
    setIsPrivate(value['private']);
    setIsUnknown(value['unknown']);
    setIsRefused(value['refused']);

    const { value: text, unknown, refused } = value;
    setInputText(text);

    if (unknown) {
      setShowChip(false);
      return;
    }

    if (refused) {
      setShowChip(false);
      return;
    }
    
    if (!text) {
      setParsedDate(null);
      setError('');
      setShowChip(false);
      return;
    }

    setShowChip(true);
    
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
    let cleanText = text.trim().replace(/,/g, ' ').replace(/\s+/g, ' ');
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
        const result = { year: date.getFullYear() };
        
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
      return `${year}`;
    }
  };

  return (
    <Box sx={{ display: 'flex', alignItems: 'flex-start', gap: 1 }}>
      <ButtonGroup
        noControls
        exclusive
        sx={{ 
          alignSelf: 'flex-start', 
          '& .MuiToggleButtonGroup-root': {
            height: '56px'
          },
          '& .MuiToggleButton-root': {
            height: '56px'
          }
        }}
        updateValue={({value}) => {
          setIsCirca(value.includes("circa"));
        }}
      >
        <ButtonGroup.Button value={"circa"}>Circa</ButtonGroup.Button>
      </ButtonGroup>
      <Box sx={{ flexGrow: 1 }}>
        <TextField
          {...props}
          label={label ?? "Enter a date"}
          updateValue={handleInputChange}
          annotation={annotation ?? `This field accepts any level of specificity, for example "2022", "Jan 2022", "5 Jan 2022", "1/2022", "5/1/2022" etc`}
          InputProps={showChip ? {
            startAdornment: true && (
              <>
                {isPrivate && (
                  <InputAdornment position="start">
                    <LockIcon sx={{ color: orangeMain, fontSize: '20px' }} />
                  </InputAdornment>
                )}

                <Chip 
                  sx={{ whiteSpace: "nowrap", marginRight: 1 }} 
                  label={error ? error : formatParsedDate(parsedDate)}
                  color={error ? "error" : "success"}
                  size="small"
                />
              </>
            )
          } : null}
        />
      </Box>
    </Box>
  );
};

export default DatePicker;