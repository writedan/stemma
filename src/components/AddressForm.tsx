import React, { useState, useRef, useEffect } from "react";
import { Alert, Grid, DialogContent, TextField as MuiTextField, IconButton, List, ListItem, ListItemText, Button, InputAdornment, Tabs, Tab, Box } from "@mui/material";
import SearchIcon from "@mui/icons-material/Search";
import TextField from "./TextField";
import Async from './Async';
import axios from 'axios';

const AddressForm = ({ showInstitution = false, updateValue }) => {
  const formRefs = {
    institutionName: useRef(null),
    addressLine1: useRef(null),
    addressLine2: useRef(null),
    city: useRef(null),
    state: useRef(null),
    zipCode: useRef(null),
    country: useRef(null),
  };

  const searchReloader = useRef(null);

  const [formData, setFormData] = useState({});
  const [tabIndex, setTabIndex] = useState(0); 
  const [searchTerm, setSearchTerm] = useState("");
  const [addressResults, setAddressResults] = useState([]);

  const onChange = (values) => {
    setFormData(values);
  };

  useEffect(() => {
    if(updateValue) updateValue(formData);
  }, [formData]);

  const handleChange = (event) => {
    const { name, value } = event.target;
    if (formRefs[name]?.current) {
      formRefs[name].current.setValue(value);
    }
    onChange({ ...formData, [name]: value });
  };

  const doSearch = () => {
    if (searchReloader.current) {
      searchReloader.current.reload();
    }
  };

  const handleSearch = async () => {
    if (!searchTerm.trim()) return;

    const response = await axios.get(`https://nominatim.openstreetmap.org/search?q=${encodeURIComponent(searchTerm)}&format=json&addressdetails=1`, {
      headers: {
        'User-Agent': 'Family Registry Service <dyslabs@gmail.com>'
      }
    });
    
    const addresses = response.data.map(a => a.address);
    console.log(addresses);

    setAddressResults(addresses.map(a => {
      const hasPropertyIdentifier = a.house_number || a.house_name;
      const hasRoad = a.road;
      
      const secondaryComponents = [
        a.emergency, a.historic, a.military, a.natural, a.landuse, 
        a.place, a.railway, a.man_made, a.aerialway, a.boundary, 
        a.amenity, a.areoway, a.club, a.craft, a.leisure, 
        a.office, a.mountain_pass, a.shop, a.tourism, a.bridge, 
        a.tunnel, a.waterway, a.building, a.religious
      ].filter(Boolean)[0];

      let addressLine1 = null;
      let addressLine2 = null;

      if (hasPropertyIdentifier && hasRoad) {
        addressLine1 = `${hasPropertyIdentifier} ${hasRoad}`;
      } else if (hasRoad) {
        addressLine1 = hasRoad;
      }

      if (secondaryComponents) {
        addressLine2 = secondaryComponents;
      }

      return {
        addressLine1,
        addressLine2,
        city: a.municipality || a.city || a.town || a.village,
        state: a.region || a.state || a.state_district || a.county || a['ISO3166-2-lvl'] || a.hamlet || a.croft || a.isolated_dwelling,
        zipCode: a.postcode,
        country: a.country
      };
    }));
  };

  const handleSelectAddress = (address) => {
    onChange(address);
    setTabIndex(1); 
  };

  const handleTabChange = (event, newTabIndex) => {
    setTabIndex(newTabIndex);
  };

  const renderAddressLine = (address) => {
    if (address.addressLine1) {
      if (address.addressLine2) {
        return `${address.addressLine1}, ${address.addressLine2}`;
      }
      return address.addressLine1;
    } else if (address.addressLine2) {
      return address.addressLine2;
    }
    return "Address";
  };

  return (
    <Box sx={{ width: '100%' }}>
      <Grid container spacing={3}>
        {showInstitution && (
          <Grid item xs={12}>
            <TextField
              ref={formRefs.institutionName}
              id="institutionName"
              name="institutionName"
              label="Institution Name"
              fullWidth
              variant="outlined"
              defaultValue={formData.institutionName}
              onChange={handleChange}
            />
          </Grid>
        )}

        <Grid item xs={12}>
          <Box sx={{ borderBottom: 1, borderColor: 'divider', width: '100%' }}>
            <Tabs 
              value={tabIndex} 
              onChange={handleTabChange} 
              aria-label="Address Form Tabs"
              variant="fullWidth"
              sx={{ 
                '& .MuiTab-root': { 
                  minWidth: 'unset', 
                  padding: '12px 16px',
                  flexGrow: 1 
                } 
              }}
            >
              <Tab label="Search Address" sx={{ textTransform: 'none' }} />
              <Tab label="Manual Entry" sx={{ textTransform: 'none' }} />
            </Tabs>
          </Box>
        </Grid>

        {tabIndex === 0 && (
          <Grid item xs={12}>
            <MuiTextField
              fullWidth
              label="Enter address"
              variant="outlined"
              value={searchTerm}
              onChange={(e) => setSearchTerm(e.target.value)}
              onKeyPress={(e) => e.key === "Enter" && doSearch()}
              InputProps={{
                endAdornment: (
                  <InputAdornment position="end">
                    <IconButton onClick={doSearch}>
                      <SearchIcon />
                    </IconButton>
                  </InputAdornment>
                ),
              }}
            />

            <Box mt={2}>
              <Async noInit label={"Fetching address"} call={handleSearch} ref={searchReloader}>
                <List>
                  {addressResults.map((address, index) => (
                    <ListItem button key={index} onClick={() => handleSelectAddress(address)}>
                      <ListItemText
                        primary={renderAddressLine(address)}
                        secondary={`${address.city || address.zipCode || ''}, ${address.state || ''}, ${address.country || ''}`}
                      />
                    </ListItem>
                  ))}
                </List>

                {addressResults.length == 0 &&(
                  <Alert variant={"outlined"} severity={"info"}>
                    There are no results for this query
                  </Alert>
                )}
              </Async>
            </Box>
          </Grid>
        )}

        {/* Manual Entry Tab */}
        {tabIndex === 1 && (
          <>
            <Grid item xs={12}>
              <TextField
                ref={formRefs.addressLine1}
                id="addressLine1"
                name="addressLine1"
                label="Address Line 1"
                fullWidth
                variant="outlined"
                defaultValue={formData.addressLine1}
                onChange={handleChange}
              />
            </Grid>

            <Grid item xs={12}>
              <TextField
                ref={formRefs.addressLine2}
                id="addressLine2"
                name="addressLine2"
                label="Address Line 2"
                fullWidth
                variant="outlined"
                defaultValue={formData.addressLine2}
                onChange={handleChange}
              />
            </Grid>

            <Grid item xs={12} sm={6}>
              <TextField
                ref={formRefs.city}
                id="city"
                name="city"
                label="City"
                fullWidth
                variant="outlined"
                defaultValue={formData.city}
                onChange={handleChange}
              />
            </Grid>

            <Grid item xs={12} sm={6}>
              <TextField
                ref={formRefs.state}
                id="state"
                name="state"
                label="State/Province/Region"
                fullWidth
                variant="outlined"
                defaultValue={formData.state}
                onChange={handleChange}
              />
            </Grid>

            <Grid item xs={12} sm={6}>
              <TextField
                ref={formRefs.zipCode}
                id="zipCode"
                name="zipCode"
                label="Zip / Postal code"
                fullWidth
                variant="outlined"
                defaultValue={formData.zipCode}
                onChange={handleChange}
              />
            </Grid>

            <Grid item xs={12} sm={6}>
              <TextField
                ref={formRefs.country}
                id="country"
                name="country"
                label="Country"
                fullWidth
                variant="outlined"
                defaultValue={formData.country}
                onChange={handleChange}
              />
            </Grid>
          </>
        )}
      </Grid>
    </Box>
  );
};

export default AddressForm;