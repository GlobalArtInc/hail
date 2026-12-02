import type { Scenario } from '../api/mock/MockAdminApi';

export interface MockControlState {
  scenario: Scenario;
  devMode: boolean;
}

export const SCENARIOS: readonly Scenario[] = [
  'default',
  'empty',
  'loading',
  'error',
  'save_error',
];

const SCENARIO_KEY = 'hail-console-mock-scenario';
const DEV_KEY = 'hail-console-mock-dev';

function readStorage(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    return;
  }
}

export function isScenario(value: string | null): value is Scenario {
  return value !== null && (SCENARIOS as readonly string[]).includes(value);
}

function initialState(): MockControlState {
  const stored = readStorage(SCENARIO_KEY);
  return {
    scenario: isScenario(stored) ? stored : 'default',
    devMode: readStorage(DEV_KEY) === '1',
  };
}

type Listener = () => void;

class MockControls {
  private state: MockControlState = initialState();
  private readonly listeners = new Set<Listener>();

  readonly subscribe = (listener: Listener): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  readonly getSnapshot = (): MockControlState => this.state;

  private update(next: MockControlState): void {
    this.state = next;
    for (const listener of this.listeners) {
      listener();
    }
  }

  setScenario(scenario: Scenario): void {
    writeStorage(SCENARIO_KEY, scenario);
    this.update({ ...this.state, scenario });
  }

  setDevMode(devMode: boolean): void {
    writeStorage(DEV_KEY, devMode ? '1' : '0');
    this.update({ ...this.state, devMode });
  }

  applyUrl(search: string, pathname: string): void {
    const params = new URLSearchParams(search);
    const dev = params.get('dev');
    if (dev === '1' || dev === '0') {
      this.setDevMode(dev === '1');
    }
    const state = params.get('state');
    if (!pathname.endsWith('/login') && isScenario(state)) {
      this.setScenario(state);
    }
  }
}

export const mockControls = new MockControls();
