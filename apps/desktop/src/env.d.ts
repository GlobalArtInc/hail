interface ImportMetaEnv {
  readonly VITE_BACKEND?: 'mock' | 'tauri';
  readonly VITE_APP_VERSION: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}
