import { Typography, Box, Divider } from '@mui/material';

export default function FormRow({ 
  label, 
  children 
}: { 
  label: string;
  children: React.ReactNode;
}) {
  return (
    <>
      <Box sx={{ py: 0 }}>
        <Typography variant="subtitle1" sx={{ fontWeight: 500, mb: 2 }}>
          {label}
        </Typography>
        {children}
      </Box>
    </>
  );
}