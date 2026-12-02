import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { createApi } from './app/createApi';
import './design/index.css';

const container = document.getElementById('root');
if (container === null) {
  throw new Error('Root element #root is missing');
}
const root = createRoot(container);

createApi().then(
  (api) => {
    root.render(
      <StrictMode>
        <App api={api} />
      </StrictMode>,
    );
  },
  (error: unknown) => {
    throw error instanceof Error ? error : new Error('The console failed to start');
  },
);
