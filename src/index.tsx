import TextField from './components/TextField';
import ButtonGroup from './components/ButtonGroup';
import YesNo from './components/YesNo';
import DatePicker from './components/DatePicker';
import AddressForm from './components/AddressForm';
import Select from './components/Select';

import { LocalizationProvider } from '@mui/x-date-pickers';
import { AdapterDateFns } from '@mui/x-date-pickers/AdapterDateFnsV3'

export default function Index() {
  return (
    <>
      <Select annotation="test" updateValue={console.log} label={"Marital Status"}>
        <Select.Item value={"single"}>Single</Select.Item>
        <Select.Item value={"married"}>Married</Select.Item>
      </Select>
    </>
  );
}
