import { useState, useEffect, forwardRef, useImperativeHandle } from 'react';
import { CircularProgress, Typography, Alert } from '@mui/material';

const Async = forwardRef(({ noInit = false, call, label, children }, ref) => {
  const [state, setState] = useState({ stage: 'loading' });

  const reload = async () => {
    setState({ stage: 'loading' });
    try {
      const result = await call();
      setState({ stage: 'success', data: result });
    } catch (error) {
      setState({ stage: 'error', error });
    }
  };

  useImperativeHandle(ref, () => ({
    reload,
  }));

  useEffect(() => {
    if (!noInit) {
    	reload();
    } else {
    	setState({stage: 'reserved'});
    }
  }, []);

  if (state.stage === 'loading') {
    return (
      <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', height: '100%' }}>
        <CircularProgress />
        {label && <Typography variant="body2" style={{ marginTop: 8 }}>{label}</Typography>}
      </div>
    );
  }

  if (state.stage === 'error') {
    return (
      <Alert severity="error">
        {state.error.message || 'An error occurred'}
      </Alert>
    );
  }

  if (state.stage == 'success') {
    return children;
  }
});

export default Async;
