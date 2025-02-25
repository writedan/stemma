import { Text, View } from "react-native";
import TextField from './components/TextField';
import ButtonGroup from './components/ButtonGroup';
import YesNo from './components/YesNo';
import DatePicker from './components/DatePicker';

import { LocalizationProvider } from '@mui/x-date-pickers';
import { AdapterDateFns } from '@mui/x-date-pickers/AdapterDateFnsV3'

export default function Index() {
  return (
    <LocalizationProvider dateAdapter={AdapterDateFns}>
      <View style={{margin: 20}}>
        <TextField updateValue={console.log} annotation={"Give your full name as you would commonly use it, even if this is not your legal name."} label={"Full Name (as of Today)"} />

        <ButtonGroup annotation={"Select"} updateValue={console.log}>
          <ButtonGroup.Button value={"web"}>Web</ButtonGroup.Button>
          <ButtonGroup.Button value={"ios"}>iPhone</ButtonGroup.Button>
          <ButtonGroup.Button value={"android"}>Android</ButtonGroup.Button>
        </ButtonGroup>

        <YesNo updateValue={console.log} annotation={"Is this different from your legal name?"}>
          <YesNo.Yes><Text>YES!</Text></YesNo.Yes>
          <YesNo.No><Text>NO!</Text></YesNo.No>
        </YesNo>

        <DatePicker updateValue={console.log} annotation={"Enter date"} />
      </View>
    </LocalizationProvider>
  );
}
