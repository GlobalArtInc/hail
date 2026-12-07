import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { prepareInitialLocale } from './app/LocaleProvider';
import { createApi } from './app/createApi';
import './design/index.css';

const container = document.getElementById('root');
if (container === null) {
  throw new Error('Root element #root is missing');
}
const root = createRoot(container);

Promise.all([createApi(), prepareInitialLocale()]).then(
  ([api, locale]) => {
    root.render(
      <StrictMode>
        <App api={api} initialLocale={locale} />
      </StrictMode>,
    );
  },
  (error: unknown) => {
    throw error instanceof Error ? error : new Error('The console failed to start');
  },
);
