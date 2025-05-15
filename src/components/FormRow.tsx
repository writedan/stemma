import { Grid, Typography, Box } from '@mui/material';

export default function FormRow({ label, children }: { label: string, children: React.ReactNode }) {
  return (
    <Box sx={{ mb: 0 }}>
      <Grid container spacing={2} alignItems="flex-start">
        <Grid item xs={12} sm={2}>
          <Typography variant="subtitle1" sx={{ fontWeight: 500, mt: 1 }}>
            {label}
          </Typography>
        </Grid>
        <Grid item xs={12} sm={10}>
          {children}
        </Grid>
      </Grid>
    </Box>
  );
}
