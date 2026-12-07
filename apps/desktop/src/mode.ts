import type { BackendKind } from './backend/types';
import { selectBackend } from './backend-switch';

export const BACKEND_KIND: BackendKind = selectBackend(import.meta.env.VITE_BACKEND);

export const MOCK_AVAILABLE = BACKEND_KIND === 'mock';
