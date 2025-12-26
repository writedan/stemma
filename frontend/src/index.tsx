import { Container, Paper, Typography, Box } from '@mui/material';

import TextField from './components/TextField';
import ButtonGroup from './components/ButtonGroup';
import YesNo from './components/YesNo';
import DatePicker from './components/DatePicker';
import AddressForm from './components/AddressForm';
import Select from './components/Select';
import FormRow from './components/FormRow';

import { LocalizationProvider } from '@mui/x-date-pickers';
import { AdapterDateFns } from '@mui/x-date-pickers/AdapterDateFnsV3';

export default function Index() {
  return (
    <LocalizationProvider dateAdapter={AdapterDateFns}>
        <Paper elevation={3} sx={{ p: 6, borderRadius: 3 }}>
          <Typography variant="h4" gutterBottom>
            Genealogy Questionnaire
          </Typography>

          <Box component="form" sx={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
            <FormRow label="What is your full name as of today?" >
              <TextField updateValue={console.log} />
            </FormRow>

            <FormRow label="What is your date of birth?">
              <DatePicker updateValue={console.log} />
            </FormRow>

            <FormRow label="Is Living?">
              <YesNo updateValue={console.log} />
            </FormRow>

            <FormRow label="Home Address">
              <AddressForm updateValue={console.log} />
            </FormRow>
          </Box>
        </Paper>
    </LocalizationProvider>
  );
}
