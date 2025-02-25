import { Text, View } from "react-native";
import TextField from './components/TextField';
import ButtonGroup from './components/ButtonGroup';

export default function Index() {
  return (
    <View style={{margin: 20}}>
      <TextField updateValue={console.log} annotation={"Give your full name as you would commonly use it, even if this is not your legal name."} label={"Full Name (as of Today)"} />

      <ButtonGroup updateValue={console.log} annotation={"Select all the devices you use daily."}>
        <ButtonGroup.Button value={"web"}>Web</ButtonGroup.Button>
        <ButtonGroup.Button value={"ios"}>iPhone</ButtonGroup.Button>
        <ButtonGroup.Button value={"android"}>Android</ButtonGroup.Button>
      </ButtonGroup>
    </View>
  );
}
