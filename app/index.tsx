import { Text, View } from "react-native";
import TextField from './components/TextField';
import ButtonGroup from './components/ButtonGroup';
import YesNo from './components/YesNo';
import DatePicker from './components/DatePicker';
import AddressForm from './components/AddressForm';

import { LocalizationProvider } from '@mui/x-date-pickers';
import { AdapterDateFns } from '@mui/x-date-pickers/AdapterDateFnsV3'

export default function Index() {
  return (
    <LocalizationProvider dateAdapter={AdapterDateFns}>
      <View style={{margin: 20}}>
        <AddressForm updateValue={console.log} />
      </View>
    </LocalizationProvider>
  );
}
