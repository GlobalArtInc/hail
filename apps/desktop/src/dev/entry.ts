import { lazy } from 'react';
import type { ComponentType, LazyExoticComponent } from 'react';
import type { HailBackend } from '../backend/types';

export type DevComponent = LazyExoticComponent<ComponentType>;
export type MockBackendLoader = (scenario: string | undefined) => Promise<HailBackend>;

export const loadMockBackend: MockBackendLoader | null = async (scenario) => {
  const { MockBackend } = await import('../backend/mock/MockBackend');
  return new MockBackend(scenario);
};

export const DevPanel: DevComponent | null = lazy(() =>
  import('../screens/devtools/DevPanel').then((module) => ({ default: module.DevPanel })),
);

export const MenuBarPreview: DevComponent | null = lazy(() =>
  import('../screens/devtools/MenuBarPreview').then((module) => ({
    default: module.MenuBarPreview,
  })),
);
