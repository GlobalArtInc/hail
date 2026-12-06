export {};

declare global {
  interface ImportMetaEnv {
    readonly VITE_HAIL_API?: string;
  }
}
