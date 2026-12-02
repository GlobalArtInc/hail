import type {
  EffectivePolicy,
  IgnoredChange,
  PolicyKey,
  PolicyLayerInput,
  PolicyScope,
  PolicySettings,
} from '../contract';

export const POLICY_KEYS: readonly PolicyKey[] = [
  'manual_accounts',
  'srtp_required',
  'offline_grace_days',
  'codecs.desktop.audio',
  'max_accounts',
  'auto_update',
  'allowed_versions',
  'session_lifetime_days',
];

export interface PolicyLayerEntry {
  scope: PolicyScope;
  input: PolicyLayerInput;
}

export interface MergeResult {
  effective: EffectivePolicy;
  ignored: IgnoredChange[];
}

function defaults(): EffectivePolicy {
  const source = { type: 'default' } as const;
  return {
    manual_accounts: { value: 'deny', source, locked_by: null },
    srtp_required: { value: false, source, locked_by: null },
    offline_grace_days: { value: 7, source, locked_by: null },
    'codecs.desktop.audio': { value: ['opus', 'pcmu', 'pcma'], source, locked_by: null },
    max_accounts: { value: null, source, locked_by: null },
    auto_update: { value: 'ask', source, locked_by: null },
    allowed_versions: { value: '', source, locked_by: null },
    session_lifetime_days: { value: 180, source, locked_by: null },
  };
}

function sameScope(left: PolicyScope, right: PolicyScope): boolean {
  if (left.type !== right.type) {
    return false;
  }
  if (left.type === 'org' || right.type === 'org') {
    return true;
  }
  return left.id === right.id;
}

function applyKey(
  effective: EffectivePolicy,
  key: PolicyKey,
  settings: PolicySettings,
  layer: PolicyLayerEntry,
  ignored: IgnoredChange[],
): void {
  if (settings[key] === undefined) {
    return;
  }
  const entry = effective[key];
  if (entry.locked_by !== null && !sameScope(entry.locked_by, layer.scope)) {
    ignored.push({ key, locked_by: entry.locked_by });
    return;
  }
  Object.assign(entry, { value: settings[key], source: layer.scope });
}

export function mergeLayers(layers: PolicyLayerEntry[], target: PolicyScope): MergeResult {
  const effective = defaults();
  const ignored: IgnoredChange[] = [];
  for (const layer of layers) {
    const layerIgnored: IgnoredChange[] = [];
    for (const key of POLICY_KEYS) {
      applyKey(effective, key, layer.input.settings, layer, layerIgnored);
    }
    for (const key of layer.input.locked_keys) {
      const entry = effective[key];
      entry.locked_by ??= layer.scope;
    }
    if (sameScope(layer.scope, target)) {
      ignored.push(...layerIgnored);
    }
  }
  return { effective, ignored };
}

export function cleanSettings(settings: PolicySettings): PolicySettings {
  const result: PolicySettings = {};
  for (const key of POLICY_KEYS) {
    const value = settings[key];
    if (value !== undefined) {
      Object.assign(result, { [key]: value });
    }
  }
  return result;
}
