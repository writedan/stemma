import { Grid, Typography, Box } from '@mui/material';

export default function FormRow({ 
  label, 
  children, 
  explainer 
}: { 
  label: string;
  children: React.ReactNode;
  explainer?: string;
}) {
  return (
    <Box sx={{ mb: 0 }}>
      <Grid container spacing={2} alignItems="flex-start">
        <Grid item xs={12} sm={2}>
          <Typography variant="subtitle1" sx={{ fontWeight: 500, mt: 1 }}>
            {label}
          </Typography>
        </Grid>
        <Grid item xs={12} sm={10}>
          {explainer && (
            <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>
              {explainer}
            </Typography>
          )}
          {children}
        </Grid>
      </Grid>
    </Box>
  );
}